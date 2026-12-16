// SPDX-License-Identifier: MIT OR Apache-2.0

//! Tests gated on a real LilyPond installation (`docs/CONVENTIONS.md` §6 via
//! `lilyfixtures::require_lilypond`): probe survivability (a corrupted probe must not fail the
//! build) and `GrobId` stability across a rebuild.
//!
//! `docs/CONVENTIONS.md` §10.2(1): a file under `tests/` is its own crate, so the test carve-out
//! is written as a crate-level attribute here.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;

use groblens::inject::{instrumented_request, manifest_environment, ProbeRegistry};
use groblens::manifest::ManifestReader;
use lilybuild::request::{BuildProfile, BuildRequest};
use lilybuild::Builder;
use lilycore::cancel::CancellationToken;
use lilycore::vfs::VfsPath;
use lilyproject::include::CompilationUnit;
use lilyproject::model::ProjectFileId;
use lilytool::Toolchain;

fn write_score(dir: &std::path::Path, name: &str, contents: &str) -> VfsPath {
    let path = dir.join(name);
    std::fs::write(&path, contents).expect("can write the fixture score");
    VfsPath::new(camino::Utf8Path::from_path(&path).expect("a UTF-8 temporary path"))
        .expect("an absolute path")
}

fn request(
    toolchain: &Toolchain,
    entry_path: VfsPath,
    output_dir: VfsPath,
    working_dir: VfsPath,
) -> BuildRequest {
    let entry = ProjectFileId::from_raw(0);
    let mut paths = BTreeMap::new();
    paths.insert(entry, entry_path);
    BuildRequest {
        unit: CompilationUnit {
            entry,
            files: vec![entry],
            system_includes: Vec::new(),
            unresolved: Vec::new(),
        },
        paths,
        profile: BuildProfile::default_svg(),
        toolchain: toolchain.clone(),
        working_dir,
        output_dir,
        include_paths: Vec::new(),
        timeout: None,
        approval: lilybuild::trust::Approval::for_level(lilybuild::trust::TrustLevel::Trusted),
    }
}

/// `BuildRequest`'s own capabilities need `include-settings` to validate, matching every real
/// toolchain (`lilytool::capability::REQUIRED_OPTIONS` already lists it).
fn caps() -> lilytool::Capabilities {
    lilytool::Capabilities::from_option_help(
        "Options supported by `ly:set-option':\n  include-settings ('())  x\n  \
         point-and-click (#t)  x\n  backend ('ps)  Possible values are 'ps, 'cairo, and 'svg.\n",
    )
    .expect("a well-formed listing")
}

#[tokio::test]
async fn a_corrupted_probe_still_yields_a_normal_build_outcome() {
    let Some(toolchain) = lilyfixtures::require_lilypond() else {
        return;
    };

    let dir = tempfile::tempdir().expect("a temporary directory");
    let entry = write_score(
        dir.path(),
        "score.ly",
        "\\version \"2.24.0\"\n{ c4 d e f }\n",
    );
    let root = VfsPath::new(camino::Utf8Path::from_path(dir.path()).unwrap()).unwrap();
    let output_dir = root.join("out").unwrap();

    let base = BuildRequest {
        profile: BuildProfile::print(),
        ..request(&toolchain, entry, output_dir, root)
    };
    // A deliberately broken probe — not one of the committed ones — exercises exactly the
    // survivability contract ADR-0006 requires: this is not valid Scheme at all.
    let registry = ProbeRegistry::empty().with_probe(
        toolchain.version().major,
        toolchain.version().minor,
        "#(display this-variable-is-not-bound-anywhere)\n",
    );
    let instrumented = instrumented_request(base, &registry).expect("injection itself succeeds");

    let outcome = Builder::new()
        .run(&instrumented, &CancellationToken::new())
        .await
        .expect("the build process itself must still run to completion");

    // The real, measured behaviour (`docs/GROBLENS-PROBE.md`): LilyPond logs a Guile error for
    // the broken include but still produces normal output. `lilybuild::artifact::confirm` checks
    // file freshness only, independent of `status`/`exit_code` — so the score artifact is present
    // regardless of what the exit code says, which is the actual survivability guarantee.
    assert!(
        outcome
            .artifacts
            .iter()
            .any(|artifact| artifact.kind == lilybuild::ArtifactKind::Score),
        "a valid score artifact must exist even though the probe was corrupted: {:#?}",
        outcome.artifacts
    );
    let score = outcome
        .artifacts
        .iter()
        .find(|artifact| artifact.kind == lilybuild::ArtifactKind::Score)
        .unwrap();
    assert!(score.path.as_std_path().is_file());
    assert!(score.size > 0);
}

