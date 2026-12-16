// SPDX-License-Identifier: MIT OR Apache-2.0

//! A request reaches the open project, the LilyPond sources it uses and what the user chose in a
//! native dialog. Nothing else on the disk can be read, written or deleted through the bridge.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use lilybridge::bus::EventBus;
use lilybridge::dispatch::Dispatcher;
use lilybridge::domain::platform::register_platform_handlers;
use lilybridge::envelope::{BridgeError, Request};
use lilybridge::handlers::{register_shell_handlers, ShellDirs, ShellState};
use lilycore::vfs::VfsPath;
use serde_json::{json, Value};

/// A project with a score, beside a directory that is not part of it.
struct Disk {
    directory: tempfile::TempDir,
    dispatcher: Dispatcher,
    state: Arc<ShellState>,
}

impl Disk {
    async fn new(score: &str, manifest: Option<&str>) -> Self {
        let directory = tempfile::tempdir().unwrap();
        for name in ["project", "outside", "shared"] {
            std::fs::create_dir(directory.path().join(name)).unwrap();
        }
        let write = |name: &str, text: &str| {
            std::fs::write(directory.path().join(name), text).unwrap();
        };
        write("project/score.ly", score);
        write("outside/secret.txt", "secret\n");
        write("outside/other.ly", "{ c4 }\n");
        write("shared/house.ily", "% house style\n");
        write("shared/spare.ily", "% spare\n");
        write("shared/notes.txt", "notes\n");
        if let Some(manifest) = manifest {
            write("project/lilyforge.toml", manifest);
        }
        let base = vfs(directory.path());
        let dirs = ShellDirs {
            config_dir: base.join("config").unwrap(),
            data_dir: base.join("data").unwrap(),
            cache_dir: base.join("cache").unwrap(),
        };
        let state = Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64))));
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(&mut dispatcher, &state);
        register_platform_handlers(&mut dispatcher, &state);
        let disk = Self {
            directory,
            dispatcher,
            state,
        };
        disk.ask("project/open", json!({"path": disk.path("project")}))
            .await
            .unwrap();
        disk
    }

    fn path(&self, name: &str) -> PathBuf {
        self.directory.path().join(name)
    }

    fn text(&self, name: &str) -> String {
        std::fs::read_to_string(self.path(name)).unwrap()
    }

    async fn ask(&self, method: &str, params: Value) -> Result<Value, BridgeError> {
        self.dispatcher
            .dispatch(Request::new(method, params))
            .await
            .outcome
            .into_std()
    }

    async fn read(&self, path: impl AsRef<Path>) -> Result<Value, BridgeError> {
        self.ask("project/read-file", json!({"path": path.as_ref()}))
            .await
    }

    async fn save(&self, path: impl AsRef<Path>) -> Result<Value, BridgeError> {
        let params = json!({"path": path.as_ref(), "content": "new\n", "line-ending": "lf"});
        self.ask("project/save-file", params).await
    }
}

fn vfs(path: &Path) -> VfsPath {
    VfsPath::new(path.to_str().unwrap()).unwrap()
}

#[track_caller]
fn assert_refused(result: Result<Value, BridgeError>) {
    let error = result.expect_err("a refusal");
    assert!(
        error.message.contains("outside this project"),
        "{}",
        error.message
    );
}

#[tokio::test]
async fn every_file_operation_refuses_a_path_outside_the_project() {
    let disk = Disk::new("{ c4 }\n", None).await;
    let absolute = disk.path("outside/secret.txt");
    for path in [absolute.as_path(), Path::new("../outside/secret.txt")] {
        assert_refused(disk.read(path).await);
        assert_refused(disk.save(path).await);
        assert_refused(
            disk.ask("project/delete-file", json!({ "path": path }))
                .await,
        );
        for method in ["project/rename-file", "project/move-file"] {
            assert_refused(
                disk.ask(method, json!({"from": path, "to": "taken.txt"}))
                    .await,
            );
        }
    }
    assert_refused(
        disk.ask(
            "project/move-file",
            json!({"from": "score.ly", "to": "../outside/score.ly"}),
        )
        .await,
    );
    assert_refused(
        disk.ask(
            "project/create-file",
            json!({"path": "../outside/new.ly", "directory": false}),
        )
        .await,
    );
    assert_eq!(disk.text("outside/secret.txt"), "secret\n");
    assert!(disk.path("project/score.ly").exists());
    assert!(!disk.path("outside/new.ly").exists());
}

#[tokio::test]
async fn the_project_itself_cannot_be_deleted_or_moved() {
    let disk = Disk::new("{ c4 }\n", None).await;
    for path in [PathBuf::from("."), disk.path("project")] {
        let deleted = disk.ask("project/delete-file", json!({ "path": path }));
        assert!(deleted.await.is_err());
    }
    assert!(disk.path("project/score.ly").exists());
}

