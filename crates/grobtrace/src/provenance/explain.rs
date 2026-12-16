// SPDX-License-Identifier: MIT OR Apache-2.0

//! Evidence-bound provenance sentences — the narrow rendering step between a
//! [`super::chain::ProvenanceChain`] (data) and displayed prose. Every sentence this module
//! produces names the [`super::chain::EvidenceRef`] it comes from; it never states a cause the
//! chain's own contributions do not already carry. The general, measurement-driven explanation
//! engine (collision/spacing prose) is [`crate::explain`] — this module only ever renders what a
//! `ProvenanceChain` already proved.

use super::chain::{ContributionDisposition, ContributionOrigin, ProvenanceChain};

/// One evidence-bound sentence about a chain's winner, or the lack of one.
#[must_use]
pub fn summarize(chain: &ProvenanceChain) -> String {
    let Some(index) = chain.winner else {
        let ambiguous = chain
            .contributions
            .iter()
            .filter(|c| c.disposition == ContributionDisposition::Applied)
            .count();
        return if ambiguous > 1 {
            format!("ambiguous: {ambiguous} equally supported candidates, no winner selected")
        } else {
            "unresolved: no candidate is confirmed by the collected evidence".to_owned()
        };
    };
    let contribution = &chain.contributions[index];
    format!(
        "{} — {}",
        origin_phrase(contribution.origin),
        contribution.reason
    )
}

/// One sentence per rejected contribution, each naming its own disposition and reason — the answer
/// to "why did this override not work?".
#[must_use]
pub fn rejections(chain: &ProvenanceChain) -> Vec<String> {
    chain
        .contributions
        .iter()
        .enumerate()
        .filter(|(index, c)| {
            Some(*index) != chain.winner && c.disposition != ContributionDisposition::Applied
        })
        .map(|(_, c)| {
            format!(
                "{} — {:?}: {}",
                origin_phrase(c.origin),
                c.disposition,
                c.reason
            )
        })
        .collect()
}

fn origin_phrase(origin: ContributionOrigin) -> &'static str {
    match origin {
        ContributionOrigin::BuiltinDefault => "the grob-description default",
        ContributionOrigin::Override => "a persistent \\override",
        ContributionOrigin::Once => "a \\once override",
        ContributionOrigin::Tweak => "a \\tweak",
        ContributionOrigin::Revert => "a \\revert",
        ContributionOrigin::ContextSet => "a \\set",
        ContributionOrigin::GrobCreated => "grob creation",
        ContributionOrigin::EngraverAssigned => "engraver assignment",
        ContributionOrigin::PropertyObserved => "an observed runtime value",
    }
}
