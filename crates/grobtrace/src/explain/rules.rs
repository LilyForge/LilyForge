// SPDX-License-Identifier: MIT OR Apache-2.0

//! The deterministic rule catalogue. Every rule is a plain function from typed analysis results to
//! zero or more [`Claim`]s (and, for a causal rule, zero or more [`Remedy`]s) — never a generative
//! model, never free-text heuristics. `docs/EXPLANATIONS.md` is the normative catalogue this
//! module's `RuleId`s are drawn from; a new rule here is added there in the same change.

use groblens::manifest::GrobId;

use crate::collision::{Collision, CollisionKind, ContactKind};
use crate::diff::{GeometricChangeKind, GeometryDiff};
use crate::provenance::chain::{
    ContributionDisposition, ContributionOrigin, EvidenceRef, ProvenanceChain,
};

use super::claim::{Claim, ClaimValue, Remedy, RemedyAction, RemedyRisk, RuleId, Subject};
use super::render::doc_link_for;

/// `collision.penetration` — a real, complete-evidence collision becomes a causal claim with
/// conditional remedies by [`CollisionKind`].
pub const COLLISION_PENETRATION: RuleId = RuleId("collision.penetration");
/// `collision.insufficient-evidence` — a collision candidate whose completeness is not
/// [`crate::analysis::AnalysisCompleteness::Complete`] becomes an unknown-cause claim, never a confident one.
pub const COLLISION_INSUFFICIENT_EVIDENCE: RuleId = RuleId("collision.insufficient-evidence");
/// `collision.responsible-property` — a caller-supplied [`ProvenanceChain`] naming a
/// padding/offset-shaped property as this collision participant's winning contribution assigns
/// responsibility.
pub const COLLISION_RESPONSIBLE_PROPERTY: RuleId = RuleId("collision.responsible-property");
/// `diff.reflow-observed-alongside` — a page where grobs moved and a break also changed: a
/// non-causal, evidence-bound *observation*, never a claim that the break caused any specific
/// movement. A descriptive, non-causal observation uses a separate observation predicate rather
/// than fake causal evidence.
pub const DIFF_REFLOW_OBSERVED: RuleId = RuleId("diff.reflow-observed-alongside");
/// `diff.contradiction` — a grob no tier could uniquely match: an explicit contradiction/unknown
/// claim, never guessed into a pairing.
pub const DIFF_CONTRADICTION: RuleId = RuleId("diff.contradiction");

fn remedy_for_kind(kind: &CollisionKind, lilypond_version: &str) -> Remedy {
    let (action, risk, condition) = match kind {
        CollisionKind::NoteStem | CollisionKind::NoteAccidental => (
            RemedyAction::AdjustProperty {
                property: "padding".to_owned(),
            },
            RemedyRisk::Low,
            "applies when the two participants share a common parent and only their own padding \
             needs to change"
                .to_owned(),
        ),
        CollisionKind::ArticulationCurve => (
            RemedyAction::RequestOverrideProposal {
                property: "padding".to_owned(),
            },
            RemedyRisk::Low,
            "applies to a single curve/mark pair; verify the proposal before applying it"
                .to_owned(),
        ),
        CollisionKind::TextStaff | CollisionKind::DynamicObject => (
            RemedyAction::AdjustProperty {
                property: "outside-staff-padding".to_owned(),
            },
            RemedyRisk::Medium,
            "affects every object sharing this outside-staff priority slot, not only this pair"
                .to_owned(),
        ),
        CollisionKind::LyricObject => (
            RemedyAction::AdjustProperty {
                property: "padding".to_owned(),
            },
            RemedyRisk::Medium,
            "affects this lyric line's spacing against the object it collides with".to_owned(),
        ),
        CollisionKind::InterStaff => (
            RemedyAction::AdjustProperty {
                property: "staff-staff-spacing".to_owned(),
            },
            RemedyRisk::High,
            "changes vertical spacing for the whole system, not only these two grobs".to_owned(),
        ),
        CollisionKind::Other { .. } => (
            RemedyAction::RequestOverrideProposal {
                property: "padding".to_owned(),
            },
            RemedyRisk::Medium,
            "no specific rule matched this grob-type pair; inspect before applying".to_owned(),
        ),
    };
    Remedy {
        condition,
        action,
        risk,
        documentation: doc_link_for(lilypond_version, "padding"),
    }
}

