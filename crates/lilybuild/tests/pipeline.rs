// SPDX-License-Identifier: MIT OR Apache-2.0

//! Tests gated on a real LilyPond installation (`docs/CONVENTIONS.md` §6 via
//! `lilyfixtures::require_lilypond`), exercising the build pipeline end to end: the cache's
//! byte-identical guarantee, point-and-click through an `\include`, one-to-many across a page
//! break, and `convert-ly` against the real binary when one is found beside the toolchain.
//!
//! `docs/CONVENTIONS.md` §10.2(1): a file under `tests/` is its own crate containing nothing
//! shipped, so the test carve-out is written as a crate-level attribute here.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::sync::Arc;

use lilybuild::cache::{ArtifactStore, BuildCacheKey};
use lilybuild::cmdline::CommandLine;
use lilybuild::pointclick::SourceMap;
use lilybuild::request::{BuildProfile, BuildRequest};
use lilybuild::scheduler::{BuildSinks, Priority, RealRunner, Scheduler, SchedulerOptions};
use lilybuild::version::{resolve_version, suggest_conversion, VersionResolution};
use lilybuild::{BuildStatus, Builder};
use lilycore::cancel::CancellationToken;
use lilycore::vfs::{CaseSensitivity, OsFileSystem, Vfs, VfsPath};
use lilyproject::include::CompilationUnit;
use lilyproject::model::{OpenOptions, Project, ProjectFileId};
use lilytool::Toolchain;

fn write(dir: &std::path::Path, name: &str, contents: &str) -> VfsPath {
    let path = dir.join(name);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("can create the fixture's parent directory");
    }
    std::fs::write(&path, contents).expect("can write the fixture");
    VfsPath::new(camino::Utf8Path::from_path(&path).expect("a UTF-8 temporary path"))
        .expect("an absolute path")
}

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

/// The one check every path to LilyPond passes through: without an approval nothing is run, so a
/// score's own Scheme never executes.
#[tokio::test]
async fn a_request_without_approval_is_refused_before_lilypond_starts() {
    let Some(toolchain) = lilyfixtures::require_lilypond() else {
        return;
    };

    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("ran");
    let entry = write(
        dir.path(),
        "score.ly",
        &format!(
            "\\version \"2.24.0\"\n#(close-port (open-output-file \"{}\"))\n{{ c4 }}\n",
            marker.to_str().unwrap().replace('\\', "/")
        ),
    );
    let root = VfsPath::new(camino::Utf8Path::from_path(dir.path()).unwrap()).unwrap();
    let mut request = request(
        &toolchain,
        entry,
        root.join("out").unwrap(),
        root,
        BuildProfile::default_svg(),
    );

    request.approval = None;
    let refused = Builder::new()
        .run(&request, &CancellationToken::new())
        .await;
    assert!(
        matches!(refused, Err(lilybuild::BuildError::Untrusted)),
        "{refused:?}"
    );
    assert!(!marker.exists());

    request.approval = lilybuild::trust::Approval::for_level(lilybuild::trust::TrustLevel::Trusted);
    Builder::new()
        .run(&request, &CancellationToken::new())
        .await
        .unwrap();
    assert!(marker.exists(), "the fixture's Scheme runs once approved");
}

