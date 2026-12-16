// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`Claim`] — the evidence-required typed claim graph. The public constructor ([`Claim::new`])
//! takes the first [`EvidenceRef`] as a required positional argument, so a caller cannot construct
//! an evidence-less causal claim through this API at all — not a runtime check, a shape the type
//! system enforces.

use groblens::manifest::GrobId;

use crate::provenance::chain::EvidenceRef;

/// A stable identifier for a rule in [`super::rules`]'s catalogue — never renumbered once shipped,
/// per `docs/EXPLANATIONS.md`'s own convention (mirroring the stability of `docs/DIAGNOSTICS.md`'s
/// codes, for the same reason: a caller may match on this across releases).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RuleId(pub &'static str);

impl std::fmt::Display for RuleId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

/// What a [`Claim`] is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Subject {
    /// One grob.
    Grob(GrobId),
    /// A pair of grobs — a collision, a proximity finding.
    Pair(GrobId, GrobId),
    /// The whole build — a page- or score-level fact (a break decision, a reflow).
    Build,
}

/// A claim's object/value — deliberately narrower than `groblens::manifest::PropertyValue`: a
/// claim's object is what the rule concluded, not an arbitrary observed Scheme value (those belong
/// in the [`EvidenceRef`]s this claim cites, not restated here).
#[derive(Debug, Clone, PartialEq)]
pub enum ClaimValue {
    /// A short, stable tag — a `CollisionKind`'s debug name, a severity level, a rule-specific
    /// classification.
    Tag(String),
    /// A number, in whatever unit the predicate names (staff spaces, unless stated otherwise).
    Number(f64),
    /// A grob this claim's object refers to (e.g. "responsible for" some other grob).
    Grob(GrobId),
    /// Free text — used sparingly, for a reason string a caller should treat as informational
    /// only, never parsed for meaning.
    Text(String),
}

/// One typed, evidence-backed fact or observation. A `predicate` beginning with a verb naming a
/// causal relationship (`"collides-with"`, `"caused-by"`) is a **causal claim**; every such claim
/// carries real evidence, which this type's constructor makes structural. `predicate`s naming a
/// non-causal fact (`"observed-alongside"`, `"unresolved"`) may still carry evidence (and typically
/// do) but are not read as asserting causation.
#[derive(Debug, Clone)]
pub struct Claim {
    /// Which rule produced this claim.
    pub rule_id: RuleId,
    /// What the claim is about.
    pub subject: Subject,
    /// The relationship or fact asserted — a short, stable, kebab-case string.
    pub predicate: &'static str,
    /// What was concluded.
    pub object: ClaimValue,
    /// Every piece of evidence this claim rests on — guaranteed non-empty by construction (see the
    /// module documentation).
    pub evidence: Vec<EvidenceRef>,
}

impl Claim {
    /// Construct a claim. `first_evidence` is a required positional argument specifically so that
    /// `Claim { evidence: vec![], .. }` — or any other route to an empty evidence list — cannot be
    /// expressed through this constructor; `more_evidence` may be empty.
    #[must_use]
    pub fn new(
        rule_id: RuleId,
        subject: Subject,
        predicate: &'static str,
        object: ClaimValue,
        first_evidence: EvidenceRef,
        more_evidence: impl IntoIterator<Item = EvidenceRef>,
    ) -> Self {
        let mut evidence = vec![first_evidence];
        evidence.extend(more_evidence);
        Self {
            rule_id,
            subject,
            predicate,
            object,
            evidence,
        }
    }
}

/// A remedy's category — never more specific source code: the explanation engine never emits source
/// code directly. The Override Generator (`crate::override_gen`) is the one place source is
/// actually produced, and only on explicit request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemedyAction {
    /// Look at an existing winning override/contribution that already resolves this property —
    /// no new edit needed, just attention.
    InspectExistingOverride,
    /// Adjust a named padding/offset/spacing-shaped property.
    AdjustProperty {
        /// The property this remedy concerns.
        property: String,
    },
    /// Change a line/page break permission or penalty.
    ChangeBreakPermission,
    /// Ask `crate::override_gen` to propose a verified override for the property named here.
    RequestOverrideProposal {
        /// The property an Override Generator request should target.
        property: String,
    },
}

/// How broad a remedy's effect is, and how likely it is to have an unwanted side effect — remedies
/// are ranked by semantic reach and risk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RemedyRisk {
    /// Affects only the participants of this one finding.
    Low,
    /// Affects a whole context or a run of several grobs.
    Medium,
    /// Affects global engraving decisions (a break permission, a spacing algorithm).
    High,
}

/// One official, version-appropriate documentation reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocLink {
    /// The LilyPond line this link was resolved against, e.g. `"2.26"`.
    pub lilypond_line: String,
    /// The resolved URL.
    pub url: String,
}

/// A conditional remedy: what to do, when it applies, how risky it is, and — when the installed
/// LilyPond version was known at the time the rule fired — the official documentation for it.
#[derive(Debug, Clone, PartialEq)]
pub struct Remedy {
    /// The condition under which this remedy applies — human-readable, but derived from typed
    /// facts by the rule that produced it, never free-standing prose.
    pub condition: String,
    /// What to do.
    pub action: RemedyAction,
    /// How broad/risky.
    pub risk: RemedyRisk,
    /// Official documentation, when resolved.
    pub documentation: Option<DocLink>,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use groblens::manifest::ProbeMoment;

    fn grob() -> GrobId {
        GrobId {
            grob_type: "NoteHead".to_owned(),
            context_path: vec!["Voice=one".to_owned()],
            moment: ProbeMoment::zero(),
            ordinal: 0,
            piece: None,
        }
    }

    #[test]
    fn a_claim_always_carries_at_least_one_piece_of_evidence() {
        let claim = Claim::new(
            RuleId("test.rule"),
            Subject::Grob(grob()),
            "observed-alongside",
            ClaimValue::Tag("x".to_owned()),
            EvidenceRef::Manifest("field".to_owned()),
            [],
        );
        assert_eq!(claim.evidence.len(), 1);
    }

    #[test]
    fn additional_evidence_is_appended_after_the_required_first_item() {
        let claim = Claim::new(
            RuleId("test.rule"),
            Subject::Grob(grob()),
            "observed-alongside",
            ClaimValue::Tag("x".to_owned()),
            EvidenceRef::Manifest("a".to_owned()),
            [EvidenceRef::Manifest("b".to_owned())],
        );
        assert_eq!(claim.evidence.len(), 2);
    }
}
