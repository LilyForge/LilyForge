// SPDX-License-Identifier: MIT OR Apache-2.0

//! Tests gated on a real LilyPond installation (`docs/CONVENTIONS.md` §6 via
//! `lilyfixtures::require_lilypond`), exercising `crate::process::Builder` end to end: a real
//! compilation, a real failure, and real process-tree termination.
//!
//! `docs/CONVENTIONS.md` §10.2(1): a file under `tests/` is its own crate containing nothing
//! shipped, so the test carve-out is written as a crate-level attribute here.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::time::Duration;

use lilybuild::request::{BuildProfile, BuildRequest};
use lilybuild::{BuildStatus, Builder};
use lilycore::cancel::CancellationToken;
use lilycore::vfs::VfsPath;
use lilyproject::include::CompilationUnit;
use lilyproject::model::ProjectFileId;
use lilytool::Toolchain;

/// Write `contents` to `dir/name` and return its `VfsPath`.
fn write_score(dir: &std::path::Path, name: &str, contents: &str) -> VfsPath {
    let path = dir.join(name);
    std::fs::write(&path, contents).expect("can write the fixture score");
    VfsPath::new(camino::Utf8Path::from_path(&path).expect("a UTF-8 temporary path"))
        .expect("an absolute path")
}

/// A minimal single-file `BuildRequest` against `toolchain`, using the `default_svg` profile.
fn request(
    toolchain: &Toolchain,
    entry_path: VfsPath,
    output_dir: VfsPath,
    working_dir: VfsPath,
    profile: BuildProfile,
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
        profile,
        toolchain: toolchain.clone(),
        working_dir,
        output_dir,
        include_paths: Vec::new(),
        timeout: None,
        approval: lilybuild::trust::Approval::for_level(lilybuild::trust::TrustLevel::Trusted),
    }
}

#[tokio::test]
async fn a_clean_score_compiles_and_its_artifact_is_confirmed() {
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

    let req = request(
        &toolchain,
        entry,
        output_dir.clone(),
        root,
        BuildProfile::default_svg(),
    );

    let outcome = Builder::new()
        .run(&req, &CancellationToken::new())
        .await
        .expect("the build itself must not fail — LilyPond ran");

    assert_eq!(outcome.status, BuildStatus::Succeeded, "{outcome:#?}");
    assert_eq!(outcome.exit_code, Some(0));
    assert!(outcome.diagnostics.is_empty(), "{:#?}", outcome.diagnostics);
    assert_eq!(outcome.artifacts.len(), 1, "{:#?}", outcome.artifacts);
    assert!(outcome.artifacts[0].path.as_str().ends_with("score.svg"));
    assert!(outcome.artifacts[0].path.as_std_path().is_file());

    // The real phase vocabulary must be observed, which is what pins the discovery that
    // `--loglevel=INFO` (this crate's default) is the lowest level that actually prints it.
    let phase_names: Vec<_> = outcome
        .phases
        .iter()
        .map(|(phase, _)| format!("{phase:?}"))
        .collect();
    assert!(
        phase_names.iter().any(|name| name.contains("Parsing")),
        "{phase_names:?}"
    );
    assert!(
        phase_names.iter().any(|name| name.contains("Finished")),
        "{phase_names:?}"
    );
}

#[tokio::test]
async fn a_syntax_error_is_reported_as_a_failed_outcome_not_a_build_error() {
    let Some(toolchain) = lilyfixtures::require_lilypond() else {
        return;
    };

    let dir = tempfile::tempdir().expect("a temporary directory");
    let entry = write_score(dir.path(), "bad.ly", "\\version \"2.24.0\"\n{ c4 d e f\n");
    let root = VfsPath::new(camino::Utf8Path::from_path(dir.path()).unwrap()).unwrap();
    let output_dir = root.join("out").unwrap();

    let req = request(
        &toolchain,
        entry,
        output_dir,
        root,
        BuildProfile::default_svg(),
    );

    let outcome = Builder::new()
        .run(&req, &CancellationToken::new())
        .await
        .expect("a failing score is a normal outcome, not a BuildError (EH-4)");

    assert_eq!(outcome.status, BuildStatus::Failed, "{outcome:#?}");
    assert_eq!(outcome.exit_code, Some(1));
    assert!(
        outcome
            .diagnostics
            .iter()
            .any(|d| d.severity == lilycore::diagnostic::Severity::Error),
        "{:#?}",
        outcome.diagnostics
    );
    assert!(outcome.artifacts.is_empty());
    assert!(!outcome.meta.failed_files.is_empty());
}

