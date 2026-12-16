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
    json!({"base-revision": lilyparse::transform::revision("g4 c4\n"), "uri": VfsPath::new(path.to_str().unwrap()).unwrap().to_uri(), "edits": [{"range": {"start": {"line": 0, "character": start}, "end": {"line": 0, "character": end}}, "new-text": replacement}]})
}

#[tokio::test]
async fn rename_must_not_silently_overwrite_an_existing_score() {
    let (dir, dispatcher) = setup().await;
    let target = dir.path().join("project/existing.ly");
    std::fs::write(&target, "precious existing score\n").unwrap();
    let result = dispatcher
        .dispatch(Request::new(
            "project/rename-file",
            json!({"from":"score.ly", "to":"existing.ly"}),
        ))
        .await
        .outcome
        .into_std();
    assert!(
        result.is_err(),
        "rename accepted and replaced existing.ly with {:?}",
        std::fs::read_to_string(&target)
    );
}
#[tokio::test]
async fn replacement_must_not_apply_unsaved_buffer_coordinates_to_disk() {
    let (dir, dispatcher) = setup().await;
    let file = dir.path().join("project/score.ly");
    // The on-disk source is c4 d4. The open buffer is g4 c4, so workspace-search's
    // live VFS overlay reports the c4 match at UTF-16 columns 3..5.
    let result = dispatcher
        .dispatch(Request::new(
            "project/replace-in-files",
            json!({"edits": [edit(&file, 3, 5, "e4")]}),
        ))
        .await
        .outcome
        .into_std();
    assert!(
        result.is_err() || std::fs::read_to_string(&file).unwrap() != "c4 e4\n",
        "replaced the disk's d4 although the search matched c4 in the unsaved buffer"
    );
}
