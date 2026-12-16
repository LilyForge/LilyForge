// SPDX-License-Identifier: MIT OR Apache-2.0

//! Static diagnostics: the `LP0001…` catalogue and the conversion from every fact the parser and
//! the semantic model defer into a [`lilycore::diagnostic::Diagnostic`].
//!
//! **Owns**: [`catalogue`]'s `const DiagnosticCode`s and [`NameKind`], and [`convert`]'s pure
//! conversion functions. This module also owns the one shared piece both need: a bounded,
//! ranked edit-distance suggestion helper, so that [`convert`]'s several suggestion sites (a
//! pitch, an unknown name, an unresolved reference) share one bound rather than each choosing its
//! own.

mod analyze;
pub mod catalogue;
pub mod convert;

pub use analyze::analyze_file;
pub use catalogue::{
    NameKind, MISSCOPED_OVERRIDE, MISSING_VERSION, OUTDATED_VERSION, SYNTAX_ERROR, UNKNOWN_NAME,
    UNRESOLVED_PITCH, UNRESOLVED_REFERENCE,
};
pub use convert::{
    missing_version_diagnostic, outdated_version_diagnostic, override_site_to_diagnostic,
    syntax_error_to_diagnostic, unknown_music_function_diagnostic, unknown_name_diagnostic,
    unresolved_pitch_diagnostic, unresolved_reference_diagnostic,
};

/// Rank `candidates` by Levenshtein distance to `word`, keeping only those within `word`'s own
/// bound (half its character count, rounded up, and never zero — matching
/// `lilyproject::manifest::closest_match`'s own bound for the same reason: a one- or two-character
/// word makes almost every candidate "close") and capping the result at **two**, nearest first.
///
/// The rule: a diagnostic offering ten equally-plausible misspellings is not more helpful than one.
#[must_use]
pub fn suggest<'a>(word: &str, candidates: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    let length = word.chars().count();
    if length == 0 {
        return Vec::new();
    }
    let bound = length.div_ceil(2).max(1);
    let mut ranked: Vec<(usize, &str)> = candidates
        .into_iter()
        .map(|candidate| (strsim::levenshtein(word, candidate), candidate))
        .filter(|&(distance, _)| distance > 0 && distance <= bound)
        .collect();
    ranked.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(right.1)));
    ranked
        .into_iter()
        .take(2)
        .map(|(_, candidate)| candidate)
        .collect()
}

/// Render `suggestions` as a message suffix: `""`, `"; did you mean `a`?"`, or
/// `"; did you mean `a` or `b`?"`.
#[must_use]
pub fn format_suggestions(suggestions: &[&str]) -> String {
    match suggestions {
        [] => String::new(),
        [only] => format!("; did you mean `{only}`?"),
        [first, second, ..] => format!("; did you mean `{first}` or `{second}`?"),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn a_close_typo_is_suggested() {
        let suggestions = suggest("NoteHed", ["NoteHead", "Stem", "Beam"]);
        assert_eq!(suggestions, vec!["NoteHead"]);
    }

    #[test]
    fn a_wildly_different_word_suggests_nothing() {
        let suggestions = suggest("Zzzzzzzzz", ["NoteHead", "Stem", "Beam"]);
        assert!(suggestions.is_empty());
    }

    #[test]
    fn at_most_two_suggestions_are_returned_nearest_first() {
        let suggestions = suggest("Stemm", ["Stem", "Stems", "Stemma", "Beam"]);
        assert!(suggestions.len() <= 2, "{suggestions:?}");
        assert_eq!(suggestions.first(), Some(&"Stem"));
    }

    #[test]
    fn an_exact_match_is_never_suggested_to_itself() {
        assert!(suggest("Stem", ["Stem"]).is_empty());
    }

    #[test]
    fn message_formatting_handles_zero_one_and_two_suggestions() {
        assert_eq!(format_suggestions(&[]), "");
        assert_eq!(format_suggestions(&["a"]), "; did you mean `a`?");
        assert_eq!(
            format_suggestions(&["a", "b"]),
            "; did you mean `a` or `b`?"
        );
    }
}
