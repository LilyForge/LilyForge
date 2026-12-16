// SPDX-License-Identifier: MIT OR Apache-2.0

//! The gate for tests that need a real LilyPond.
//!
//! # A skipped test is not a passing test
//!
//! `docs/CONVENTIONS.md` §6 is explicit: tests requiring a real LilyPond are skipped **with a clear
//! message**, never silently passed. The failure mode this prevents is specific and has happened to
//! every project that has ever gated a test on an external tool — CI stops installing the tool, the
//! gated tests all skip, the suite goes green, and nobody notices for six months that the only
//! tests exercising the compiler have not run since March.
//!
//! So [`require_lilypond`] **prints**, visibly, on standard error, every time it returns `None`.
//! Not `tracing::debug!`, which a test binary has no subscriber for and would discard; a real write
//! to the terminal that a person watching `cargo test` sees.
//!
//! The write goes through [`std::io::Write`] rather than `eprintln!`, which the workspace lint
//! table denies outside `apps/lilyforge-cli`. That is not a workaround for the lint: it is the
//! mechanism `docs/CONVENTIONS.md` §10.2 already names for `apps/lilyls-server`'s startup banner,
//! and it is used here for the same reason — this output is a message to a human at a terminal, not
//! a diagnostic, and it must not require a subscriber to appear.
//!
//! # Where the discovered toolchain is cached
//!
//! In a process-wide [`OnceLock`]. Discovery costs two process spawns, and a test suite that calls
//! this from forty tests should pay for it once. This is the one global in the ecosystem and it is
//! confined to test support: `ToolchainRegistry` itself is deliberately not a singleton
//! (see [`lilytool::registry`]), and nothing here is reachable from an application.

use std::fmt::Write as _;
use std::io::Write as _;
use std::sync::OnceLock;

use lilycore::cancel::CancellationToken;
use lilycore::vfs::VfsPath;
use lilytool::{
    DiscoveryOptions, LilyPondVersion, Platform, Toolchain, ToolchainDiscovery,
    MINIMUM_SUPPORTED_VERSION,
};

/// The environment variable that skips every gated test even where LilyPond is installed.
///
/// For a contributor who wants a fast inner loop, and for bisecting a failure that is not about the
/// compiler. Setting it still prints the skip message, so the suite never looks complete when it is
/// not.
pub const SKIP_VARIABLE: &str = "LILYFORGE_SKIP_LILYPOND_TESTS";

/// The result of the one discovery this process performs: every supported toolchain found, newest
/// last. [`require_lilypond`] hands back the newest of them.
static DISCOVERED: OnceLock<Vec<Toolchain>> = OnceLock::new();

/// The LilyPond to run gated tests against, or `None` with a visible message.
///
/// Discovery happens once per process; every call after the first is a lock-free read.
///
/// **Blocks** on the first call, for the two process spawns identification costs (contract AC-5).
///
/// # Examples
///
/// The shape every gated test takes. It has no assertion for the absent case on purpose: the point
/// is that the test does nothing and says so, rather than asserting something vacuous.
///
/// ```
/// # use lilyfixtures::require_lilypond;
/// // In a real test file this carries `#[test]`.
/// fn a_gated_test() {
///     let Some(toolchain) = require_lilypond() else {
///         return;
///     };
///     assert!(toolchain.version() >= "2.24".parse().expect("a version"));
/// }
/// a_gated_test();
/// ```
#[must_use]
pub fn require_lilypond() -> Option<Toolchain> {
    DISCOVERED.get_or_init(discover).last().cloned()
}

/// **Every** installed supported LilyPond, oldest first, or an empty list with a visible message.
///
/// For the differential tests whose claim is about *releases* rather than about one compiler — the
/// performer's byte-identical MIDI, the expressive interpretation's byte-identical SVG — where
/// running against the newest installation only would leave the claim untested on the oldest one a
/// user may have. A caller reports which versions it ran against, so a one-installation machine
/// cannot be mistaken for a two-installation one.
///
/// Discovery happens once per process, shared with [`require_lilypond`].
#[must_use]
pub fn every_lilypond() -> Vec<Toolchain> {
    DISCOVERED.get_or_init(discover).clone()
}

/// Whether a real LilyPond is available, without cloning the toolchain.
#[must_use]
pub fn lilypond_available() -> bool {
    !DISCOVERED.get_or_init(discover).is_empty()
}

