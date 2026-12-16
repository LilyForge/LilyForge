// SPDX-License-Identifier: MIT OR Apache-2.0

//! Capability probing against **captured output from real LilyPond installations**.
//!
//! These tests need no LilyPond. That is the point: they run on every CI runner, and they are what
//! guarantees that `lilytool` keeps understanding 2.24 after everybody's machine has moved to 2.26.
//!
//! The files under `tests/data/` and their provenance are documented in
//! `tests/data/PROVENANCE.md`. They were captured, not written.

// `docs/CONVENTIONS.md` §10.2, carve-out 1: a file under `tests/` is compiled as a crate of its own
// containing nothing but test code, so the allowance is a crate-level inner attribute here.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lilytool::{Backend, Capabilities, LilyPondVersion, REQUIRED_OPTIONS};

const DHELP_224: &str = include_str!("data/dhelp-2.24.4.txt");
const DHELP_226: &str = include_str!("data/dhelp-2.26.0.txt");
const HELP_224: &str = include_str!("data/help-2.24.4.txt");
const HELP_226: &str = include_str!("data/help-2.26.0.txt");
const HELP_226_IT: &str = include_str!("data/help-2.26.0-it_IT.txt");
const VERSION_224: &str = include_str!("data/version-2.24.4.txt");
const VERSION_226: &str = include_str!("data/version-2.26.0.txt");
const VERSION_226_IT: &str = include_str!("data/version-2.26.0-it_IT.txt");

fn capabilities_224() -> Capabilities {
    Capabilities::from_probe_output(DHELP_224, Some(HELP_224)).expect("2.24.4 output is a listing")
}

fn capabilities_226() -> Capabilities {
    Capabilities::from_probe_output(DHELP_226, Some(HELP_226)).expect("2.26.0 output is a listing")
}

/// Capabilities are probed, never assumed from the version number.
///
/// Two captured listings produce two different [`Capabilities`], and the difference is real rather
/// than incidental. Nothing in the code path that produced them looked at a version number — the
/// two functions above pass text and nothing else.
#[test]
fn two_versions_produce_different_capabilities_without_any_version_being_compared() {
    let older = capabilities_224();
    let newer = capabilities_226();

    assert_ne!(older, newer);

    // Cairo arrived after 2.24. Read out of the `backend` option's own description, both times.
    assert_eq!(older.backends(), [Backend::Ps, Backend::Svg]);
    assert_eq!(
        newer.backends(),
        [Backend::Ps, Backend::Cairo, Backend::Svg]
    );
    assert!(!older.supports_backend(&Backend::Cairo));
    assert!(newer.supports_backend(&Backend::Cairo));

    // Options that exist in exactly one of the two.
    assert!(older.supports_option("svg-woff"));
    assert!(!newer.supports_option("svg-woff"));
    for added in ["first", "last", "read-file-list", "staff-size"] {
        assert!(!older.supports_option(added), "{added}");
        assert!(newer.supports_option(added), "{added}");
    }

    assert!(newer.options().len() > older.options().len());
}

/// ADR-0007 makes SVG the inspection substrate for the whole ecosystem. If a release ever loses it,
/// `groblens` and `grobtrace` have no substrate, and finding that out here is the cheapest place.
#[test]
fn every_captured_release_offers_the_svg_backend() {
    for (name, capabilities) in [
        ("2.24.4", capabilities_224()),
        ("2.26.0", capabilities_226()),
    ] {
        assert!(capabilities.supports_backend(&Backend::Svg), "{name}");
    }
}

/// The options this codebase depends on, checked against probed data rather than assumed.
#[test]
fn both_captured_releases_have_every_option_this_codebase_uses() {
    for (name, capabilities) in [
        ("2.24.4", capabilities_224()),
        ("2.26.0", capabilities_226()),
    ] {
        assert_eq!(
            capabilities.missing_required_options(),
            Vec::<&str>::new(),
            "{name} is missing options {REQUIRED_OPTIONS:?} needs"
        );
    }
}