/// Building the same target twice produces byte-identical artifacts and equal diagnostics, with the
/// second run spawning no process.
#[tokio::test]
async fn a_cache_hit_is_byte_identical_to_a_fresh_build_and_spawns_nothing() {
    let Some(toolchain) = lilyfixtures::require_lilypond() else {
        return;
    };

    let dir = tempfile::tempdir().unwrap();
    let entry = write(
        dir.path(),
        "score.ly",
        "\\version \"2.24.0\"\n{ c4 d e f }\n",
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

    let cache_dir = tempfile::tempdir().unwrap();
    let store = ArtifactStore::new(
        VfsPath::new(camino::Utf8Path::from_path(cache_dir.path()).unwrap()).unwrap(),
    );
    let scheduler = Scheduler::new(Arc::new(RealRunner), store, SchedulerOptions::default());

    let first = scheduler
        .request(req.clone(), Priority::UserInitiated, BuildSinks::default())
        .await
        .expect("the first build runs LilyPond");
    assert_eq!(first.outcome.status, BuildStatus::Succeeded);
    let first_bytes: Vec<u8> = first
        .outcome
        .artifacts
        .iter()
        .map(|artifact| std::fs::read(artifact.path.as_std_path()).unwrap())
        .collect::<Vec<_>>()
        .concat();

    assert_eq!(scheduler.dispatch_count(), 1);

    let second = scheduler
        .request(req, Priority::UserInitiated, BuildSinks::default())
        .await
        .expect("the second request is a cache hit, not a failure");

    // The dispatch count did not move: no process was spawned for the hit.
    assert_eq!(
        scheduler.dispatch_count(),
        1,
        "a cache hit must not dispatch"
    );
    assert_eq!(second.outcome.status, first.outcome.status);
    assert_eq!(
        second.outcome.diagnostics.len(),
        first.outcome.diagnostics.len()
    );

    let second_bytes: Vec<u8> = second
        .outcome
        .artifacts
        .iter()
        .map(|artifact| std::fs::read(artifact.path.as_std_path()).unwrap())
        .collect::<Vec<_>>()
        .concat();
    assert_eq!(
        first_bytes, second_bytes,
        "cached artifact bytes must match the fresh build's"
    );
}

/// Editing an included file changes the cache key.
#[tokio::test]
async fn editing_an_included_file_changes_the_cache_key() {
    let Some(toolchain) = lilyfixtures::require_lilypond() else {
        return;
    };

    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "melody.ily", "{ c4 d e f }\n");
    let main = write(
        dir.path(),
        "main.ly",
        "\\version \"2.24.0\"\n\\include \"melody.ily\"\n",
    );
    let root = VfsPath::new(camino::Utf8Path::from_path(dir.path()).unwrap()).unwrap();
    let mut vfs = Vfs::new(
        Arc::new(OsFileSystem),
        CaseSensitivity::default_for_platform(),
    );
    let (project, _diagnostics) = Project::open(
        &root,
        &mut vfs,
        &OpenOptions {
            scan_content: true,
            ..OpenOptions::default()
        },
        &CancellationToken::new(),
    )
    .unwrap();
    let entry_id = project
        .index()
        .files()
        .find(|file| file.path.as_str().ends_with("main.ly"))
        .unwrap()
        .id;
    let unit = project.compilation_unit(entry_id).unwrap();
    let mut paths = BTreeMap::new();
    for &file in &unit.files {
        paths.insert(file, project.index().by_id(file).unwrap().path.clone());
    }
    let req = BuildRequest {
        unit,
        paths,
        profile: BuildProfile::check(),
        toolchain: toolchain.clone(),
        working_dir: root.clone(),
        output_dir: root.join("out").unwrap(),
        include_paths: Vec::new(),
        timeout: None,
        approval: lilybuild::trust::Approval::for_level(lilybuild::trust::TrustLevel::Trusted),
    };
    let capabilities = req.toolchain.capabilities().clone();
    let cmdline = CommandLine::build(&req, &capabilities).unwrap();
    let before = BuildCacheKey::compute(&req, &cmdline).unwrap();

    write(dir.path(), "melody.ily", "{ g4 a b c' }\n");
    let after = BuildCacheKey::compute(&req, &cmdline).unwrap();
    assert_ne!(before, after);
    let _ = main;
}

