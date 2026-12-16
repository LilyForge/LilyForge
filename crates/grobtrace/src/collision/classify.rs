// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`CollisionKind`], [`CollisionSeverity`] and the data-driven thresholds classification reads
//! from — never scattered `if grob_type == "..."` conditionals repeated at each call site.

use groblens::geometry::StaffSpace;
use groblens::manifest::GrobId;

/// A closed, extensible classification of *what kind* of objects are colliding, by grob type
/// pair. `Other` preserves the underlying type pair rather than discarding it, so an unrecognised
/// combination is still reportable and auditable — never silently dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CollisionKind {
    /// A notehead against its own or a neighbouring stem.
    NoteStem,
    /// A notehead against an accidental.
    NoteAccidental,
    /// An articulation, slur or tie against another curve/mark.
    ArticulationCurve,
    /// Text (a markup, a lyric syllable acting as text) against the staff.
    TextStaff,
    /// A lyric syllable against some other object.
    LyricObject,
    /// A dynamic mark or hairpin against the staff or another object.
    DynamicObject,
    /// Two grobs belonging to different staves.
    InterStaff,
    /// Anything not covered above — the underlying grob-type pair is preserved so this is never a
    /// dead end for a caller wanting to know what actually collided.
    Other {
        /// The first grob's type.
        left: String,
        /// The second grob's type.
        right: String,
    },
}

/// One entry in the type-pair classification table: two grob-type predicates and the
/// [`CollisionKind`] a match produces. Order-independent — a table entry matches regardless of
/// which of the pair is `left`/`right` in the call.
struct Rule {
    left: &'static [&'static str],
    right: &'static [&'static str],
    kind: fn() -> CollisionKind,
}

/// The classification table — data, not a chain of `if`s. Extending collision classification for a
/// new kind means adding one row here.
const RULES: &[Rule] = &[
    Rule {
        left: &["NoteHead"],
        right: &["Stem"],
        kind: || CollisionKind::NoteStem,
    },
    Rule {
        left: &["NoteHead"],
        right: &["Accidental", "AccidentalCautionary"],
        kind: || CollisionKind::NoteAccidental,
    },
    Rule {
        left: &["Script", "Slur", "Tie", "PhrasingSlur"],
        right: &["Slur", "Tie", "PhrasingSlur", "Script", "NoteHead", "Stem"],
        kind: || CollisionKind::ArticulationCurve,
    },
    Rule {
        left: &["TextScript", "MultiMeasureRestText", "InstrumentName"],
        right: &["StaffSymbol", "Staff", "BarLine", "LedgerLineSpanner"],
        kind: || CollisionKind::TextStaff,
    },
    Rule {
        left: &["LyricText"],
        right: &["*"],
        kind: || CollisionKind::LyricObject,
    },
    Rule {
        left: &["DynamicText", "Hairpin", "DynamicLineSpanner"],
        right: &["*"],
        kind: || CollisionKind::DynamicObject,
    },
];

fn matches_side(names: &[&str], grob_type: &str) -> bool {
    names.iter().any(|&n| n == "*" || n == grob_type)
}

/// Classify a collision by its two participants' grob types, checking the table in both
/// orientations. Falls back to [`CollisionKind::InterStaff`] when the two participants' context
/// paths name different staves, and to [`CollisionKind::Other`] otherwise.
#[must_use]
pub fn classify(left: &GrobId, right: &GrobId) -> CollisionKind {
    for rule in RULES {
        if matches_side(rule.left, &left.grob_type) && matches_side(rule.right, &right.grob_type) {
            return (rule.kind)();
        }
        if matches_side(rule.left, &right.grob_type) && matches_side(rule.right, &left.grob_type) {
            return (rule.kind)();
        }
    }
    if different_staves(left, right) {
        return CollisionKind::InterStaff;
    }
    CollisionKind::Other {
        left: left.grob_type.clone(),
        right: right.grob_type.clone(),
    }
}

/// Whether `left` and `right`'s context paths name different `Staff` (or `Staff=name`) segments —
/// the observable signal for the `InterStaff` kind.
fn different_staves(left: &GrobId, right: &GrobId) -> bool {
    fn staff_of(id: &GrobId) -> Option<&str> {
        id.context_path
            .iter()
            .find(|segment| segment.starts_with("Staff"))
            .map(String::as_str)
    }
    match (staff_of(left), staff_of(right)) {
        (Some(a), Some(b)) => a != b,
        _ => false,
    }
}

/// A finding's severity — derived from measured data, never from grob names alone. Ordered from
/// least to most severe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CollisionSeverity {
    /// A proximity finding — no penetration, within the configured threshold.
    Info,
    /// A shallow, short-interval penetration.
    Low,
    /// A moderate penetration, or a shallow one over a long interval.
    Medium,
    /// A deep penetration, a long-interval one, or one already flagged by the LilyPond compiler.
    High,
}

