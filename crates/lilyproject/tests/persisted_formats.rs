// SPDX-License-Identifier: MIT OR Apache-2.0

//! The files LilyForge keeps for its user, as already written by a release.
//!
//! `formats/` holds one sample of each, naming every field. They stand for what is on somebody's
//! disk, so a sample is never edited to suit a change in the code: a format that changes gets a new
//! version and a second sample, and the first one still has to load. See `docs/COMPATIBILITY.md`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lilycore::id::FileId;
use lilycore::text::Text;
use lilycore::vfs::{resolve_symlinks, VfsPath};
use lilyproject::manifest::{Manifest, ManifestValue, TargetRole};
use lilyproject::recovery::{BaseDiskState, SessionExitState};
use lilyproject::recovery::{RecoveryDisposition, RecoveryEntryId, RecoveryService};
use lilyproject::session::{RecentProjects, SessionState};
use lilyproject::snippet::{load_scope_file, save_scope_file, SnippetFollowUp};
use lilyproject::trust::{TrustLevel, TrustStore};
use serde_json::Value;

/// A temporary directory, spelled as LilyForge spells it.
fn directory() -> (tempfile::TempDir, VfsPath) {
    let held = tempfile::tempdir().unwrap();
    let path = VfsPath::new(held.path().to_string_lossy().as_ref()).unwrap();
    let path = resolve_symlinks(&path).unwrap_or(path);
    (held, path)
}

/// Put a sample where LilyForge looks for it.
fn place(path: &VfsPath, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap().as_std_path()).unwrap();
    std::fs::write(path.as_std_path(), text).unwrap();
}

fn json(path: &VfsPath) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path.as_std_path()).unwrap()).unwrap()
}

fn parsed(sample: &str) -> Value {
    serde_json::from_str(sample).unwrap()
}

#[test]
fn a_session_loads_and_is_written_back_the_same() {
    let sample = include_str!("formats/session-1.json");
    let (_held, root) = directory();
    let path = root.join(".lilyforge/session.json").unwrap();
    place(&path, sample);

    let (session, problem) = SessionState::load(&root);
    assert!(problem.is_none());
    assert_eq!(session.open_files.len(), 2);
    assert_eq!(session.open_files[0].cursor.line, 12);
    assert_eq!(session.last_profile.as_deref(), Some("draft"));

    session.save(&root).unwrap();
    assert_eq!(json(&path), parsed(sample));
}

#[test]
fn the_recent_projects_load_and_are_written_back_the_same() {
    let (_held, root) = directory();
    let sample = include_str!("formats/recent-projects-1.json").replace("@ROOT@", root.as_str());
    let path = root.join("recent-projects.json").unwrap();
    place(&path, &sample);

    let recents = RecentProjects::load(&root);
    assert_eq!(recents.entries.len(), 1);
    recents.save(&root).unwrap();
    assert_eq!(json(&path), parsed(&sample));
}

#[test]
fn an_approved_project_stays_approved() {
    let (_held, root) = directory();
    let sample = include_str!("formats/trusted-projects-1.json").replace("@ROOT@", root.as_str());
    place(&root.join("trusted-projects.json").unwrap(), &sample);

    let store = TrustStore::under(&root);
    assert_eq!(store.level(&root), TrustLevel::Trusted);

    // Approving another project keeps the first approval.
    let other = root.join("other").unwrap();
    std::fs::create_dir(other.as_std_path()).unwrap();
    store.grant(&other).unwrap();
    assert_eq!(store.level(&root), TrustLevel::Trusted);
}

#[test]
fn unsaved_text_and_the_lifecycle_marker_survive() {
    let entry = include_str!("formats/recovery-entry-1.json");
    let (_held, data) = directory();
    let id = "0123456789abcdef0123456789abcdef";
    let path = data.join(format!("recovery/entries/{id}.json")).unwrap();
    place(&path, entry);
    place(
        &data.join("recovery/session.json").unwrap(),
        include_str!("formats/recovery-session-1.json"),
    );

    let service = RecoveryService::start(&data, "test", false).unwrap();
    assert_eq!(service.startup().previous_exit, SessionExitState::Unclean);
    assert_eq!(service.startup().consecutive_unclean_starts, 2);

    let listed = service.list().unwrap();
    assert_eq!(listed.len(), 1);
    let buffer = &listed[0].buffer;
    assert_eq!(buffer.text, "violin = \\relative { c'4 d e\u{301} }\n");
    assert_eq!(buffer.base_disk_state, BaseDiskState::Present);
    assert_eq!(buffer.generation, 42);

    let id = RecoveryEntryId::from_opaque(id).unwrap();
    service.defer(&id).unwrap();
    assert_eq!(
        service.read(&id).unwrap().disposition,
        RecoveryDisposition::Deferred
    );
    let mut expected = parsed(entry);
    expected["disposition"] = "deferred".into();
    assert_eq!(json(&path), expected);
}

#[test]
fn snippets_load_and_are_written_back_the_same() {
    let sample = include_str!("formats/snippets-1.json");
    let (_held, root) = directory();
    let path = root.join("snippets.json").unwrap();
    place(&path, sample);

    let loaded = load_scope_file(&path).unwrap();
    assert!(loaded.recovery_problem.is_none());
    assert_eq!(
        loaded.file.snippets[0].follow_up,
        Some(SnippetFollowUp::Catalog)
    );
    assert!(!loaded.file.snippets[0].enabled);

    save_scope_file(&path, &loaded.file).unwrap();
    assert_eq!(json(&path), parsed(sample));
}

#[test]
fn every_version_of_the_manifest_loads_and_is_written_back_the_same() {
    let samples = [
        (1, include_str!("formats/manifest-1.toml"), None),
        (
            2,
            include_str!("formats/manifest-2.toml"),
            Some(TargetRole::StudyScore),
        ),
    ];
    for (version, sample, role) in samples {
        let text = Text::from_str(sample).unwrap();
        let (manifest, problems) = Manifest::parse(&text, FileId::from_raw(0));
        assert!(problems.is_empty(), "version {version}: {problems:?}");
        assert!(!manifest.is_degraded());
        assert_eq!(manifest.manifest_version(), version);
        assert_eq!(manifest.name(), "quartet");
        assert_eq!(manifest.title(), Some("String Quartet"));
        assert_eq!(manifest.composer(), Some("A. Composer"));
        assert_eq!(manifest.description(), Some("Four movements"));
        assert_eq!(manifest.tags(), ["strings", "chamber"]);
        assert!(manifest.declared_lilypond_requirement().is_some());
        assert_eq!(manifest.entries()[0].path, "score.ly");
        assert_eq!(manifest.entries()[0].name.as_deref(), Some("Full score"));
        assert!(manifest.entries()[0].default);
        assert_eq!(manifest.entries()[0].role, role);
        assert_eq!(manifest.include_paths(), ["lib"]);
        assert_eq!(manifest.output_dir(), "engraved");
        assert_eq!(manifest.default_profile(), Some("draft"));
        let draft = &manifest.profiles()["draft"];
        assert_eq!(draft.formats, ["svg"]);
        assert_eq!(draft.backend.as_deref(), Some("svg"));
        assert_eq!(
            draft.options["point-and-click"],
            ManifestValue::Boolean(true)
        );
        assert_eq!(manifest.exclude_patterns(), ["sketches/**"]);
        assert!(manifest.include_hidden());

        assert_eq!(manifest.write(Some(&text)).unwrap(), sample);
    }
}