fn discover() -> Vec<Toolchain> {
    if std::env::var_os(SKIP_VARIABLE).is_some() {
        announce_skip(&format!(
            "{SKIP_VARIABLE} is set, so every test that needs a real LilyPond is being skipped."
        ));
        return Vec::new();
    }

    let cache_dir = match cache_directory() {
        Ok(directory) => directory,
        Err(reason) => {
            announce_skip(&format!(
                "cannot resolve a cache directory for toolchain discovery ({reason}), so every \
                 test that needs a real LilyPond is being skipped."
            ));
            return Vec::new();
        }
    };

    let discovery =
        ToolchainDiscovery::new().with_cache(match lilytool::CapabilityCache::under(&cache_dir) {
            Ok(cache) => cache,
            Err(error) => {
                announce_skip(&format!(
                    "cannot open the capability cache ({error}), so every test that needs a real \
                 LilyPond is being skipped."
                ));
                return Vec::new();
            }
        });

    let report = match discovery.discover(&DiscoveryOptions::default(), &CancellationToken::new()) {
        Ok(report) => report,
        Err(error) => {
            announce_skip(&format!(
                "toolchain discovery failed ({error}), so every test that needs a real LilyPond \
                 is being skipped."
            ));
            return Vec::new();
        }
    };

    let mut supported: Vec<Toolchain> = report
        .toolchains
        .into_iter()
        .filter(|toolchain| toolchain.version() >= MINIMUM_SUPPORTED_VERSION)
        .collect();
    supported.sort_by_key(Toolchain::version);
    // One entry per release: two paths to the same version would double every differential's work
    // and prove nothing the first of them has not already proved.
    supported.dedup_by_key(|toolchain| toolchain.version());

    if !supported.is_empty() {
        for toolchain in &supported {
            announce(&format!(
                "lilyfixtures: gated tests will run against LilyPond {} at {}.",
                toolchain.version(),
                toolchain.binary()
            ));
        }
        return supported;
    }

    let mut message = format!(
        "no LilyPond {MINIMUM_SUPPORTED_VERSION} or later was found, so every test that needs a \
         real LilyPond is being skipped."
    );
    for rejected in &report.rejected {
        let _ = write!(
            message,
            "\n    rejected {}: {}",
            rejected.path, rejected.reason
        );
    }
    let _ = write!(message, "\n    {}", Platform::HOST.installation_advice());
    announce_skip(&message);
    Vec::new()
}

/// Where the capability cache goes for a test run.
///
/// The platform cache directory, honouring `lilycore`'s `LILYFORGE_CACHE_DIR` override — which CI
/// sets, so that a test run never writes into a contributor's real cache and never depends on what
/// a previous one left there.
fn cache_directory() -> Result<VfsPath, lilycore::error::CoreError> {
    Ok(lilycore::config::ConfigDirs::discover()?
        .cache_dir()
        .clone())
}

/// Print a skip notice where a person running `cargo test` will see it.
fn announce_skip(reason: &str) {
    announce(&format!("lilyfixtures: SKIPPING — {reason}"));
}

pub(crate) fn announce(message: &str) {
    // `tracing` as well, for a run that has a subscriber and is collecting structured output.
    tracing::warn!(%message, "lilyfixtures gate");

    // And to the terminal regardless, because a test binary usually has no subscriber and the
    // whole point of this module is that a skip is impossible to miss.
    let mut stderr = std::io::stderr().lock();
    // A terminal that cannot be written to is not a reason to fail a test suite.
    let _ = writeln!(stderr, "{message}");
    let _ = stderr.flush();
}

/// The minimum version gated tests require, for a test that wants to state it.
#[must_use]
pub const fn minimum_version() -> LilyPondVersion {
    MINIMUM_SUPPORTED_VERSION
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code; the allowance is an
    // inner attribute on the `#[cfg(test)]` module and nowhere wider.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn the_gate_answers_consistently_within_a_process() {
        // Whether or not LilyPond is installed, the answer does not change between calls — the
        // whole suite must agree about whether it is running gated tests.
        assert_eq!(require_lilypond().is_some(), lilypond_available());
        assert_eq!(require_lilypond().is_some(), require_lilypond().is_some());
        // `require_lilypond` is the newest of `every_lilypond`, and they agree about availability.
        let every = every_lilypond();
        assert_eq!(every.is_empty(), require_lilypond().is_none());
        assert_eq!(
            every.last().map(Toolchain::version),
            require_lilypond().map(|toolchain| toolchain.version())
        );
    }

    #[test]
    fn the_minimum_is_the_one_lilytool_declares() {
        assert_eq!(minimum_version(), MINIMUM_SUPPORTED_VERSION);
        assert_eq!(minimum_version(), LilyPondVersion::new(2, 24, 0));
    }
}