/// Turn every real (evidence-complete) collision into a causal claim with remedies; a collision
/// whose completeness is not [`crate::analysis::AnalysisCompleteness::Complete`] instead becomes an
/// unknown-cause claim with **no** remedy — the contradiction and unknown-evidence path.
#[must_use]
pub fn collision_rules(
    collisions: &[Collision],
    lilypond_version: &str,
) -> (Vec<Claim>, Vec<Remedy>) {
    let mut claims = Vec::new();
    let mut remedies = Vec::new();
    for collision in collisions {
        if collision.contact != ContactKind::Collision {
            continue;
        }
        let subject = Subject::Pair(
            collision.participants[0].clone(),
            collision.participants[1].clone(),
        );
        let Some(first) = collision.evidence.first().cloned() else {
            continue; // structurally unreachable: `Collision` construction always attaches evidence.
        };
        let rest = collision.evidence.iter().skip(1).cloned();

        if collision.completeness.is_complete() {
            claims.push(Claim::new(
                COLLISION_PENETRATION,
                subject,
                "collides-with",
                ClaimValue::Number(collision.penetration),
                first,
                rest,
            ));
            remedies.push(remedy_for_kind(&collision.kind, lilypond_version));
        } else {
            claims.push(Claim::new(
                COLLISION_INSUFFICIENT_EVIDENCE,
                subject,
                "unresolved",
                ClaimValue::Tag(format!("{:?}", collision.completeness)),
                first,
                rest,
            ));
            // No remedy: the design forbids a causal remedy on insufficient evidence.
        }
    }
    (claims, remedies)
}

/// The property-name substrings this rule treats as padding/offset-shaped — a real, narrow,
/// documented list rather than "any property changed."
const PADDING_LIKE_PROPERTIES: &[&str] = &["padding", "offset", "spacing"];

/// Whether `chain`'s winner is a real, evidence-backed override/tweak/once on a padding-like
/// property — the concrete, narrow condition [`responsibility_rules`] requires before assigning
/// blame to one collision participant over the other.
fn winner_is_padding_override(chain: &ProvenanceChain) -> bool {
    let Some(index) = chain.winner else {
        return false;
    };
    let contribution = &chain.contributions[index];
    if contribution.disposition != ContributionDisposition::Applied {
        return false;
    }
    if !matches!(
        contribution.origin,
        ContributionOrigin::Override | ContributionOrigin::Once | ContributionOrigin::Tweak
    ) {
        return false;
    }
    PADDING_LIKE_PROPERTIES
        .iter()
        .any(|p| chain.property_path.iter().any(|seg| seg.contains(p)))
}

/// For each collision, check `chains` (grob id → its provenance chain for the property the caller
/// believes is relevant, typically a padding-shaped one) for a winning override on either
/// participant. When exactly one side has one, responsibility is assigned to it, evidence-backed by
/// that winning contribution's own [`EvidenceRef`]s. Neither side, or both, yields no claim at all
/// here — [`collision_rules`]'s own claim already reports the pair without blame in that case,
/// reporting both participants without assigning blame.
#[must_use]
pub fn responsibility_rules(
    collisions: &[Collision],
    chains: &[(GrobId, ProvenanceChain)],
) -> Vec<Claim> {
    let mut claims = Vec::new();
    for collision in collisions {
        if collision.contact != ContactKind::Collision {
            continue;
        }
        let [left, right] = &collision.participants;
        let left_chain = chains
            .iter()
            .find(|(id, _)| id == left)
            .map(|(_, c)| c)
            .filter(|c| winner_is_padding_override(c));
        let right_chain = chains
            .iter()
            .find(|(id, _)| id == right)
            .map(|(_, c)| c)
            .filter(|c| winner_is_padding_override(c));

        let (responsible, chain) = match (left_chain, right_chain) {
            (Some(chain), None) => (left, chain),
            (None, Some(chain)) => (right, chain),
            _ => continue, // neither or both: no distinguishing evidence, no claim.
        };
        let Some(index) = chain.winner else {
            continue; // structurally unreachable: `winner_is_padding_override` requires `Some`.
        };
        let Some(contribution) = chain.contributions.get(index) else {
            continue;
        };
        let Some(first) = contribution.evidence.first().cloned() else {
            continue;
        };
        claims.push(Claim::new(
            COLLISION_RESPONSIBLE_PROPERTY,
            Subject::Grob(responsible.clone()),
            "responsible-for",
            ClaimValue::Text(chain.property_path.join(".")),
            first,
            contribution.evidence.iter().skip(1).cloned(),
        ));
    }
    claims
}

