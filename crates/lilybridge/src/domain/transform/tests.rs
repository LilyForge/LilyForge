// SPDX-License-Identifier: MIT OR Apache-2.0

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;
use crate::bus::EventBus;
use crate::dto::transform::{TransformVerificationStateDto, TransformWriteResultDto};
use crate::envelope::Request;
use crate::handlers::{register_shell_handlers, ShellDirs};

async fn harness(files: &[(&str, &str)]) -> (tempfile::TempDir, Dispatcher) {
    let directory = tempfile::tempdir().unwrap();
    let root =
        VfsPath::new(camino::Utf8PathBuf::from_path_buf(directory.path().to_path_buf()).unwrap())
            .unwrap();
    for (name, content) in files {
        let path = directory.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }
    let state = Arc::new(ShellState::new(
        ShellDirs {
            config_dir: root.join("config").unwrap(),
            data_dir: root.join("data").unwrap(),
            cache_dir: root.join("cache").unwrap(),
        },
        Arc::new(EventBus::new(16)),
    ));
    let mut dispatcher = Dispatcher::new();
    register_shell_handlers(&mut dispatcher, &state);
    register_transform_handlers(&mut dispatcher, &state);
    let _ = request(
        &dispatcher,
        "project/open",
        serde_json::json!({ "path": root.as_str() }),
    )
    .await;
    (directory, dispatcher)
}

async fn request(dispatcher: &Dispatcher, method: &str, params: Value) -> Value {
    dispatcher
        .dispatch(Request::new(method, params))
        .await
        .outcome
        .into_std()
        .unwrap()
}

fn position(line: u32, character: u32) -> Value {
    serde_json::json!({ "line": line, "character": character })
}

fn read(directory: &tempfile::TempDir, name: &str) -> Option<String> {
    std::fs::read_to_string(directory.path().join(name)).ok()
}

/// `main.ly` declares 2.24.4 and includes `violin.ily`, which declares nothing.
const MAIN: &str = "\\version \"2.24.4\"\n\\include \"violin.ily\"\n\\score { \\violin }\n";
const VIOLIN: &str = "violin = \\relative c' {\n  c4 d e f\n}\n";

#[tokio::test]
async fn the_catalogue_is_the_operations_of_the_documents_release() {
    let (_directory, dispatcher) = harness(&[("main.ly", MAIN), ("violin.ily", VIOLIN)]).await;
    let catalogue: TransformCatalogDto = serde_json::from_value(
        request(
            &dispatcher,
            "transform/catalog",
            serde_json::json!({ "path": "violin.ily" }),
        )
        .await,
    )
    .unwrap();
    assert_eq!(catalogue.operations.len(), 17);
    let inline = catalogue
        .operations
        .iter()
        .find(|operation| operation.id == "inline-variable")
        .unwrap();
    assert_eq!(inline.parameters[0].name, "remove-definition");
    assert!(catalogue
        .languages
        .iter()
        .any(|language| language == "english"));
    assert!(catalogue.contexts.iter().any(|context| context == "Staff"));
    assert_eq!(catalogue.database.version, "2.24.4");
    assert_eq!(
        catalogue.database.source,
        TransformDatabaseSourceDto::EntryDirective
    );
    assert_eq!(catalogue.database.entry, "main.ly");
}

/// The defect this guards: an included file with no `\version` was planned with the newest
/// embedded release, because the release was read from the file being edited rather than from
/// its compilation unit's entry.
#[tokio::test]
async fn an_included_file_is_planned_with_its_entrys_release() {
    let (_directory, dispatcher) = harness(&[("main.ly", MAIN), ("violin.ily", VIOLIN)]).await;
    let value = request(
        &dispatcher,
        "transform/plan",
        serde_json::json!({
            "path": "violin.ily",
            "selection": { "start": position(1, 2), "end": position(1, 10) },
            "operation": { "operation": "transpose-interval", "interval": "M2" },
        }),
    )
    .await;
    let result: TransformPlanResultDto = serde_json::from_value(value).unwrap();
    assert_eq!(result.database.version, "2.24.4");
    assert_eq!(result.database.requested.as_deref(), Some("2.24.4"));
    assert_eq!(
        result.database.source,
        TransformDatabaseSourceDto::EntryDirective
    );
    assert!(result.database.exact);
    assert_eq!(result.database.entry, "main.ly");
    let plan = result
        .plan
        .unwrap_or_else(|| panic!("{:?}", result.refusal));
    assert_eq!(
        plan.verification.state,
        TransformVerificationStateDto::Verified
    );
    // The same text `apps/lilyforge-cli/tests/cli.rs` asserts for the same request, headlessly.
    assert_eq!(
        plan.changes[0].new_text,
        "violin = \\relative c' {\n  d4 e fis g\n}\n"
    );
}