/// The defaults, verbatim as LilyPond prints them.
///
/// `point-and-click` defaults to `#t` and everything else LilyForge switches on defaults to `#f`,
/// which is why `lilybuild` has to pass them explicitly. `include-settings` is the awkward one: its
/// default contains a nested pair of parentheses, and a parser that scans for the first `)`
/// truncates it.
#[test]
fn defaults_are_the_scheme_data_lilypond_printed() {
    let newer = capabilities_226();
    assert_eq!(newer.option_default("point-and-click"), Some("#t"));
    assert_eq!(newer.option_default("crop"), Some("#f"));
    assert_eq!(newer.option_default("include-settings"), Some("'()"));
    assert_eq!(newer.option_default("backend"), Some("'ps"));
    assert_eq!(newer.option_default("paper-size"), Some("\"a4\""));
    assert_eq!(newer.option_default("max-markup-depth"), Some("1024"));
    // A datadir default is a quoted path, and the quotation marks are part of the datum.
    assert!(newer
        .option_default("datadir")
        .is_some_and(|datadir| datadir.starts_with('"') && datadir.ends_with('"')));

    // 2.24 spells the same default the same way, so nothing downstream needs to branch.
    assert_eq!(
        capabilities_224().option_default("point-and-click"),
        Some("#t")
    );
}

/// The format list, from a real `--help` on both releases and in two languages.
#[test]
fn formats_are_read_from_real_help_output_in_any_language() {
    let expected = ["pdf", "svg", "png", "ps", "eps"];
    assert_eq!(capabilities_224().formats(), expected);
    assert_eq!(capabilities_226().formats(), expected);

    // The Italian `--help` translates every description and no option spelling.
    let italian = Capabilities::from_probe_output(DHELP_226, Some(HELP_226_IT)).unwrap();
    assert_eq!(italian.formats(), expected);
    assert_ne!(HELP_226, HELP_226_IT, "the two captures are the same file");
}

/// For the half that can be checked without a LilyPond: the banner parsers do not depend on the
/// locale.
#[test]
fn the_version_banner_parses_identically_in_english_and_italian() {
    assert_eq!(
        LilyPondVersion::from_version_banner(VERSION_226),
        Some(LilyPondVersion::new(2, 26, 0))
    );
    assert_eq!(
        LilyPondVersion::from_version_banner(VERSION_226_IT),
        Some(LilyPondVersion::new(2, 26, 0))
    );
    assert_eq!(
        LilyPondVersion::from_version_banner(VERSION_224),
        Some(LilyPondVersion::new(2, 24, 4))
    );

    // And the two captures really are different text, so the assertion above is not vacuous.
    assert!(VERSION_226_IT.contains("in esecuzione"), "{VERSION_226_IT}");
    assert!(VERSION_226.contains("running"), "{VERSION_226}");
}

/// The full parsed option set, as a snapshot.
///
/// A snapshot rather than a list of assertions because the interesting property is that *nothing*
/// moves: a change to the parser that quietly drops one option in eight would pass every targeted
/// assertion above and fail here. `insta`'s naming convention is documented in
/// `crates/lilyfixtures/src/snapshot.rs`; these two are prefixed with the crate to keep them from
/// colliding with another crate's.
#[test]
fn the_parsed_option_sets_are_stable() {
    let rendered = |capabilities: &Capabilities| {
        capabilities
            .options()
            .iter()
            .map(|option| {
                format!(
                    "{} = {}",
                    option.name,
                    option.default.as_deref().unwrap_or("<none>")
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };

    insta::assert_snapshot!("lilytool__dhelp_2_24_4", rendered(&capabilities_224()));
    insta::assert_snapshot!("lilytool__dhelp_2_26_0", rendered(&capabilities_226()));
}

/// Output that is not an option listing is refused rather than parsed into an empty capability set,
/// which would claim the installation supports nothing.
#[test]
fn output_from_something_that_is_not_lilypond_is_refused() {
    for text in [
        "",
        "bash: lilypond: command not found\n",
        "GNU bash, version 5.2.37(1)-release\n",
        "Options supported by `ly:set-option':\n",
    ] {
        assert!(Capabilities::from_option_help(text).is_err(), "{text:?}");
    }
}