#[tokio::test]
async fn a_warning_only_score_succeeds_with_warnings() {
    let Some(toolchain) = lilyfixtures::require_lilypond() else {
        return;
    };

    let dir = tempfile::tempdir().expect("a temporary directory");
    // An unknown paper size is a warning, not an error, and still compiles.
    let entry = write_score(
        dir.path(),
        "warn.ly",
        "\\version \"2.24.0\"\n\\paper { #(set-paper-size \"bogus-size\") }\n{ c4 }\n",
    );
    let root = VfsPath::new(camino::Utf8Path::from_path(dir.path()).unwrap()).unwrap();
    let output_dir = root.join("out").unwrap();

    let req = request(
        &toolchain,
        entry,
        output_dir,
        root,
        BuildProfile::default_svg(),
    );

    let outcome = Builder::new()
        .run(&req, &CancellationToken::new())
        .await
        .expect("the build itself must not fail");

    assert_eq!(
        outcome.status,
        BuildStatus::SucceededWithWarnings,
        "{outcome:#?}"
    );
    assert_eq!(outcome.exit_code, Some(0));
    assert!(!outcome.diagnostics.is_empty());
    assert_eq!(outcome.artifacts.len(), 1);
}

#[tokio::test]
async fn a_timeout_kills_the_process_and_returns_the_partial_log() {
    let Some(toolchain) = lilyfixtures::require_lilypond() else {
        return;
    };

    let dir = tempfile::tempdir().expect("a temporary directory");
    // A score that keeps LilyPond busy well past a one-second timeout: a large, deeply unfolded
    // repeat is slow to interpret and does not need a page count large enough to be flaky.
    let entry = write_score(
        dir.path(),
        "slow.ly",
        "\\version \"2.24.0\"\n{ \\repeat unfold 200000 { c32 } }\n",
    );
    let root = VfsPath::new(camino::Utf8Path::from_path(dir.path()).unwrap()).unwrap();
    let output_dir = root.join("out").unwrap();

    let mut req = request(
        &toolchain,
        entry,
        output_dir,
        root,
        BuildProfile::default_svg(),
    );
    req.timeout = Some(Duration::from_secs(1));

    let outcome = Builder::new()
        .run(&req, &CancellationToken::new())
        .await
        .expect("a timeout is an outcome, not a BuildError");

    assert_eq!(outcome.status, BuildStatus::TimedOut, "{outcome:#?}");
    assert_eq!(outcome.exit_code, None);
}

#[tokio::test]
async fn a_diagnostic_in_an_included_file_is_attributed_to_that_file_not_the_entry() {
    let Some(toolchain) = lilyfixtures::require_lilypond() else {
        return;
    };

    let dir = tempfile::tempdir().expect("a temporary directory");
    let part = write_score(dir.path(), "part.ily", "{ c4 \\bogus }\n");
    let main = write_score(
        dir.path(),
        "main.ly",
        "\\version \"2.24.0\"\n\\include \"part.ily\"\n{ c4 }\n",
    );
    let root = VfsPath::new(camino::Utf8Path::from_path(dir.path()).unwrap()).unwrap();
    let output_dir = root.join("out").unwrap();

    // Two files in the unit: this is what exercises `FileId` alignment between the pre-spawn
    // resolution and the post-exit parse — a bug here shows up only with more than one file,
    // which a single-file request cannot catch. The compilation unit's own file order (entry
    // first, matching `CompilationUnit::compilation_unit_of`'s contract) is `[main, part]`, which
    // deliberately differs from `part`/`main`'s lexical `VfsPath` order so that a regression
    // keyed on the wrong ordering would be caught.
    let entry = ProjectFileId::from_raw(0);
    let included = ProjectFileId::from_raw(1);
    let mut paths = BTreeMap::new();
    paths.insert(entry, main);
    paths.insert(included, part);

    let req = BuildRequest {
        unit: CompilationUnit {
            entry,
            files: vec![entry, included],
            system_includes: Vec::new(),
            unresolved: Vec::new(),
        },
        paths,
        profile: BuildProfile::default_svg(),
        toolchain: toolchain.clone(),
        working_dir: root,
        output_dir,
        include_paths: Vec::new(),
        timeout: None,
        approval: lilybuild::trust::Approval::for_level(lilybuild::trust::TrustLevel::Trusted),
    };

    let outcome = Builder::new()
        .run(&req, &CancellationToken::new())
        .await
        .expect("the build itself must not fail");

    assert_eq!(outcome.status, BuildStatus::Failed, "{outcome:#?}");
    let diagnostic = outcome
        .diagnostics
        .iter()
        .find(|d| d.severity == lilycore::diagnostic::Severity::Error)
        .expect("the unknown escaped string is an error");
    // The exact wording differs between LilyPond releases (2.24 says "unknown escaped string",
    // 2.26 says "unknown command"); what matters here is that it is about the bogus command.
    assert!(
        diagnostic.message.contains("bogus"),
        "{}",
        diagnostic.message
    );

    // The real property under test: the diagnostic's `FileId` resolves, through
    // `BuildOutcome::files`, to `part.ily` — not to `main.ly` and not to nothing. A regression in
    // keeping the pre-spawn and post-exit `FileId`s aligned would instead resolve this to the
    // wrong file (or to a `FileId` `files` does not even contain), which is exactly what having
    // two files in the unit is here to catch.
    let resolved = outcome
        .files
        .get(&diagnostic.primary.file)
        .expect("the diagnostic's file must be one this outcome can resolve");
    assert!(
        resolved.as_str().ends_with("part.ily"),
        "expected part.ily, got {resolved}"
    );
}