#[tokio::test]
async fn a_plan_reads_the_unsaved_buffer_and_answers_in_editor_positions() {
    let on_disk = "\\version \"2.26.0\"\n{ c4 d e }\n";
    let (_directory, dispatcher) = harness(&[("main.ly", on_disk)]).await;
    // The buffer has a line the file does not; positions and base revision follow the buffer.
    let buffer = "\\version \"2.26.0\"\n% unsaved\n{ c4 d e }\n";
    let value = request(
        &dispatcher,
        "transform/plan",
        serde_json::json!({
            "path": "main.ly",
            "selection": { "start": position(2, 5), "end": position(2, 8) },
            "operation": { "operation": "transpose", "from": "c", "to": "d" },
            "overlays": [{ "path": "main.ly", "content": buffer }],
        }),
    )
    .await;
    let result: TransformPlanResultDto = serde_json::from_value(value).unwrap();
    let plan = result
        .plan
        .unwrap_or_else(|| panic!("{:?}", result.refusal));
    assert_eq!(
        plan.verification.state,
        TransformVerificationStateDto::Verified
    );
    assert!(plan.applicable);
    let change = &plan.changes[0];
    assert_eq!(change.path, "main.ly");
    assert_eq!(change.base_revision, transform::revision(buffer));
    // The unit revision is the buffer's too, not the file's on disk.
    assert_eq!(plan.unit_revisions.len(), 1);
    assert_eq!(plan.unit_revisions[0].revision, transform::revision(buffer));
    assert_eq!(
        change.new_text,
        "\\version \"2.26.0\"\n% unsaved\n{ c4 e fis }\n"
    );
    assert_eq!(
        change.edits[0].range.start,
        PositionDto {
            line: 2,
            character: 5
        }
    );
    assert!(plan.diff.contains("--- a/main.ly"), "{}", plan.diff);
}

#[tokio::test]
async fn a_refusal_carries_its_code_and_where() {
    let (_directory, dispatcher) =
        harness(&[("main.ly", "\\version \"2.26.0\"\n{ <c e>4 q }\n")]).await;
    let value = request(
        &dispatcher,
        "transform/plan",
        serde_json::json!({
            "path": "main.ly",
            "selection": { "start": position(1, 2), "end": position(1, 8) },
            "operation": { "operation": "transpose-interval", "interval": "M2" },
        }),
    )
    .await;
    let result: TransformPlanResultDto = serde_json::from_value(value).unwrap();
    let refusal = result.refusal.unwrap();
    assert_eq!(refusal.kind, TransformRefusalKindDto::AmbiguousSemantics);
    assert_eq!(refusal.code, "transform.refused.repetition-outside");
    assert_eq!(refusal.path.as_deref(), Some("main.ly"));
}

/// A definition moved into an existing include that already has a syntax error of its own. The
/// include is not open in the editor — no overlay — and its base is the file on disk. The error
/// it had before is not introduced by the move; comparing with an empty base would say it was.
const MOVE_MAIN: &str =
    "\\version \"2.24.4\"\n\\include \"defs.ily\"\nviolin = { c'4 d' }\n\\score { \\violin }\n";
const BROKEN_DEFS: &str = "other = { c4 @@ d }\n";

fn move_request() -> Value {
    serde_json::json!({
        "path": "main.ly",
        "selection": { "start": position(2, 1), "end": position(2, 1) },
        "operation": { "operation": "move-definition", "include": "defs.ily" },
        "overlays": [{ "path": "main.ly", "content": MOVE_MAIN }],
    })
}

#[tokio::test]
async fn check_compares_an_unopened_include_with_its_real_base() {
    let (_directory, dispatcher) =
        harness(&[("main.ly", MOVE_MAIN), ("defs.ily", BROKEN_DEFS)]).await;
    let planned: TransformPlanResultDto =
        serde_json::from_value(request(&dispatcher, "transform/plan", move_request()).await)
            .unwrap();
    let plan = planned
        .plan
        .unwrap_or_else(|| panic!("{:?}", planned.refusal));
    let revisions: Vec<Value> = plan
        .changes
        .iter()
        .map(|change| serde_json::json!({ "path": change.path, "base-revision": change.base_revision }))
        .collect();
    assert_eq!(plan.changes.len(), 2, "{:?}", plan.changes);

    let checked: TransformCheckResultDto = serde_json::from_value(
        request(
            &dispatcher,
            "transform/check",
            serde_json::json!({ "plan": move_request(), "revisions": revisions }),
        )
        .await,
    )
    .unwrap();
    assert!(!checked.stale);
    assert_eq!(checked.database.version, "2.24.4");
    let defs = checked
        .documents
        .iter()
        .find(|report| report.path == "defs.ily")
        .unwrap();
    assert!(
        defs.errors_before > 0,
        "the include's own error is in its base"
    );
    assert_eq!(defs.errors_after, defs.errors_before);
    assert!(defs.introduced.is_empty(), "{:?}", defs.introduced);
    for report in &checked.documents {
        assert!(report.introduced.is_empty(), "{report:?}");
    }
}

