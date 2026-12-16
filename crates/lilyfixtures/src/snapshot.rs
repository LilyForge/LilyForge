// SPDX-License-Identifier: MIT OR Apache-2.0

//! Snapshot helpers, and the naming convention that keeps them apart.
//!
//! # The convention
//!
//! **`<crate>__<subject>`**, lower case, `_` between words, `__` between the two parts.
//!
//! ```text
//! lilytool__dhelp_2_26_0
//! lilyparse__markup_mode_tree
//! groblens__manifest_v1
//! ```
//!
//! `insta` writes a snapshot to `<crate>/tests/snapshots/<test file>__<name>.snap`, so two crates
//! cannot collide with each other. The convention exists because the same fixture is snapshotted by
//! several crates — the parser's tree, the builder's log, the inspector's manifest — and a review
//! that sees `bare_note.snap` three times in three directories cannot tell which is which. With the
//! crate in the name, every snapshot says what produced it wherever it is read.
//!
//! Nothing enforces this mechanically. [`snapshot_name`] is the way to get it right without
//! remembering it, and `tests/corpus.rs` checks the names this crate's own helpers produce.

use crate::corpus::Fixture;

/// The separator between the crate name and the subject.
const SEPARATOR: &str = "__";

/// A snapshot name following the convention.
///
/// # Examples
///
/// ```
/// use lilyfixtures::snapshot_name;
///
/// assert_eq!(snapshot_name("lilytool", "dhelp 2.26.0"), "lilytool__dhelp_2_26_0");
/// // Idempotent: a subject that already carries the prefix is not given a second one.
/// assert_eq!(
///     snapshot_name("lilytool", "lilytool__dhelp_2_26_0"),
///     "lilytool__dhelp_2_26_0"
/// );
/// ```
#[must_use]
pub fn snapshot_name(crate_name: &str, subject: &str) -> String {
    let subject = normalise(subject);
    let crate_name = normalise(crate_name);

    if subject.starts_with(&format!("{crate_name}{SEPARATOR}")) {
        return subject;
    }
    format!("{crate_name}{SEPARATOR}{subject}")
}

/// The snapshot name for one fixture, as seen by one crate.
///
/// The fixture's identifier is `category/name`; the `/` becomes `_`, so
/// `lilyparse` snapshotting `errors/unknown-command` gets `lilyparse__errors_unknown_command`.
///
/// # Examples
///
/// ```no_run
/// # use lilyfixtures::{Corpus, fixture_snapshot_name};
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let corpus = Corpus::load()?;
/// let fixture = corpus.get("minimal/bare-note").expect("a corpus fixture");
/// assert_eq!(
///     fixture_snapshot_name("lilyparse", fixture),
///     "lilyparse__minimal_bare_note"
/// );
/// # Ok(())
/// # }
/// ```
#[must_use]
pub fn fixture_snapshot_name(crate_name: &str, fixture: &Fixture) -> String {
    snapshot_name(crate_name, fixture.id())
}

/// Lower case, with everything that is not a letter or a digit collapsed to `_`.
///
/// `__` survives, because it is the convention's own separator. Leading and trailing separators are
/// trimmed, so `errors/` and `errors` produce the same name.
fn normalise(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut previous_was_separator = false;

    for character in text.chars() {
        if character.is_ascii_alphanumeric() {
            out.push(character.to_ascii_lowercase());
            previous_was_separator = false;
        } else if character == '_' {
            // Preserved verbatim, so that a caller writing `lilytool__x` keeps its double
            // separator rather than having it collapsed to one.
            out.push('_');
            previous_was_separator = false;
        } else if !previous_was_separator {
            out.push('_');
            previous_was_separator = true;
        }
    }

    out.trim_matches('_').to_owned()
}

/// `insta` settings that place a snapshot under the calling crate and describe where it came from.
///
/// The description is the part that pays off in review: a `.snap` file whose header says
/// "produced by lilyparse from fixture errors/unknown-command" needs no archaeology.
///
/// # Examples
///
/// ```
/// # use lilyfixtures::insta_settings;
/// let settings = insta_settings("lilytool", "the 2.26.0 option listing");
///
/// // In a real test the body would assert a snapshot:
/// //
/// //     settings.bind(|| {
/// //         insta::assert_snapshot!(snapshot_name("lilytool", "dhelp 2.26.0"), rendered);
/// //     });
/// //
/// // which is left out here because a doctest that writes a snapshot file writes it into the
/// // source tree, and fails the first time it runs because there is nothing to compare against.
/// settings.bind(|| {
///     assert_eq!(insta::Settings::clone_current().description(), Some("produced by lilytool: the 2.26.0 option listing"));
/// });
/// ```
#[must_use]
pub fn insta_settings(crate_name: &str, description: &str) -> insta::Settings {
    let mut settings = insta::Settings::clone_current();
    settings.set_description(format!("produced by {crate_name}: {description}"));
    // The module path adds nothing once the name carries the crate, and it makes the file name
    // change whenever a test is moved between modules.
    settings.set_prepend_module_to_snapshot(false);
    settings
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code; the allowance is an
    // inner attribute on the `#[cfg(test)]` module and nowhere wider.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn a_name_carries_its_crate_and_is_safe_as_a_file_name() {
        let name = snapshot_name("lilyparse", "markup/nested arity");
        assert_eq!(name, "lilyparse__markup_nested_arity");
        assert!(name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'));
    }

    #[test]
    fn a_version_number_becomes_underscores_rather_than_full_stops() {
        assert_eq!(
            snapshot_name("lilytool", "dhelp 2.26.0"),
            "lilytool__dhelp_2_26_0"
        );
    }

    #[test]
    fn naming_is_idempotent_so_a_prefixed_subject_is_not_prefixed_twice() {
        let once = snapshot_name("lilytool", "dhelp");
        assert_eq!(snapshot_name("lilytool", &once), once);
    }

    #[test]
    fn two_crates_snapshotting_one_fixture_get_two_names() {
        let parser = snapshot_name("lilyparse", "errors/unknown-command");
        let builder = snapshot_name("lilybuild", "errors/unknown-command");
        assert_ne!(parser, builder);
        assert!(parser.starts_with("lilyparse__"));
        assert!(builder.starts_with("lilybuild__"));
    }

    #[test]
    fn punctuation_and_non_ascii_collapse_rather_than_reaching_a_file_name() {
        assert_eq!(
            snapshot_name("lilyfixtures", "unicode/sinfonía-española"),
            "lilyfixtures__unicode_sinfon_a_espa_ola"
        );
        assert_eq!(snapshot_name("x", "  spaced  out  "), "x__spaced_out");
    }
}