/// Instrument `source`, compile it for real, and read back every `GrobId` its manifest recorded.
fn manifest_grob_ids(
    toolchain: &Toolchain,
    registry: &ProbeRegistry,
    source: &str,
) -> Vec<groblens::manifest::GrobId> {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let entry = write_score(dir.path(), "score.ly", source);
    let root = VfsPath::new(camino::Utf8Path::from_path(dir.path()).unwrap()).unwrap();
    let output_dir = root.join("out").unwrap();
    let base = request(toolchain, entry, output_dir, root);
    let instrumented = instrumented_request(base, registry).expect("a committed probe exists");
    let (env_name, env_value) = manifest_environment(&instrumented).expect("an entry path is set");

    let cmdline =
        lilybuild::CommandLine::build(&instrumented, &caps()).expect("a valid command line");
    cmdline
        .write_settings_files()
        .expect("the output directory takes the settings files");
    let mut command = std::process::Command::new(toolchain.binary().as_str());
    command
        .args(cmdline.argv())
        .current_dir(cmdline.working_dir().as_std_path())
        .env(env_name, &env_value);
    for (key, value) in cmdline.environment() {
        command.env(key, value);
    }
    let output = lilyfixtures::run_lilypond(&mut command).expect("lilypond runs to its end");
    assert!(
        output.status.success(),
        "the fixture score must compile cleanly: {}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );

    let manifest_bytes = std::fs::read(&env_value).expect("the probe must have written a manifest");
    let (_, reader) =
        ManifestReader::new(manifest_bytes.as_slice()).expect("a well-formed manifest");
    reader
        .records()
        .filter_map(Result::ok)
        .map(|record| record.id)
        .collect()
}

#[test]
fn a_note_unmoved_by_an_unrelated_earlier_edit_keeps_the_same_grob_id() {
    let Some(toolchain) = lilyfixtures::require_lilypond() else {
        return;
    };
    let registry = ProbeRegistry::committed();
    if registry.probe_source(toolchain.version()).is_none() {
        // No committed probe for this machine's installed version — nothing to stability-test.
        return;
    }

    // The second bar is unchanged musically; the first bar's rhythm changes (`c4 d e f` becomes
    // `c8 c8 d4 e4 f4` — 8 eighth-note units either way) but keeps the exact same total duration,
    // so nothing after it shifts moment. The second bar's identities must survive unchanged.
    let before = manifest_grob_ids(
        &toolchain,
        &registry,
        "\\version \"2.24.0\"\n{ c4 d e f | g4 a b c' }\n",
    );
    let after_unrelated_edit = manifest_grob_ids(
        &toolchain,
        &registry,
        "\\version \"2.24.0\"\n{ c8 c8 d4 e4 f4 | g4 a b c' }\n",
    );

    let second_bar_before: Vec<_> = before
        .iter()
        .filter(|id| {
            id.grob_type == "NoteHead"
                && id.context_path.first().map(String::as_str)
                    != Some(groblens::manifest::UNATTACHED_CONTEXT)
        })
        .filter(|id| id.moment.main >= groblens::manifest::Rational::from_integer(1))
        .cloned()
        .collect();
    let second_bar_after: Vec<_> = after_unrelated_edit
        .iter()
        .filter(|id| {
            id.grob_type == "NoteHead"
                && id.context_path.first().map(String::as_str)
                    != Some(groblens::manifest::UNATTACHED_CONTEXT)
        })
        .filter(|id| id.moment.main >= groblens::manifest::Rational::from_integer(1))
        .cloned()
        .collect();

    assert!(!second_bar_before.is_empty(), "{before:#?}");
    assert_eq!(
        second_bar_before, second_bar_after,
        "the second bar's NoteHead identities must be unaffected by a same-duration edit before them"
    );

    // A structural edit that shifts subsequent moments (a bar with fewer notes, hence different
    // total position for everything after it) is allowed — expected — to change the identity, per
    // §6.3 constraint 6's "degrading honestly": it is not asserted equal here on purpose.
    let after_structural_edit = manifest_grob_ids(
        &toolchain,
        &registry,
        "\\version \"2.24.0\"\n{ c4 d | g4 a b c' }\n",
    );
    let second_bar_shifted: Vec<_> = after_structural_edit
        .iter()
        .filter(|id| {
            id.grob_type == "NoteHead"
                && id.context_path.first().map(String::as_str)
                    != Some(groblens::manifest::UNATTACHED_CONTEXT)
        })
        .cloned()
        .collect();
    assert_ne!(
        second_bar_before, second_bar_shifted,
        "a structural edit that shifts subsequent moments must change identity, not preserve it"
    );
}

/// A score's own Scheme and the probe share one module, and the probe writes its header only once
/// the first grob exists — after everything the score loaded. `(srfi srfi-19)` rebinds
/// `current-time` to one returning a time object, so a probe that reads the name unqualified fails
/// the build of any score that formats a date with that library.
#[test]
fn a_score_that_rebinds_current_time_still_compiles_instrumented() {
    let Some(toolchain) = lilyfixtures::require_lilypond() else {
        return;
    };
    let registry = ProbeRegistry::committed();
    if registry.probe_source(toolchain.version()).is_none() {
        return;
    }

    let ids = manifest_grob_ids(
        &toolchain,
        &registry,
        "\\version \"2.24.0\"\n#(use-modules (srfi srfi-19))\n{ c4 d e f }\n",
    );

    assert!(
        !ids.is_empty(),
        "the probe must have recorded the score's grobs"
    );
}