#[tokio::test]
async fn check_refuses_to_describe_a_plan_the_sources_no_longer_produce() {
    let (directory, dispatcher) =
        harness(&[("main.ly", MOVE_MAIN), ("defs.ily", BROKEN_DEFS)]).await;
    let planned: TransformPlanResultDto =
        serde_json::from_value(request(&dispatcher, "transform/plan", move_request()).await)
            .unwrap();
    let revisions: Vec<Value> = planned
        .plan
        .unwrap()
        .changes
        .iter()
        .map(|change| serde_json::json!({ "path": change.path, "base-revision": change.base_revision }))
        .collect();
    std::fs::write(directory.path().join("defs.ily"), "other = { c4 d }\n").unwrap();
    let checked: TransformCheckResultDto = serde_json::from_value(
        request(
            &dispatcher,
            "transform/check",
            serde_json::json!({ "plan": move_request(), "revisions": revisions }),
        )
        .await,
    )
    .unwrap();
    assert!(checked.stale);
    assert!(checked.documents.is_empty());
}

/// A unit where the edited file's meaning comes from files it does not change: `definitions.ily`
/// sets the note-name language `violin.ily` is read in, and `missing.ily` is included but absent.
const DEPENDENT_MAIN: &str = "\\include \"definitions.ily\"\n\\include \"violin.ily\"\n\\include \"missing.ily\"\n\\score { \\violin }\n";
const DEFINITIONS: &str = "\\language \"italiano\"\n";
const DEPENDENT_VIOLIN: &str = "violin = { do'4 re' }\n";

