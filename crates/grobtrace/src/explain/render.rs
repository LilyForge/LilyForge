// SPDX-License-Identifier: MIT OR Apache-2.0

//! Human/JSON projections and the committed documentation-link version mapping — never a runtime
//! web fetch: analysis does not scrape the web.

use super::claim::{Claim, ClaimValue, DocLink, Subject};

/// One documentation topic this crate knows how to link, keyed by a stable topic tag a rule
/// supplies (`"collision"`, `"break-permission"`, `"padding"`, ...).
struct TopicLink {
    topic: &'static str,
    /// The path segment appended to `https://lilypond.org/doc/v{line}/Documentation/`.
    path: &'static str,
}

const TOPICS: &[TopicLink] = &[
    TopicLink {
        topic: "collision",
        path: "notation/preventing-collisions",
    },
    TopicLink {
        topic: "padding",
        path: "notation/within-staff-objects",
    },
    TopicLink {
        topic: "break-permission",
        path: "notation/explicit-breaks",
    },
    TopicLink {
        topic: "spacing",
        path: "notation/horizontal-dimensions",
    },
];

/// The supported LilyPond lines this crate has a committed documentation mapping for: `2.24` and
/// `2.26`. A version outside this list resolves to `None` rather than a guessed URL.
const SUPPORTED_LINES: &[&str] = &["2.24", "2.26"];

/// The `major.minor` line for a full LilyPond version string (`"2.26.0"` → `"2.26"`), or `None`
/// when it does not parse as at least two dot-separated numeric components.
fn line_of(lilypond_version: &str) -> Option<String> {
    let mut parts = lilypond_version.split('.');
    let major = parts.next()?;
    let minor = parts.next()?;
    if major.chars().all(|c| c.is_ascii_digit()) && minor.chars().all(|c| c.is_ascii_digit()) {
        Some(format!("{major}.{minor}"))
    } else {
        None
    }
}

/// Resolve `topic` against the installed `lilypond_version`, from the committed table above —
/// `None` when the topic or the version's line is not one this crate has a mapping for, never a
/// best-guess URL.
#[must_use]
pub fn doc_link_for(lilypond_version: &str, topic: &str) -> Option<DocLink> {
    let line = line_of(lilypond_version)?;
    if !SUPPORTED_LINES.contains(&line.as_str()) {
        return None;
    }
    let entry = TOPICS.iter().find(|t| t.topic == topic)?;
    Some(DocLink {
        lilypond_line: line.clone(),
        url: format!(
            "https://lilypond.org/doc/v{line}/Documentation/{}",
            entry.path
        ),
    })
}

fn subject_text(subject: &Subject) -> String {
    match subject {
        Subject::Grob(id) => id.grob_type.clone(),
        Subject::Pair(a, b) => format!("{} and {}", a.grob_type, b.grob_type),
        Subject::Build => "this build".to_owned(),
    }
}

fn value_text(value: &ClaimValue) -> String {
    match value {
        ClaimValue::Tag(t) | ClaimValue::Text(t) => t.clone(),
        ClaimValue::Number(n) => format!("{n:.3}"),
        ClaimValue::Grob(id) => id.grob_type.clone(),
    }
}

/// One evidence-bound sentence for `claim` — deterministic, and never states more than the claim
/// itself carries.
#[must_use]
pub fn claim_sentence(claim: &Claim) -> String {
    format!(
        "{} {} {} ({} evidence item(s), rule {})",
        subject_text(&claim.subject),
        claim.predicate,
        value_text(&claim.object),
        claim.evidence.len(),
        claim.rule_id,
    )
}

/// Render every claim in `claims`, one sentence per line, in the claims' own (already
/// deterministic) order.
#[must_use]
pub fn narrative(claims: &[Claim]) -> String {
    claims
        .iter()
        .map(claim_sentence)
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn a_supported_line_and_known_topic_resolves_a_link() {
        let link = doc_link_for("2.26.0", "collision").unwrap();
        assert_eq!(link.lilypond_line, "2.26");
        assert!(link.url.contains("v2.26"));
    }

    #[test]
    fn an_unsupported_line_resolves_to_none_never_a_guess() {
        assert!(doc_link_for("2.20.0", "collision").is_none());
    }

    #[test]
    fn an_unknown_topic_resolves_to_none() {
        assert!(doc_link_for("2.26.0", "not-a-real-topic").is_none());
    }

    #[test]
    fn a_malformed_version_string_resolves_to_none() {
        assert!(doc_link_for("not-a-version", "collision").is_none());
    }
}