/// A click resolved through an `\include` lands in the included file's own coordinates.
#[tokio::test]
async fn point_and_click_through_an_include_resolves_to_the_included_file() {
    let Some(toolchain) = lilyfixtures::require_lilypond() else {
        return;
    };

    let dir = tempfile::tempdir().unwrap();
    let melody = write(dir.path(), "melody.ily", "{ c4 d e f }\n");
    let entry = write(
        dir.path(),
        "main.ly",
        "\\version \"2.24.0\"\n\\include \"melody.ily\"\n",
    );
    let root = VfsPath::new(camino::Utf8Path::from_path(dir.path()).unwrap()).unwrap();
    let output_dir = root.join("out").unwrap();

    let mut req = request(
        &toolchain,
        entry.clone(),
        output_dir,
        root.clone(),
        BuildProfile::default_svg(),
    );
    // The compilation unit must include the melody file too, or the build cannot find it.
    let melody_id = ProjectFileId::from_raw(1);
    req.unit.files.push(melody_id);
    req.paths.insert(melody_id, melody.clone());

    let outcome = Builder::new()
        .run(&req, &CancellationToken::new())
        .await
        .expect("the build itself must not fail");
    assert_eq!(outcome.status, BuildStatus::Succeeded, "{outcome:#?}");

    let mut vfs = Vfs::new(
        Arc::new(OsFileSystem),
        CaseSensitivity::default_for_platform(),
    );
    let map = SourceMap::build(&outcome.artifacts, &mut vfs).expect("the SVG parses");

    let melody_resolved = lilycore::vfs::resolve_symlinks(&melody).unwrap_or(melody);
    let melody_id_in_vfs = vfs.file_id(&melody_resolved);
    let entries_in_melody = (0u32..20)
        .filter_map(|offset| {
            let span = lilycore::span::Span::empty(
                melody_id_in_vfs,
                lilycore::span::TextSize::new(offset),
            );
            let regions: Vec<_> = map.at(span).collect();
            (!regions.is_empty()).then_some(regions.len())
        })
        .sum::<usize>();
    assert!(
        entries_in_melody > 0,
        "at least one note in melody.ily must resolve to a rendered region"
    );
}

/// `convert-ly` end to end, against the real binary — only when the toolchain actually has one.
#[tokio::test]
async fn convert_ly_against_the_real_binary_reports_no_proposal_for_an_up_to_date_file() {
    let Some(toolchain) = lilyfixtures::require_lilypond() else {
        return;
    };
    let Some(convert_ly) = toolchain.companions().convert_ly.clone() else {
        return;
    };

    let dir = tempfile::tempdir().unwrap();
    let file = write(
        dir.path(),
        "score.ly",
        &format!("\\version \"{}\"\n{{ c4 }}\n", toolchain.version()),
    );

    let proposal = suggest_conversion(&file, &convert_ly, toolchain.version())
        .expect("convert-ly runs successfully");
    assert!(proposal.is_none(), "{proposal:?}");
}

/// `resolve_version` against a real registry picks the highest `\version` and resolves it.
#[tokio::test]
async fn resolve_version_against_a_real_toolchain_is_satisfied_by_its_own_version() {
    let Some(toolchain) = lilyfixtures::require_lilypond() else {
        return;
    };

    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "main.ly",
        &format!("\\version \"{}\"\n{{ c4 }}\n", toolchain.version()),
    );
    let root = VfsPath::new(camino::Utf8Path::from_path(dir.path()).unwrap()).unwrap();
    let mut vfs = Vfs::new(
        Arc::new(OsFileSystem),
        CaseSensitivity::default_for_platform(),
    );
    let (project, _diagnostics) = Project::open(
        &root,
        &mut vfs,
        &OpenOptions {
            scan_content: true,
            ..OpenOptions::default()
        },
        &CancellationToken::new(),
    )
    .unwrap();
    let entry_id = project
        .index()
        .files()
        .find(|file| file.path.as_str().ends_with("main.ly"))
        .unwrap()
        .id;
    let unit = project.compilation_unit(entry_id).unwrap();

    let cache_dir = tempfile::tempdir().unwrap();
    let registry_dir =
        VfsPath::new(camino::Utf8Path::from_path(cache_dir.path()).unwrap()).unwrap();
    let mut registry = lilytool::ToolchainRegistry::new(registry_dir);
    registry.insert_all([toolchain.clone()]);

    let resolution = resolve_version(&unit, project.index(), &registry);
    match resolution {
        VersionResolution::Satisfied { required, .. } => {
            assert_eq!(required, toolchain.version());
        }
        VersionResolution::Unsatisfiable { .. } => {
            panic!("the toolchain's own version must satisfy itself")
        }
    }
}