#[tokio::test]
#[allow(clippy::too_many_lines)] // One unit, then each way a dependency can change, in sequence.
async fn a_plan_carries_every_document_it_read_and_a_write_refuses_when_one_changed() {
    let (directory, dispatcher) = harness(&[
        ("main.ly", DEPENDENT_MAIN),
        ("definitions.ily", DEFINITIONS),
        ("violin.ily", DEPENDENT_VIOLIN),
        ("unrelated.ly", "{ c4 }\n"),
    ])
    .await;
    let value = request(
        &dispatcher,
        "transform/plan",
        serde_json::json!({
            "path": "violin.ily",
            "selection": { "start": position(0, 11), "end": position(0, 19) },
            "operation": { "operation": "transpose", "from": "do", "to": "re" },
        }),
    )
    .await;
    let result: TransformPlanResultDto = serde_json::from_value(value).unwrap();
    let plan = result
        .plan
        .unwrap_or_else(|| panic!("{:?}", result.refusal));
    assert_eq!(plan.changes.len(), 1, "only violin.ily is edited");
    let unit: Vec<(&str, &str)> = plan
        .unit_revisions
        .iter()
        .map(|dependency| (dependency.path.as_str(), dependency.revision.as_str()))
        .collect();
    let definitions = transform::revision(DEFINITIONS);
    assert_eq!(
        unit,
        [
            ("main.ly", transform::revision(DEPENDENT_MAIN).as_str()),
            ("definitions.ily", definitions.as_str()),
            ("violin.ily", plan.changes[0].base_revision.as_str()),
            ("missing.ily", ""),
        ]
    );

    // What the IDE sends when none of these files is open: the change, and the rest to verify.
    let change = &plan.changes[0];
    let write = |files: bool| {
        serde_json::json!({
            "files": if files {
                serde_json::json!([{ "path": change.path, "base-revision": change.base_revision, "content": change.new_text }])
            } else {
                serde_json::json!([])
            },
            "dependencies": plan.unit_revisions.iter()
                .filter(|dependency| dependency.path != change.path)
                .map(|dependency| serde_json::json!({ "path": dependency.path, "revision": dependency.revision }))
                .collect::<Vec<_>>(),
        })
    };
    let refused = |value: Value| -> TransformRefusalDto {
        let result: TransformWriteResultDto = serde_json::from_value(value).unwrap();
        assert!(
            result.written.is_empty() && result.transaction.is_none(),
            "{result:?}"
        );
        result.refusal.unwrap()
    };

    // A closed dependency edited on disk after the preview: nothing is written.
    std::fs::write(
        directory.path().join("definitions.ily"),
        "\\language \"english\"\n",
    )
    .unwrap();
    let refusal = refused(request(&dispatcher, "transform/write", write(true)).await);
    assert_eq!(refusal.kind, TransformRefusalKindDto::StaleBase);
    assert_eq!(refusal.code, "transform.refused.stale-dependency");
    assert_eq!(refusal.path.as_deref(), Some("definitions.ily"));
    assert_eq!(
        read(&directory, "violin.ily").as_deref(),
        Some(DEPENDENT_VIOLIN)
    );
    // The same check with no file to write, as when every edited file is open in the editor.
    let refusal = refused(request(&dispatcher, "transform/write", write(false)).await);
    assert_eq!(refusal.path.as_deref(), Some("definitions.ily"));
    std::fs::write(directory.path().join("definitions.ily"), DEFINITIONS).unwrap();

    // An include that did not exist and now does changes the unit too.
    std::fs::write(directory.path().join("missing.ily"), "violin = { mi'4 }\n").unwrap();
    let refusal = refused(request(&dispatcher, "transform/write", write(true)).await);
    assert_eq!(refusal.code, "transform.refused.stale-dependency");
    assert_eq!(refusal.path.as_deref(), Some("missing.ily"));
    assert_eq!(
        read(&directory, "violin.ily").as_deref(),
        Some(DEPENDENT_VIOLIN)
    );
    std::fs::remove_file(directory.path().join("missing.ily")).unwrap();

    // A dependency outside the project — shared definitions — is verified, not refused as a path.
    let shared = tempfile::tempdir().unwrap();
    let outside = shared.path().join("shared.ily");
    std::fs::write(&outside, "shared = { c }\n").unwrap();
    let outside = camino::Utf8PathBuf::from_path_buf(outside)
        .unwrap()
        .into_string();
    let with_outside = |revision: &str| {
        let mut params = write(false);
        params["dependencies"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({ "path": outside, "revision": revision }));
        params
    };
    let refusal = refused(
        request(
            &dispatcher,
            "transform/write",
            with_outside("0000000000000000"),
        )
        .await,
    );
    assert_eq!(refusal.code, "transform.refused.stale-dependency");

    // A file the unit never read changes nothing.
    std::fs::write(directory.path().join("unrelated.ly"), "{ d4 }\n").unwrap();
    let verified: TransformWriteResultDto =
        serde_json::from_value(request(&dispatcher, "transform/write", write(false)).await)
            .unwrap();
    assert!(
        verified.refusal.is_none() && verified.failure.is_none(),
        "{verified:?}"
    );
    assert!(verified.written.is_empty());
    let shared_ok: TransformWriteResultDto = serde_json::from_value(
        request(
            &dispatcher,
            "transform/write",
            with_outside(&transform::revision("shared = { c }\n")),
        )
        .await,
    )
    .unwrap();
    assert!(shared_ok.refusal.is_none(), "{shared_ok:?}");
    let written: TransformWriteResultDto =
        serde_json::from_value(request(&dispatcher, "transform/write", write(true)).await).unwrap();
    assert_eq!(written.written, ["violin.ily"], "{written:?}");
    assert_eq!(
        read(&directory, "violin.ily").as_deref(),
        Some(change.new_text.as_str())
    );
}

#[tokio::test]
async fn write_refuses_a_stale_base_and_a_file_that_appeared_and_writes_nothing() {
    let (directory, dispatcher) = harness(&[("main.ly", "{ c }\n")]).await;
    let stale: TransformWriteResultDto = serde_json::from_value(
        request(
            &dispatcher,
            "transform/write",
            serde_json::json!({ "files": [
                { "path": "new.ily", "base-revision": "", "content": "x = { d }\n" },
                { "path": "main.ly", "base-revision": transform::revision("{ d }\n"), "content": "{ e }\n" },
            ]}),
        )
        .await,
    )
    .unwrap();
    assert!(stale.written.is_empty());
    assert!(stale.transaction.is_none());
    assert_eq!(
        stale.refusal.unwrap().kind,
        TransformRefusalKindDto::StaleBase
    );
    assert!(!directory.path().join("new.ily").exists());

    // A file planned as new that exists when the write happens is refused, not overwritten.
    std::fs::write(directory.path().join("new.ily"), "someone else's\n").unwrap();
    let raced: TransformWriteResultDto = serde_json::from_value(
        request(
            &dispatcher,
            "transform/write",
            serde_json::json!({ "files": [
                { "path": "main.ly", "base-revision": transform::revision("{ c }\n"), "content": "{ e }\n" },
                { "path": "new.ily", "base-revision": "", "content": "x = { d }\n" },
            ]}),
        )
        .await,
    )
    .unwrap();
    let refusal = raced.refusal.unwrap();
    assert_eq!(refusal.path.as_deref(), Some("new.ily"));
    assert_eq!(
        read(&directory, "new.ily").as_deref(),
        Some("someone else's\n")
    );
    assert_eq!(read(&directory, "main.ly").as_deref(), Some("{ c }\n"));
}