/// For each page where grobs moved *and* a break also changed, an evidence-bound observation (never
/// a per-grob causal claim — see the module-level `DIFF_REFLOW_OBSERVED` docs).
#[must_use]
pub fn diff_rules(diff: &GeometryDiff) -> Vec<Claim> {
    let mut claims = Vec::new();
    for (page, aggregate) in &diff.by_page {
        if aggregate.break_changes == 0 || aggregate.moved == 0 {
            continue;
        }
        let Some(break_change) = diff
            .changes
            .iter()
            .find(|c| matches!(c.kind, GeometricChangeKind::BreakChanged { .. }))
        else {
            continue;
        };
        let Some(grob) = break_change
            .after
            .clone()
            .or_else(|| break_change.before.clone())
        else {
            continue;
        };
        claims.push(Claim::new(
            DIFF_REFLOW_OBSERVED,
            Subject::Build,
            "observed-alongside",
            ClaimValue::Text(format!(
                "page {page}: {} grob(s) moved, {} break change(s)",
                aggregate.moved, aggregate.break_changes
            )),
            EvidenceRef::Geometry {
                grob,
                field: "break".to_owned(),
            },
            [],
        ));
    }

    for change in &diff.changes {
        if let GeometricChangeKind::UnmatchedAmbiguous { candidates, .. } = &change.kind {
            let Some(subject_grob) = change.before.clone().or_else(|| change.after.clone()) else {
                continue; // structurally unreachable: `UnmatchedAmbiguous` always carries one side.
            };
            if candidates.is_empty() {
                continue;
            }
            claims.push(Claim::new(
                DIFF_CONTRADICTION,
                Subject::Grob(subject_grob.clone()),
                "unresolved",
                ClaimValue::Text(format!(
                    "{} equally-plausible candidate(s)",
                    candidates.len()
                )),
                EvidenceRef::Geometry {
                    grob: subject_grob,
                    field: "match-candidates".to_owned(),
                },
                [],
            ));
        }
    }

    claims
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::analysis::AnalysisCompleteness;
    use groblens::manifest::ProbeMoment;

    fn grob(grob_type: &str) -> GrobId {
        GrobId {
            grob_type: grob_type.to_owned(),
            context_path: vec!["Voice=one".to_owned()],
            moment: ProbeMoment::zero(),
            ordinal: 0,
            piece: None,
        }
    }

    fn collision(contact: ContactKind, completeness: AnalysisCompleteness) -> Collision {
        Collision {
            participants: [grob("NoteHead"), grob("Stem")],
            contact,
            kind: CollisionKind::NoteStem,
            penetration: -0.3,
            interval: (0.0, 1.0),
            severity: crate::collision::CollisionSeverity::Medium,
            responsible: None,
            evidence: vec![EvidenceRef::Geometry {
                grob: grob("NoteHead"),
                field: "extent".to_owned(),
            }],
            completeness,
        }
    }

    #[test]
    fn a_complete_collision_produces_a_causal_claim_and_a_remedy() {
        let collisions = vec![collision(
            ContactKind::Collision,
            AnalysisCompleteness::Complete,
        )];
        let (claims, remedies) = collision_rules(&collisions, "2.26.0");
        assert_eq!(claims.len(), 1);
        assert_eq!(claims[0].rule_id, COLLISION_PENETRATION);
        assert_eq!(remedies.len(), 1);
    }

    #[test]
    fn an_incomplete_collision_produces_no_remedy() {
        let collisions = vec![collision(
            ContactKind::Collision,
            AnalysisCompleteness::Partial(vec![crate::analysis::MissingEvidence::new("x", "y")]),
        )];
        let (claims, remedies) = collision_rules(&collisions, "2.26.0");
        assert_eq!(claims.len(), 1);
        assert_eq!(claims[0].rule_id, COLLISION_INSUFFICIENT_EVIDENCE);
        assert!(remedies.is_empty());
    }

    #[test]
    fn a_proximity_finding_produces_no_claim_at_all() {
        let collisions = vec![collision(
            ContactKind::Proximity,
            AnalysisCompleteness::Complete,
        )];
        let (claims, _) = collision_rules(&collisions, "2.26.0");
        assert!(claims.is_empty());
    }
}
