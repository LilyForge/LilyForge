// SPDX-License-Identifier: MIT OR Apache-2.0

//! The explanation engine. [`claim`] defines the evidence-required typed claim graph, [`rules`] is
//! the deterministic rule catalogue, [`render`] projects claims to prose and resolves documentation
//! links. [`explain`] is the public entry point.
//!
//! # The hard rule, restated
//!
//! `docs/ARCHITECTURE.md` §3.9: the explanation engine states no cause that is not supported by
//! collected data. [`claim::Claim::new`] makes an evidence-less *causal* claim impossible to
//! construct; [`rules`]'s own functions are what decide, per finding, whether the available
//! evidence supports a causal claim at all or only an unknown/observation one.

pub mod claim;
pub mod render;
pub mod rules;

pub use claim::{Claim, ClaimValue, DocLink, Remedy, RemedyAction, RemedyRisk, RuleId, Subject};

use crate::analysis::AnalysisCompleteness;
use crate::collision::Collision;
use crate::diff::GeometryDiff;
use crate::provenance::chain::ProvenanceChain;
use groblens::manifest::GrobId;

/// Everything [`explain`] can draw on. Every field is optional except `lilypond_version`
/// (documentation links cannot resolve without it) — a caller composing only a collision report
/// supplies `collisions` and leaves the rest empty. Rules consume typed evidence and never inspect
/// raw prose logs when structured evidence exists (an absent typed input simply produces no claims
/// from the rules that need it, never a fallback to something less structured).
#[derive(Debug, Default)]
pub struct ExplanationInput<'a> {
    /// The installed LilyPond version, for documentation-link resolution.
    pub lilypond_version: String,
    /// Collision findings to explain.
    pub collisions: &'a [Collision],
    /// A geometric diff to explain, when the caller is asking "why did this change".
    pub diff: Option<&'a GeometryDiff>,
    /// Provenance chains for specific (grob, property) pairs a caller already resolved —
    /// [`rules::responsibility_rules`]'s own input; `crate::explain` never builds these itself
    /// (see that function's documentation for why).
    pub provenance: &'a [(GrobId, ProvenanceChain)],
}

/// The result of running every applicable rule over an [`ExplanationInput`].
#[derive(Debug)]
pub struct Explanation {
    /// Every claim produced, across every rule that fired, in deterministic order.
    pub claims: Vec<Claim>,
    /// Conditional remedies, one per causal claim that has one.
    pub remedies: Vec<Remedy>,
    /// The worst-case completeness across every input consulted.
    pub completeness: AnalysisCompleteness,
    /// Every distinct documentation link cited by a remedy.
    pub documentation: Vec<DocLink>,
    /// The rendered human narrative — one sentence per claim, in the same order as `claims`.
    pub narrative: String,
}

/// Run the full rule catalogue over `input` and render the result.
#[must_use]
pub fn explain(input: &ExplanationInput<'_>) -> Explanation {
    let mut claims = Vec::new();
    let mut remedies = Vec::new();
    let mut completeness = AnalysisCompleteness::Complete;

    if !input.collisions.is_empty() {
        let (collision_claims, collision_remedies) =
            rules::collision_rules(input.collisions, &input.lilypond_version);
        claims.extend(collision_claims);
        remedies.extend(collision_remedies);
        for collision in input.collisions {
            completeness = completeness.clone().merge(collision.completeness.clone());
        }
        claims.extend(rules::responsibility_rules(
            input.collisions,
            input.provenance,
        ));
    }

    if let Some(diff) = input.diff {
        claims.extend(rules::diff_rules(diff));
        completeness = completeness.merge(diff.completeness.clone());
    }

    claims.sort_by(|a, b| a.rule_id.0.cmp(b.rule_id.0));

    let mut documentation: Vec<DocLink> = remedies
        .iter()
        .filter_map(|r| r.documentation.clone())
        .collect();
    documentation.sort_by(|a, b| a.url.cmp(&b.url));
    documentation.dedup();

    let narrative = render::narrative(&claims);

    Explanation {
        claims,
        remedies,
        completeness,
        documentation,
        narrative,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::collision::{CollisionKind, CollisionSeverity, ContactKind};
    use crate::provenance::chain::EvidenceRef;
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

    #[test]
    fn an_empty_input_produces_an_empty_but_complete_explanation() {
        let input = ExplanationInput {
            lilypond_version: "2.26.0".to_owned(),
            ..ExplanationInput::default()
        };
        let explanation = explain(&input);
        assert!(explanation.claims.is_empty());
        assert_eq!(explanation.completeness, AnalysisCompleteness::Complete);
    }

    #[test]
    fn a_real_collision_produces_a_claim_a_remedy_and_a_doc_link() {
        let collisions = vec![Collision {
            participants: [grob("NoteHead"), grob("Stem")],
            contact: ContactKind::Collision,
            kind: CollisionKind::NoteStem,
            penetration: -0.2,
            interval: (0.0, 1.0),
            severity: CollisionSeverity::Medium,
            responsible: None,
            evidence: vec![EvidenceRef::Geometry {
                grob: grob("NoteHead"),
                field: "extent".to_owned(),
            }],
            completeness: AnalysisCompleteness::Complete,
        }];
        let input = ExplanationInput {
            lilypond_version: "2.26.0".to_owned(),
            collisions: &collisions,
            ..ExplanationInput::default()
        };
        let explanation = explain(&input);
        assert_eq!(explanation.claims.len(), 1);
        assert_eq!(explanation.remedies.len(), 1);
        assert!(!explanation.documentation.is_empty());
        assert!(!explanation.narrative.is_empty());
    }

    #[test]
    fn removing_a_claims_evidence_is_impossible_through_the_public_api() {
        // The property test the design asks for: there is no constructor path that produces a `Claim`
        // with empty evidence, because `Claim::new` requires `first_evidence` positionally.
        let claim = Claim::new(
            RuleId("test"),
            Subject::Grob(grob("NoteHead")),
            "observed-alongside",
            ClaimValue::Tag("x".to_owned()),
            EvidenceRef::Manifest("f".to_owned()),
            [],
        );
        assert!(!claim.evidence.is_empty());
    }
}
