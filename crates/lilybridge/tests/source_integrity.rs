// SPDX-License-Identifier: MIT OR Apache-2.0

//! Regression coverage for source preservation across bridge file operations.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use lilybridge::{
    bus::EventBus,
    dispatch::Dispatcher,
    envelope::Request,
    handlers::{register_shell_handlers, ShellDirs, ShellState},
};
use lilycore::vfs::VfsPath;
use serde_json::{json, Value};
use std::sync::Arc;

async fn setup() -> (tempfile::TempDir, Dispatcher) {
    let dir = tempfile::tempdir().unwrap();
    let root = VfsPath::new(dir.path().to_str().unwrap()).unwrap();
    std::fs::create_dir(dir.path().join("project")).unwrap();
    std::fs::write(dir.path().join("project/score.ly"), "c4 d4\n").unwrap();
    let dirs = ShellDirs {
        config_dir: root.join("config").unwrap(),
        data_dir: root.join("data").unwrap(),
        cache_dir: root.join("cache").unwrap(),
    };
    let mut dispatcher = Dispatcher::new();
    register_shell_handlers(
        &mut dispatcher,
        &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
    );
    dispatcher
        .dispatch(Request::new(
            "project/open",
            json!({"path": dir.path().join("project")}),
        ))
        .await
        .outcome
        .into_std()
        .unwrap();
    (dir, dispatcher)
}
fn edit(path: &std::path::Path, start: u32, end: u32, replacement: &str) -> Value {
    json!({"base-revision": lilyparse::transform::revision(std::fs::read_to_string(path).unwrap().trim_start_matches('\u{feff}')), "uri": VfsPath::new(path.to_str().unwrap()).unwrap().to_uri(), "edits": [{"range": {"start": {"line": 0, "character": start}, "end": {"line": 0, "character": end}}, "new-text": replacement}]})
}
#[tokio::test]
async fn undo_must_not_overwrite_a_newer_saved_edit() {
    let (dir, dispatcher) = setup().await;
    let file = dir.path().join("project/score.ly");
    dispatcher
        .dispatch(Request::new(
            "project/replace-in-files",
            json!({"edits": [edit(&file, 0, 2, "e4")]}),
        ))
        .await
        .outcome
        .into_std()
        .unwrap();
    dispatcher
        .dispatch(Request::new(
            "project/save-file",
            json!({"path":"score.ly", "content":"e4 f4\n", "line-ending":"lf"}),
        ))
        .await
        .outcome
        .into_std()
        .unwrap();
    let result = dispatcher
        .dispatch(Request::new("project/undo-replace", Value::Null))
        .await
        .outcome
        .into_std();
    assert!(
        result.is_err() || std::fs::read_to_string(&file).unwrap().contains("f4"),
        "undo erased the newer saved f4: {:?}",
        std::fs::read_to_string(&file)
    );
}
#[cfg(unix)]
#[tokio::test]
async fn replace_must_roll_back_earlier_files_on_write_failure() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, dispatcher) = setup().await;
    let first = dir.path().join("project/score.ly");
    let locked = dir.path().join("project/locked");
    std::fs::create_dir(&locked).unwrap();
    let second = locked.join("second.ly");
    std::fs::write(&second, "c4 d4\n").unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
    let result = dispatcher
        .dispatch(Request::new(
            "project/replace-in-files",
            json!({"edits": [edit(&first, 0, 2, "e4"), edit(&second, 0, 2, "e4")]}),
        ))
        .await
        .outcome
        .into_std();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(result.is_err(), "fault injection did not fail");
    assert_eq!(
        std::fs::read_to_string(&first).unwrap(),
        "c4 d4\n",
        "failed replace partially changed source"
    );
}
#[tokio::test]
async fn failed_undo_must_remain_retryable() {
    let (dir, dispatcher) = setup().await;
    let file = dir.path().join("project/score.ly");
    dispatcher
        .dispatch(Request::new(
            "project/replace-in-files",
            json!({"edits": [edit(&file, 0, 2, "e4")]}),
        ))
        .await
        .outcome
        .into_std()
        .unwrap();
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    assert!(dispatcher
        .dispatch(Request::new("project/undo-replace", Value::Null))
        .await
        .outcome
        .into_std()
        .is_err());
    std::fs::remove_dir(&file).unwrap();
    std::fs::write(&file, "e4 d4\n").unwrap();
    dispatcher
        .dispatch(Request::new("project/undo-replace", Value::Null))
        .await
        .outcome
        .into_std()
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "c4 d4\n",
        "the failed undo discarded its backup"
    );
}
#[tokio::test]
async fn ordinary_save_must_preserve_existing_bom() {
    let (dir, dispatcher) = setup().await;
    let file = dir.path().join("project/score.ly");
    std::fs::write(&file, "\u{feff}c4 d4\n").unwrap();
    dispatcher
        .dispatch(Request::new(
            "project/save-file",
            json!({"path":"score.ly", "content":"e4 d4\n", "line-ending":"lf"}),
        ))
        .await
        .outcome
        .into_std()
        .unwrap();
    assert!(
        std::fs::read(&file)
            .unwrap()
            .starts_with(&[0xef, 0xbb, 0xbf]),
        "save removed the existing UTF-8 BOM"
    );
}