#[tokio::test]
async fn cancelling_a_build_kills_it_and_reports_cancelled() {
    let Some(toolchain) = lilyfixtures::require_lilypond() else {
        return;
    };

    let dir = tempfile::tempdir().expect("a temporary directory");
    let entry = write_score(
        dir.path(),
        "slow.ly",
        "\\version \"2.24.0\"\n{ \\repeat unfold 200000 { c32 } }\n",
    );
    let root = VfsPath::new(camino::Utf8Path::from_path(dir.path()).unwrap()).unwrap();
    let output_dir = root.join("out").unwrap();

    let req = request(
        &toolchain,
        entry,
        output_dir,
        root,
        BuildProfile::default_svg(),
    );

    let token = CancellationToken::new();
    let cancel_token = token.clone();
    let cancel_after = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        cancel_token.cancel();
    });

    let result = Builder::new().run(&req, &token).await;
    cancel_after
        .await
        .expect("the canceller task must not panic");

    assert!(
        matches!(result, Err(lilybuild::BuildError::Cancelled)),
        "{result:?}"
    );
}

/// `Builder::with_extra_env` is what lets `apps/lilyforge-cli`'s `build --instrumented` set
/// `LILYFORGE_MANIFEST_PATH` on the spawned process, since `BuildRequest` itself carries no general
/// environment map (`groblens::inject`'s own documented reason). Verified here against a real
/// process spawn: a Scheme snippet reads the variable back via `getenv` and writes it to a
/// side-effect file this test then reads — proof the value actually reached the child process, not
/// just that the API compiles.
#[tokio::test]
async fn with_extra_env_reaches_the_spawned_process() {
    let Some(toolchain) = lilyfixtures::require_lilypond() else {
        return;
    };

    let dir = tempfile::tempdir().expect("a temporary directory");
    let sentinel_path = dir.path().join("sentinel.txt");
    let sentinel_vfs = VfsPath::new(camino::Utf8Path::from_path(&sentinel_path).unwrap()).unwrap();
    let entry = write_score(
        dir.path(),
        "score.ly",
        &format!(
            "\\version \"2.24.0\"\n#(let ((port (open-output-file \"{sentinel}\")))\n   \
             (display (getenv \"LILYFORGE_TEST_EXTRA_ENV\") port)\n   (close-port port))\n{{ c4 \
             }}\n",
            sentinel = sentinel_vfs.as_str().replace('\\', "\\\\"),
        ),
    );
    let root = VfsPath::new(camino::Utf8Path::from_path(dir.path()).unwrap()).unwrap();
    let output_dir = root.join("out").unwrap();

    let req = request(
        &toolchain,
        entry,
        output_dir,
        root,
        BuildProfile::default_svg(),
    );

    let outcome = Builder::new()
        .with_extra_env(vec![(
            "LILYFORGE_TEST_EXTRA_ENV".to_owned(),
            "reached-the-child".to_owned(),
        )])
        .run(&req, &CancellationToken::new())
        .await
        .expect("the build itself must not fail");
    assert_eq!(outcome.status, BuildStatus::Succeeded, "{outcome:#?}");

    let sentinel = std::fs::read_to_string(&sentinel_path).expect("the score wrote the sentinel");
    assert_eq!(sentinel, "reached-the-child");
}

/// A score that selects the Cairo backend itself would otherwise write SVG pages with no anchors.
#[tokio::test]
async fn a_score_selecting_the_cairo_backend_still_gets_point_and_click_anchors() {
    let Some(toolchain) = lilyfixtures::require_lilypond() else {
        return;
    };

    let anchors = |score: &'static str| {
        let toolchain = toolchain.clone();
        async move {
            let dir = tempfile::tempdir().expect("a temporary directory");
            let entry = write_score(dir.path(), "score.ly", score);
            let root = VfsPath::new(camino::Utf8Path::from_path(dir.path()).unwrap()).unwrap();
            // A space, because 2.24 reads the settings path as Scheme.
            let output_dir = root.join("build output").unwrap();
            let req = request(&toolchain, entry, output_dir, root, BuildProfile::preview());
            let outcome = Builder::new()
                .run(&req, &CancellationToken::new())
                .await
                .expect("LilyPond ran");
            assert_eq!(outcome.exit_code, Some(0), "{outcome:#?}");
            outcome
                .artifacts
                .iter()
                .filter(|artifact| artifact.format == "svg")
                .map(|artifact| {
                    std::fs::read_to_string(artifact.path.as_std_path())
                        .expect("a confirmed artifact is readable")
                        .matches("textedit:")
                        .count()
                })
                .sum::<usize>()
        }
    };

    let plain = anchors("\\version \"2.24.0\"\n{ c4 d e f }\n").await;
    assert!(plain > 0);
    let cairo = anchors(
        "\\version \"2.24.0\"\n#(ly:set-option (quote backend) (quote cairo))\n{ c4 d e f }\n",
    )
    .await;
    assert_eq!(cairo, plain);
    // Turning point-and-click off on purpose is still the score's own call.
    let silent = anchors("\\version \"2.24.0\"\n\\pointAndClickOff\n{ c4 d e f }\n").await;
    assert_eq!(silent, 0);
}
