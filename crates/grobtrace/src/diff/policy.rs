// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`DiffPolicy`] — the caller-provided regression classification. The diff engine itself never
//! hard-codes every change as a failure; a policy decides.

use super::geometry::{GeometricChangeKind, GeometryChange};

/// A caller-supplied regression policy over a computed [`super::GeometryDiff`].
#[derive(Debug, Clone, Default)]
pub struct DiffPolicy {
    /// Grob types to ignore entirely — a change to one of these types never counts against the
    /// policy, though it is still reported in the raw change list.
    pub ignored_grob_types: Vec<String>,
    /// Movement tolerance, in staff spaces, already applied when the diff was computed
    /// (`crate::diff::diff`'s own `tolerance` parameter) — kept here too so a policy document is
    /// self-describing when serialised.
    pub tolerance: f64,
    /// Whether any reflow (a change whose `tier` traces back to a `BreakChanged` cause) counts as
    /// a policy failure on its own, even when every individual movement is otherwise expected.
    pub reflow_is_failure: bool,
    /// Grob types allowed to be freely added without counting against the policy.
    pub allowed_additions: Vec<String>,
    /// Grob types allowed to be freely removed without counting against the policy.
    pub allowed_removals: Vec<String>,
}

/// One change judged against a [`DiffPolicy`].
#[derive(Debug, Clone)]
pub struct PolicyViolation {
    /// The change that violated policy.
    pub change: GeometryChange,
    /// Why it counts as a violation.
    pub reason: String,
}

/// The result of judging every [`GeometryChange`] against a [`DiffPolicy`].
#[derive(Debug, Clone, Default)]
pub struct PolicyResult {
    /// Every change that violated the policy.
    pub violations: Vec<PolicyViolation>,
}

impl PolicyResult {
    /// Whether the diff, as a whole, passed — no violations.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.violations.is_empty()
    }
}

fn grob_type_of(change: &GeometryChange) -> Option<&str> {
    change
        .after
        .as_ref()
        .or(change.before.as_ref())
        .map(|id| id.grob_type.as_str())
}

/// Judge every `changes` entry against `policy`, in `changes`' own order — deterministic given a
/// deterministic input.
#[must_use]
pub fn evaluate(changes: &[GeometryChange], policy: &DiffPolicy) -> PolicyResult {
    let mut violations = Vec::new();
    for change in changes {
        if let Some(grob_type) = grob_type_of(change) {
            if policy.ignored_grob_types.iter().any(|t| t == grob_type) {
                continue;
            }
            match &change.kind {
                GeometricChangeKind::Added
                    if policy.allowed_additions.iter().any(|t| t == grob_type) =>
                {
                    continue;
                }
                GeometricChangeKind::Removed
                    if policy.allowed_removals.iter().any(|t| t == grob_type) =>
                {
                    continue;
                }
                _ => {}
            }
        }
        let reason = match &change.kind {
            GeometricChangeKind::Added => Some("an unexpected grob was added".to_owned()),
            GeometricChangeKind::Removed => Some("an unexpected grob was removed".to_owned()),
            GeometricChangeKind::Moved(delta) => Some(format!(
                "moved {:.4} staff spaces beyond tolerance",
                delta.length()
            )),
            GeometricChangeKind::ExtentChanged => {
                Some("extent changed beyond tolerance".to_owned())
            }
            GeometricChangeKind::Reparented => Some("reference-point parent changed".to_owned()),
            GeometricChangeKind::SystemChanged => Some("system assignment changed".to_owned()),
            GeometricChangeKind::PageChanged => Some("page assignment changed".to_owned()),
            GeometricChangeKind::BreakChanged { .. } if policy.reflow_is_failure => {
                Some("a line/page break changed and the policy treats reflow as failure".to_owned())
            }
            // `SkylineChanged` always accompanies `ExtentChanged` today (see that variant's own
            // documentation), and a `BreakChanged` the policy does not treat as failure is
            // descriptive, not a violation — neither counts against the policy on its own.
            GeometricChangeKind::SkylineChanged | GeometricChangeKind::BreakChanged { .. } => None,
            GeometricChangeKind::UnmatchedAmbiguous { .. } => {
                Some("no tier could uniquely match this grob".to_owned())
            }
        };
        if let Some(reason) = reason {
            violations.push(PolicyViolation {
                change: change.clone(),
                reason,
            });
        }
    }
    PolicyResult { violations }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use groblens::manifest::{GrobId, ProbeMoment};

    fn id(grob_type: &str) -> GrobId {
        GrobId {
            grob_type: grob_type.to_owned(),
            context_path: vec!["Voice=one".to_owned()],
            moment: ProbeMoment::zero(),
            ordinal: 0,
            piece: None,
        }
    }

    #[test]
    fn an_ignored_grob_type_never_violates_policy() {
        let change = GeometryChange {
            before: None,
            after: Some(id("Beam")),
            tier: None,
            kind: GeometricChangeKind::Added,
        };
        let policy = DiffPolicy {
            ignored_grob_types: vec!["Beam".to_owned()],
            ..DiffPolicy::default()
        };
        let result = evaluate(&[change], &policy);
        assert!(result.passed());
    }

    #[test]
    fn an_unignored_addition_is_a_violation_by_default() {
        let change = GeometryChange {
            before: None,
            after: Some(id("NoteHead")),
            tier: None,
            kind: GeometricChangeKind::Added,
        };
        let result = evaluate(&[change], &DiffPolicy::default());
        assert!(!result.passed());
        assert_eq!(result.violations.len(), 1);
    }

    #[test]
    fn reflow_only_violates_when_the_policy_says_so() {
        let change = GeometryChange {
            before: Some(id("Slur")),
            after: Some(id("Slur")),
            tier: None,
            kind: GeometricChangeKind::BreakChanged {
                before_pieces: 1,
                after_pieces: 2,
            },
        };
        let lenient = evaluate(std::slice::from_ref(&change), &DiffPolicy::default());
        assert!(lenient.passed());

        let strict = evaluate(
            &[change],
            &DiffPolicy {
                reflow_is_failure: true,
                ..DiffPolicy::default()
            },
        );
        assert!(!strict.passed());
    }
}