#[tokio::test]
async fn explicit_bom_preference_and_line_endings_survive_save() {
    let (dir, dispatcher) = setup().await;
    let file = dir.path().join("project/score.ly");
    for (has_bom, expected) in [(true, "\u{feff}c4\r\nd4\r\n"), (false, "c4\r\nd4\r\n")] {
        dispatcher.dispatch(Request::new("project/save-file", json!({
            "path": "score.ly", "content": "c4\nd4\n", "line-ending": "cr-lf", "has-bom": has_bom
        }))).await.outcome.into_std().unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), expected);
    }
}

#[tokio::test]
async fn save_refuses_a_different_project_identity() {
    let (dir, dispatcher) = setup().await;
    let result = dispatcher.dispatch(Request::new("project/save-file", json!({
        "path": "score.ly", "content": "lost", "line-ending": "lf", "project-root": "/previous-project"
    }))).await.outcome.into_std();
    assert!(result.is_err());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("project/score.ly")).unwrap(),
        "c4 d4\n"
    );
}

#[tokio::test]
async fn stale_one_of_two_targets_refuses_the_entire_undo() {
    let (dir, dispatcher) = setup().await;
    let first = dir.path().join("project/score.ly");
    let second = dir.path().join("project/second.ly");
    std::fs::write(&second, "c4 d4\n").unwrap();
    dispatcher
        .dispatch(Request::new(
            "project/replace-in-files",
            json!({"edits": [edit(&first, 0, 2, "e4"), edit(&second, 0, 2, "e4")]}),
        ))
        .await
        .outcome
        .into_std()
        .unwrap();
    std::fs::write(&second, "newer content\n").unwrap();
    assert!(dispatcher
        .dispatch(Request::new("project/undo-replace", Value::Null))
        .await
        .outcome
        .into_std()
        .is_err());
    assert_eq!(std::fs::read_to_string(&first).unwrap(), "e4 d4\n");
    assert_eq!(std::fs::read_to_string(&second).unwrap(), "newer content\n");
}

#[tokio::test]
async fn overlapping_and_duplicate_file_edits_are_refused_without_writes() {
    let (dir, dispatcher) = setup().await;
    let file = dir.path().join("project/score.ly");
    let change = edit(&file, 0, 2, "e4");
    let mut overlapping = change.clone();
    overlapping["edits"]
        .as_array_mut()
        .unwrap()
        .push(change["edits"][0].clone());
    for edits in [json!([overlapping]), json!([change.clone(), change])] {
        assert!(dispatcher
            .dispatch(Request::new(
                "project/replace-in-files",
                json!({"edits": edits})
            ))
            .await
            .outcome
            .into_std()
            .is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "c4 d4\n");
    }
}