/// The data-driven thresholds [`severity_of`] reads, in staff spaces — documented here rather than
/// embedded in scattered conditionals.
#[derive(Debug, Clone)]
pub struct SeverityThresholds {
    /// Penetration deeper than this (more negative) is at least [`CollisionSeverity::Medium`].
    pub medium_penetration: StaffSpace,
    /// Penetration deeper than this is [`CollisionSeverity::High`].
    pub high_penetration: StaffSpace,
    /// An interval longer than this (staff spaces along the sweep axis) escalates a `Low` finding
    /// to `Medium`.
    pub long_interval: f64,
}

impl Default for SeverityThresholds {
    /// Chosen so a hairline penetration (typical of anti-aliasing-scale rounding rather than a real
    /// spacing defect) stays `Low`, and anything deeper than half a staff space — visually obvious
    /// ink-on-ink overlap — is at least `Medium`. Documented here, not derived from a corpus
    /// measurement, and a caller can override it per query.
    fn default() -> Self {
        Self {
            medium_penetration: StaffSpace(-0.1),
            high_penetration: StaffSpace(-0.5),
            long_interval: 2.0,
        }
    }
}

/// Derive severity from measured penetration, the sweep-axis interval it spans, and whether the
/// compiler already emitted a related warning for this pair.
#[must_use]
pub fn severity_of(
    signed_clearance: StaffSpace,
    interval_length: f64,
    thresholds: &SeverityThresholds,
    compiler_flagged: bool,
) -> CollisionSeverity {
    if signed_clearance.0 >= 0.0 {
        return CollisionSeverity::Info;
    }
    if compiler_flagged || signed_clearance.0 <= thresholds.high_penetration.0 {
        return CollisionSeverity::High;
    }
    if signed_clearance.0 <= thresholds.medium_penetration.0
        || interval_length >= thresholds.long_interval
    {
        return CollisionSeverity::Medium;
    }
    CollisionSeverity::Low
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use groblens::manifest::ProbeMoment;

    fn id(grob_type: &str, context: &[&str]) -> GrobId {
        GrobId {
            grob_type: grob_type.to_owned(),
            context_path: context.iter().map(|s| (*s).to_owned()).collect(),
            moment: ProbeMoment::zero(),
            ordinal: 0,
            piece: None,
        }
    }

    #[test]
    fn note_and_stem_classify_regardless_of_argument_order() {
        let note = id("NoteHead", &["Voice", "Staff"]);
        let stem = id("Stem", &["Voice", "Staff"]);
        assert_eq!(classify(&note, &stem), CollisionKind::NoteStem);
        assert_eq!(classify(&stem, &note), CollisionKind::NoteStem);
    }

    #[test]
    fn unrecognised_pair_falls_back_to_other_preserving_types() {
        let a = id("Custom_grob", &["Staff"]);
        let b = id("Another_grob", &["Staff"]);
        assert_eq!(
            classify(&a, &b),
            CollisionKind::Other {
                left: "Custom_grob".to_owned(),
                right: "Another_grob".to_owned(),
            }
        );
    }

    #[test]
    fn different_staves_classify_as_inter_staff_when_no_rule_matches() {
        let a = id("Custom_grob", &["Voice=one", "Staff=upper"]);
        let b = id("Custom_grob", &["Voice=two", "Staff=lower"]);
        assert_eq!(classify(&a, &b), CollisionKind::InterStaff);
    }

    #[test]
    fn non_negative_clearance_is_always_info_severity() {
        let thresholds = SeverityThresholds::default();
        assert_eq!(
            severity_of(StaffSpace(0.2), 0.0, &thresholds, false),
            CollisionSeverity::Info
        );
        assert_eq!(
            severity_of(StaffSpace(0.0), 0.0, &thresholds, false),
            CollisionSeverity::Info
        );
    }

    #[test]
    fn a_compiler_flagged_pair_is_always_high_even_with_shallow_penetration() {
        let thresholds = SeverityThresholds::default();
        assert_eq!(
            severity_of(StaffSpace(-0.01), 0.0, &thresholds, true),
            CollisionSeverity::High
        );
    }

    #[test]
    fn severity_escalates_with_deeper_penetration() {
        let thresholds = SeverityThresholds::default();
        assert_eq!(
            severity_of(StaffSpace(-0.01), 0.0, &thresholds, false),
            CollisionSeverity::Low
        );
        assert_eq!(
            severity_of(StaffSpace(-0.2), 0.0, &thresholds, false),
            CollisionSeverity::Medium
        );
        assert_eq!(
            severity_of(StaffSpace(-0.6), 0.0, &thresholds, false),
            CollisionSeverity::High
        );
    }

    #[test]
    fn a_long_interval_escalates_a_shallow_penetration_to_medium() {
        let thresholds = SeverityThresholds::default();
        assert_eq!(
            severity_of(StaffSpace(-0.01), 5.0, &thresholds, false),
            CollisionSeverity::Medium
        );
    }
}