#[tokio::test]
async fn files_in_the_project_stay_reachable_by_either_spelling() {
    let disk = Disk::new("{ c4 }\n", None).await;
    for path in [PathBuf::from("score.ly"), disk.path("project/score.ly")] {
        disk.read(&path).await.unwrap();
        disk.save(&path).await.unwrap();
    }
    assert_eq!(disk.text("project/score.ly"), "new\n");
    disk.ask(
        "project/create-file",
        json!({"path": "parts/new/flute.ly", "directory": false}),
    )
    .await
    .unwrap();
    disk.ask("project/delete-file", json!({"path": "parts"}))
        .await
        .unwrap();
    assert!(!disk.path("project/parts").exists());
}

#[tokio::test]
async fn an_included_library_opens_and_saves_and_its_neighbours_do_not() {
    let disk = Disk::new("\\include \"../shared/house.ily\"\n{ c4 }\n", None).await;
    let house = disk.path("shared/house.ily");
    disk.read(&house).await.unwrap();
    disk.save(&house).await.unwrap();
    assert_eq!(disk.text("shared/house.ily"), "new\n");
    assert_refused(disk.read(disk.path("shared/spare.ily")).await);
}

#[tokio::test]
async fn including_a_file_that_is_not_lilypond_input_does_not_open_it() {
    let disk = Disk::new("\\include \"../outside/secret.txt\"\n{ c4 }\n", None).await;
    assert_refused(disk.read(disk.path("outside/secret.txt")).await);
}

#[tokio::test]
async fn an_include_directory_can_be_read_but_not_written() {
    let manifest = "[include]\npaths = [\"../shared\"]\n";
    let disk = Disk::new("{ c4 }\n", Some(manifest)).await;
    let spare = disk.path("shared/spare.ily");
    disk.read(&spare).await.unwrap();
    assert_refused(disk.save(&spare).await);
    assert_refused(disk.read(disk.path("shared/notes.txt")).await);
}

#[tokio::test]
async fn a_destination_the_user_chose_can_be_written_and_read_back() {
    let disk = Disk::new("{ c4 }\n", None).await;
    let chosen = disk.path("outside/chosen.ly");
    assert_refused(disk.save(&chosen).await);
    disk.state.approve_destination(vfs(&chosen));
    disk.save(&chosen).await.unwrap();
    disk.read(&chosen).await.unwrap();
    assert_refused(disk.save(disk.path("outside/other.ly")).await);
}

#[tokio::test]
async fn an_export_goes_into_the_project_or_where_the_user_chose() {
    let disk = Disk::new("{ c4 }\n", None).await;
    let export = |destination: PathBuf| {
        let target = json!({"kind": "project-file", "path": "score.ly"});
        disk.ask(
            "platform/export",
            json!({"target": target, "destination": destination}),
        )
    };
    let chosen = disk.path("outside/copy.ly");
    assert_refused(export(chosen.clone()).await);
    assert!(!chosen.exists());
    export(disk.path("project/copies/copy.ly")).await.unwrap();
    disk.state.approve_destination(vfs(&chosen));
    export(chosen.clone()).await.unwrap();
    assert!(chosen.exists());
}

#[cfg(unix)]
#[tokio::test]
async fn a_link_does_not_lead_out_of_the_project() {
    use std::os::unix::fs::symlink;

    let disk = Disk::new("{ c4 }\n", None).await;
    symlink(disk.path("outside"), disk.path("project/door")).unwrap();
    symlink(
        disk.path("outside/secret.txt"),
        disk.path("project/score.txt"),
    )
    .unwrap();
    symlink(
        disk.path("outside/absent.txt"),
        disk.path("project/dangling"),
    )
    .unwrap();

    for path in ["door/secret.txt", "score.txt"] {
        assert_refused(disk.read(path).await);
    }
    for path in ["door/new.txt", "score.txt", "dangling"] {
        assert_refused(disk.save(path).await);
    }
    assert_refused(
        disk.ask("project/delete-file", json!({"path": "door/secret.txt"}))
            .await,
    );
    let target = json!({"kind": "project-file", "path": "score.txt"});
    let resolved = disk.ask("platform/resolve", json!({ "target": target }));
    assert_refused(resolved.await);

    let secret = disk.path("project/door/secret.txt");
    let start = json!({"line": 0, "character": 0});
    let edit = json!({
        "uri": format!("file://{}", secret.display()),
        "base-revision": lilyparse::transform::revision("secret\n"),
        "edits": [{"range": {"start": start, "end": start}, "new-text": "x"}],
    });
    let replaced = disk.ask("project/replace-in-files", json!({ "edits": [edit] }));
    assert_refused(replaced.await);

    // The link itself belongs to the project: deleting it leaves what it points at.
    disk.ask("project/delete-file", json!({"path": "door"}))
        .await
        .unwrap();
    assert!(!disk.path("project/door").exists());
    assert_eq!(disk.text("outside/secret.txt"), "secret\n");
    assert!(!disk.path("outside/absent.txt").exists());
}
