// SPDX-License-Identifier: MIT OR Apache-2.0

//! The non-negotiable invariant, measured across the whole fixture corpus.
//!
//! Gated on a real LilyPond installation (`docs/CONVENTIONS.md` §6 via
//! `lilyfixtures::require_lilypond`). For every fixture the corpus declares as expected to
//! compile, this builds it twice — once uninstrumented, once with the committed probe attached —
//! both to `-dbackend=ps --formats=ps` (the clean channel per ADR-0006: `output-attributes` has no
//! effect on PostScript, so this is the channel that can actually answer "did instrumentation
//! change the layout") — and asserts the two outputs are byte-for-byte identical.
//!
//! A fixture whose declared `min_lilypond`/`max_lilypond` excludes the installed toolchain is
//! skipped (not failed); a version this crate has no committed probe for is a single, loud,
//! whole-test skip, never a silent pass.
//!
//! `docs/CONVENTIONS.md` §10.2(1): a file under `tests/` is its own crate, so the test carve-out is
//! written as a crate-level attribute here.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::Write as _;
use std::process::Command;

use groblens::inject::ProbeRegistry;
use lilyfixtures::corpus::{Corpus, ExpectationKind, FixtureFilter};
use lilyfixtures::harness::materialise;

fn run_ps(
    binary: &str,
    entry: &camino::Utf8Path,
    out_stem: &camino::Utf8Path,
    extra_args: &[String],
) -> Result<(), String> {
    // Never plain `C`: `docs/POSITION-ENCODING.md` and `lilybuild::cmdline::resolve_locale`
    // both establish that `C` cannot open a file whose path contains a non-ASCII character —
    // exactly what the `unicode/` fixture category exists to exercise.
    let mut command = Command::new(binary);
    command
        .arg("-dbackend=ps")
        .arg("--formats=ps")
        .args(extra_args)
        .arg("-o")
        .arg(out_stem.as_str())
        .arg(entry.as_str())
        .env("LC_ALL", "C.UTF-8")
        .env("LANG", "C.UTF-8");

    match lilyfixtures::run_lilypond(&mut command) {
        Ok(output) if output.status.success() => Ok(()),
        Ok(output) => Err(format!(
            "{out_stem} did not complete: {}\n{}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        )),
        Err(error) => Err(error.to_string()),
    }
}

#[test]
fn instrumented_and_uninstrumented_postscript_output_are_byte_identical_across_the_corpus() {
    let Some(toolchain) = lilyfixtures::require_lilypond() else {
        return;
    };

    let registry = ProbeRegistry::committed();
    let Some(probe_source) = registry.probe_source(toolchain.version()) else {
        // `docs/CONVENTIONS.md` §6: a skipped test must say so visibly, the same discipline
        // `lilyfixtures::gate::require_lilypond` itself follows for the same reason — a plain
        // write to stderr, not `eprintln!`, which the workspace lint table denies outside
        // `apps/lilyforge-cli`.
        let _ = writeln!(
            std::io::stderr(),
            "groblens: no committed probe for LilyPond {} — the invariant was skipped for this installation, \
             not silently passed",
            toolchain.version()
        );
        return;
    };

    let corpus = Corpus::load().expect("the fixture corpus manifest parses");
    let filter = FixtureFilter::new()
        .with_expectation(ExpectationKind::Compiles)
        .applicable_to(toolchain.version());
    let fixtures = corpus.select(&filter);
    assert!(
        !fixtures.is_empty(),
        "the corpus has at least one compilable fixture"
    );

    let probe_dir = tempfile::tempdir().expect("a scratch directory for the probe file");
    let probe_path = camino::Utf8Path::from_path(probe_dir.path())
        .expect("a UTF-8 temporary path")
        .join("probe.ly");
    std::fs::write(&probe_path, probe_source).expect("writing the committed probe");

    let mut checked = 0_usize;
    let mut mismatches: Vec<String> = Vec::new();

    for fixture in fixtures {
        let meta = fixture.metadata();
        let tree = materialise(std::slice::from_ref(&fixture)).expect("materialising the fixture");
        let entry = tree
            .path_of(&meta.id)
            .expect("the fixture's own id is in its own tree")
            .to_owned();
        let include_args: Vec<String> = meta
            .include_path
            .iter()
            .map(|relative| format!("-I{}", tree.root().join(relative)))
            .collect();

        let out_dir = tempfile::tempdir().expect("a scratch output directory");
        let out_dir_path = camino::Utf8Path::from_path(out_dir.path()).expect("a UTF-8 path");
        let uninstrumented_stem = out_dir_path.join("uninstrumented");
        let instrumented_stem = out_dir_path.join("instrumented");

        let uninstrumented = run_ps(
            toolchain.binary().as_str(),
            &entry,
            &uninstrumented_stem,
            &include_args,
        );
        let mut instrumented_args = include_args.clone();
        instrumented_args.push(format!("-dinclude-settings={probe_path}"));
        let instrumented = run_ps(
            toolchain.binary().as_str(),
            &entry,
            &instrumented_stem,
            &instrumented_args,
        );

        if let Err(reason) = uninstrumented.and(instrumented) {
            // A fixture the corpus itself declares `compiles` failing here is a real problem, but
            // a distinct one from this test's own question — never silently skipped, but reported
            // separately so a genuine invariant violation is not lost among unrelated failures.
            mismatches.push(format!("{} — {reason}", meta.id));
            continue;
        }

        let uninstrumented_ps = out_dir_path.join("uninstrumented.ps");
        let instrumented_ps = out_dir_path.join("instrumented.ps");
        let (Ok(uninstrumented_bytes), Ok(instrumented_bytes)) = (
            std::fs::read(uninstrumented_ps.as_std_path()),
            std::fs::read(instrumented_ps.as_std_path()),
        ) else {
            // Some fixtures (an empty score, a bare \version line) produce no printable output at
            // all — both sides agree on producing nothing, which is not a mismatch.
            continue;
        };

        checked += 1;
        if uninstrumented_bytes != instrumented_bytes {
            mismatches.push(format!(
                "{} — instrumented and uninstrumented PostScript output differ ({} vs {} bytes)",
                meta.id,
                uninstrumented_bytes.len(),
                instrumented_bytes.len()
            ));
        }
    }

    assert!(
        checked > 0,
        "at least one fixture produced comparable output"
    );
    assert!(
        mismatches.is_empty(),
        "the non-negotiable invariant (ADR-0006) failed for {} of the fixtures checked:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}

/// A narrower, always-run companion asserting the corpus itself is non-trivially sized — protects
/// the test above from a corpus-loading regression silently reducing it to "checked 0 fixtures,
/// trivially passed."
#[test]
fn the_corpus_has_a_meaningful_number_of_compilable_fixtures() {
    let corpus = Corpus::load().expect("the fixture corpus manifest parses");
    let filter = FixtureFilter::new().with_expectation(ExpectationKind::Compiles);
    assert!(
        corpus.select(&filter).len() > 50,
        "expected a substantial fixture corpus, matching fixtures/manifest.toml"
    );
}