#[tokio::test]
async fn a_write_is_a_set_that_can_be_finalised_or_rolled_back() {
    let (directory, dispatcher) = harness(&[("main.ly", "{ c }\n")]).await;
    let files = serde_json::json!({ "files": [
        { "path": "main.ly", "base-revision": transform::revision("{ c }\n"), "content": "{ e }\n" },
        { "path": "parts/new.ily", "base-revision": "", "content": "x = { d }\n" },
    ]});
    let written: TransformWriteResultDto =
        serde_json::from_value(request(&dispatcher, "transform/write", files.clone()).await)
            .unwrap();
    assert_eq!(written.written, ["main.ly", "parts/new.ily"]);
    assert_eq!(read(&directory, "main.ly").as_deref(), Some("{ e }\n"));
    let rolled_back: TransformRollbackResultDto = serde_json::from_value(
        request(
            &dispatcher,
            "transform/rollback",
            serde_json::json!({ "transaction": written.transaction.unwrap() }),
        )
        .await,
    )
    .unwrap();
    assert!(rolled_back.restored);
    assert_eq!(read(&directory, "main.ly").as_deref(), Some("{ c }\n"));
    assert!(!directory.path().join("parts").exists());

    let written: TransformWriteResultDto =
        serde_json::from_value(request(&dispatcher, "transform/write", files).await).unwrap();
    let transaction = written.transaction.unwrap();
    request(
        &dispatcher,
        "transform/finalize",
        serde_json::json!({ "transaction": transaction }),
    )
    .await;
    assert_eq!(
        read(&directory, "parts/new.ily").as_deref(),
        Some("x = { d }\n")
    );
    let expired = dispatcher
        .dispatch(Request::new(
            "transform/rollback",
            serde_json::json!({ "transaction": transaction }),
        ))
        .await
        .outcome
        .into_std();
    assert!(
        expired.is_err(),
        "a finalised write can no longer be rolled back"
    );
}

/// A failure after the first member of the set would have been written — the second member's
/// directory cannot be created, because a regular file stands where it must go. The whole set
/// fails, and the first member is unchanged.
#[tokio::test]
async fn a_write_that_fails_partway_leaves_every_file_as_it_was() {
    let (directory, dispatcher) =
        harness(&[("main.ly", "{ c }\n"), ("parts", "not a directory\n")]).await;
    let failed: TransformWriteResultDto = serde_json::from_value(
        request(
            &dispatcher,
            "transform/write",
            serde_json::json!({ "files": [
                { "path": "main.ly", "base-revision": transform::revision("{ c }\n"), "content": "{ e }\n" },
                { "path": "parts/new.ily", "base-revision": "", "content": "x = { d }\n" },
            ]}),
        )
        .await,
    )
    .unwrap();
    assert!(failed.written.is_empty());
    assert!(failed.transaction.is_none());
    let failure = failed.failure.unwrap();
    assert_eq!(failure.path, "parts/new.ily");
    assert!(failure.restored);
    assert!(failure.unrestored.is_empty());
    assert_eq!(read(&directory, "main.ly").as_deref(), Some("{ c }\n"));
    assert_eq!(
        read(&directory, "parts").as_deref(),
        Some("not a directory\n")
    );
    let leftovers: Vec<_> = std::fs::read_dir(directory.path())
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(lilyproject::ATOMIC_WRITE_TMP_PREFIX))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[tokio::test]
async fn a_path_outside_the_project_is_refused() {
    let (_directory, dispatcher) = harness(&[("main.ly", "{ c }\n")]).await;
    let outcome = dispatcher
        .dispatch(Request::new(
            "transform/write",
            serde_json::json!({ "files": [{ "path": "../escape.ly", "base-revision": "", "content": "x" }] }),
        ))
        .await
        .outcome
        .into_std();
    assert!(outcome.is_err());
}
