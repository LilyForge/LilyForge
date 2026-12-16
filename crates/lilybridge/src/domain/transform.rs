// SPDX-License-Identifier: MIT OR Apache-2.0

//! `transform/*` — semantic source transformations for the IDE (`docs/TRANSFORMATIONS.md`).
//!
//! - `transform/catalog`: every transformation and its parameters, plus the note-name languages
//!   and context types of the release a document is read with — Rust-owned data, so the dialog
//!   keeps no list of its own.
//! - `transform/plan`: plan one transformation over the compilation unit that contains a document,
//!   with the editor's unsaved buffers read in place of the files on disk.
//! - `transform/check`: the syntax errors a plan's texts would introduce, each compared with the
//!   exact base text the plan was made from — an optional check, and never evidence of equivalence,
//!   which is the plan's own verification.
//! - `transform/write`, `/rollback`, `/finalize`: write the files the editor does not hold open as
//!   one set through `lilycore::fileset` — verified, staged, committed, rolled back on failure —
//!   and keep the committed set undoable until the editor has applied its part.
//!
//! # One unit, one release
//!
//! Every method reads a document as part of its compilation unit — the unit of the first project
//! entry point that includes it, through `lilyparse::transform::collect_unit` — and reads that
//! unit with the release `lilyparse::transform::select_database` chooses: the entry's `\version`,
//! else the active toolchain's version, else the newest embedded release. An included file with
//! no `\version` of its own is therefore read with its entry's release, and every answer says
//! which release that was.
//!
//! Files the editor holds open are edited by the editor, so that the change is one undoable step
//! there; this domain never writes behind an open buffer's back.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use lilycore::cancel::CancellationToken;
use lilycore::fileset::{
    commit_file_set, CommittedSet, Expectation, FileChange, FileGuard, FileSetError, Rollback,
    StaleReason,
};
use lilycore::span::{TextRange, TextSize};
use lilycore::text::{LineCol, PositionEncoding, Text};
use lilycore::vfs::VfsPath;
use lilyparse::transform::{
    self, catalog, collect_unit, declared_version, newest_embedded, resolve_include_path,
    select_database, DatabaseSelection, DatabaseSource, TransformDocument, TransformInput,
    TransformPlan, UnitSource,
};
use serde_json::Value;

use crate::dispatch::{Dispatcher, HandlerResult};
use crate::dto::diagnostic::{PositionDto, RangeDto};
use crate::dto::transform::{
    TransformCatalogDto, TransformCatalogParamsDto, TransformChangeDto, TransformCheckParamsDto,
    TransformCheckReportDto, TransformCheckResultDto, TransformDatabaseDto,
    TransformDatabaseSourceDto, TransformEditDto, TransformNoteDto, TransformOverlayDto,
    TransformPlanDto, TransformPlanParamsDto, TransformPlanResultDto, TransformRefusalDto,
    TransformRefusalKindDto, TransformRollbackResultDto, TransformTransactionParamsDto,
    TransformUnitRevisionDto, TransformVerificationDto, TransformWriteFailureDto,
    TransformWriteParamsDto, TransformWriteResultDto,
};
use crate::envelope::BridgeError;
use crate::handlers::{to_value, ShellState};

/// How long a committed set stays undoable when the editor never finalises it.
const TRANSACTION_LIFETIME: Duration = Duration::from_secs(600);

/// Register every `transform/*` method.
pub fn register_transform_handlers(dispatcher: &mut Dispatcher, state: &Arc<ShellState>) {
    macro_rules! route {
        ($method:literal, $handler:path) => {{
            let state = Arc::clone(state);
            dispatcher.register($method, move |params, token| {
                let state = Arc::clone(&state);
                async move { $handler(state, params, token).await }
            });
        }};
    }

    route!("transform/catalog", handle_catalog);
    route!("transform/plan", handle_plan);
    route!("transform/check", handle_check);
    route!("transform/write", handle_write);
    route!("transform/rollback", handle_rollback);
    route!("transform/finalize", handle_finalize);
}

fn parse<T: serde::de::DeserializeOwned>(params: Value) -> Result<T, BridgeError> {
    serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))
}

fn blocking_failure(error: &tokio::task::JoinError) -> BridgeError {
    BridgeError::internal(format!("transformation panicked: {error}"))
}

/// The open project's root and its entry-point files, most prominent first.
async fn project(state: &Arc<ShellState>) -> Result<(VfsPath, Vec<VfsPath>), BridgeError> {
    let cache = state.cache.lock().await;
    let Some(live) = &cache.live else {
        return Err(BridgeError::invalid_request("no project is open"));
    };
    let project = &live.project;
    let entries = project
        .entry_points()
        .iter()
        .filter_map(|entry| {
            project
                .index()
                .by_id(entry.file)
                .map(|file| file.path.clone())
        })
        .collect();
    Ok((project.root().clone(), entries))
}

fn project_path(root: &VfsPath, relative: &str) -> Result<VfsPath, BridgeError> {
    let path = root
        .join(relative)
        .map_err(|error| BridgeError::invalid_request(format!("bad path {relative:?}: {error}")))?;
    if !crate::containment::is_inside(&path, root) {
        return Err(BridgeError::invalid_request(format!(
            "{relative:?} is outside the project"
        )));
    }
    Ok(path)
}

/// A dependency's path: project-relative, or absolute for a file the unit read from outside the
/// project (an include of shared definitions). Only verified, never written, so it need not be
/// inside the project.
fn dependency_path(root: &VfsPath, path: &str) -> Result<VfsPath, BridgeError> {
    VfsPath::new(path)
        .or_else(|_| root.join(path))
        .map_err(|error| BridgeError::invalid_request(format!("bad path {path:?}: {error}")))
}

fn relative_to(root: &VfsPath, key: &str) -> String {
    VfsPath::new(key)
        .ok()
        .and_then(|path| path.strip_prefix(root))
        .map_or_else(|| key.to_owned(), |relative| relative.as_str().to_owned())
}

fn utf16_range(text: &str, range: TextRange) -> RangeDto {
    let parsed = Text::from_str(text).unwrap_or_default();
    let position = |offset: TextSize| {
        let line_col = parsed
            .line_index()
            .offset_to_line_col(offset, PositionEncoding::Utf16)
            .unwrap_or(LineCol::new(0, 0));
        PositionDto {
            line: line_col.line,
            character: line_col.col,
        }
    };
    RangeDto {
        start: position(range.start()),
        end: position(range.end()),
    }
}

fn byte_range(text: &str, range: RangeDto) -> Result<TextRange, BridgeError> {
    let parsed =
        Text::from_str(text).map_err(|error| BridgeError::invalid_request(error.to_string()))?;
    let offset = |position: PositionDto| {
        parsed
            .line_index()
            .line_col_to_offset(
                LineCol::new(position.line, position.character),
                PositionEncoding::Utf16,
            )
            .ok_or_else(|| {
                BridgeError::invalid_request(format!(
                    "{}:{} is not a position in the document",
                    position.line, position.character
                ))
            })
    };
    TextRange::new(offset(range.start)?, offset(range.end)?)
        .map_err(|error| BridgeError::invalid_request(error.to_string()))
}

/// A document's compilation unit, read with the editor's buffers.
struct Unit {
    documents: Vec<TransformDocument>,
    target: usize,
}

/// Gather the unit containing `path`: through `explicit` when named, else the first project entry
/// point that includes it, else the document alone.
fn gather(
    root: &VfsPath,
    entries: &[VfsPath],
    path: &str,
    explicit: Option<&str>,
    overlays: &[TransformOverlayDto],
) -> Result<Unit, BridgeError> {
    let target = project_path(root, path)?;
    let overlays: BTreeMap<String, String> = overlays
        .iter()
        .map(|overlay| {
            project_path(root, &overlay.path)
                .map(|path| (path.as_str().to_owned(), overlay.content.clone()))
        })
        .collect::<Result<_, _>>()?;
    let read = |key: &str| -> Option<String> {
        overlays
            .get(key)
            .cloned()
            .or_else(|| std::fs::read_to_string(key).ok())
    };
    let owned = |key: &str| VfsPath::new(key).is_ok_and(|candidate| candidate.starts_with(root));
    let exists = |key: &str| overlays.contains_key(key) || std::path::Path::new(key).is_file();
    let resolve = |entry: &str, from: &str, include: &str| {
        resolve_include_path(from, include, Some(entry), &exists)
    };
    let source = UnitSource {
        read: &read,
        resolve: &resolve,
        owned: &owned,
    };
    let explicit = explicit
        .map(|entry| project_path(root, entry))
        .transpose()?;
    let candidates: Vec<&str> = explicit
        .iter()
        .chain(entries)
        .map(VfsPath::as_str)
        .collect();
    let db = newest_embedded()
        .ok_or_else(|| BridgeError::internal("no builtin database is embedded"))?;
    let (documents, target) = collect_unit(&candidates, target.as_str(), &source, db)
        .ok_or_else(|| BridgeError::invalid_request(format!("cannot read {path}")))?;
    Ok(Unit { documents, target })
}

/// The release for a unit whose entry is `entry_text`: the shared policy, with the active
/// toolchain asked only when the entry declares no `\version`.
async fn database(
    state: &Arc<ShellState>,
    entry_text: &str,
    token: CancellationToken,
) -> Result<DatabaseSelection, BridgeError> {
    let toolchain = if declared_version(entry_text).is_none() {
        crate::domain::catalog::active_toolchain_version(state, token).await
    } else {
        None
    };
    select_database(entry_text, &|| toolchain)
        .ok_or_else(|| BridgeError::internal("no builtin database is embedded"))
}

fn database_dto(selection: &DatabaseSelection, entry: String) -> TransformDatabaseDto {
    let report = selection.report();
    TransformDatabaseDto {
        version: report.version,
        requested: report.requested,
        source: match report.source {
            DatabaseSource::EntryDirective => TransformDatabaseSourceDto::EntryDirective,
            DatabaseSource::Toolchain => TransformDatabaseSourceDto::Toolchain,
            DatabaseSource::NewestEmbedded => TransformDatabaseSourceDto::NewestEmbedded,
        },
        exact: report.exact,
        entry,
    }
}

async fn handle_catalog(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> HandlerResult {
    let params: TransformCatalogParamsDto = if params.is_null() {
        TransformCatalogParamsDto::default()
    } else {
        parse(params)?
    };
    let (entry_text, entry) = match &params.path {
        Some(path) => {
            let (root, entries) = project(&state).await?;
            let path = path.clone();
            let overlays = params.overlays.clone();
            let unit = tokio::task::spawn_blocking({
                let root = root.clone();
                move || gather(&root, &entries, &path, None, &overlays)
            })
            .await
            .map_err(|error| blocking_failure(&error))??;
            let entry = &unit.documents[0];
            (entry.text.clone(), relative_to(&root, &entry.key))
        }
        None => (String::new(), String::new()),
    };
    let selection = database(&state, &entry_text, token).await?;
    to_value(&TransformCatalogDto {
        operations: catalog::operations().into_iter().map(Into::into).collect(),
        languages: selection
            .db
            .pitch_languages()
            .into_iter()
            .map(str::to_owned)
            .collect(),
        contexts: selection
            .db
            .context_names()
            .into_iter()
            .map(str::to_owned)
            .collect(),
        database: database_dto(&selection, entry),
    })
}

/// A plan and everything it was made from.
struct Planned {
    root: VfsPath,
    documents: Vec<TransformDocument>,
    outcome: Result<TransformPlan, transform::Refusal>,
    database: TransformDatabaseDto,
    selection: DatabaseSelection,
}

async fn plan_request(
    state: &Arc<ShellState>,
    params: TransformPlanParamsDto,
    token: CancellationToken,
) -> Result<Planned, BridgeError> {
    token.check().map_err(|_| BridgeError::cancelled())?;
    let (root, entries) = project(state).await?;
    let unit = tokio::task::spawn_blocking({
        let root = root.clone();
        let path = params.path.clone();
        let entry = params.entry.clone();
        let overlays = params.overlays.clone();
        move || gather(&root, &entries, &path, entry.as_deref(), &overlays)
    })
    .await
    .map_err(|error| blocking_failure(&error))??;
    let selection = database(state, &unit.documents[0].text, token).await?;
    let database = database_dto(&selection, relative_to(&root, &unit.documents[0].key));
    tokio::task::spawn_blocking(move || {
        let selected = byte_range(&unit.documents[unit.target].text, params.selection)?;
        let operation: transform::Operation = params.operation.into();
        let entry = unit.documents[0].key.clone();
        let exists = |key: &str| {
            unit.documents.iter().any(|document| document.key == key)
                || std::path::Path::new(key).is_file()
        };
        let resolve =
            |from: &str, include: &str| resolve_include_path(from, include, Some(&entry), &exists);
        let outcome = transform::plan(
            TransformInput {
                documents: &unit.documents,
                entry: 0,
                document: unit.target,
                selection: selected,
                db: selection.db,
                resolve_include: &resolve,
            },
            &operation,
        );
        Ok(Planned {
            root,
            documents: unit.documents,
            outcome,
            database,
            selection,
        })
    })
    .await
    .map_err(|error| blocking_failure(&error))?
}

fn refusal_dto(planned: &Planned, refusal: &transform::Refusal) -> TransformRefusalDto {
    TransformRefusalDto {
        kind: refusal.kind.into(),
        code: refusal.code.clone(),
        message: refusal.message.clone(),
        path: refusal
            .location
            .and_then(|location| planned.documents.get(location.document))
            .map(|document| relative_to(&planned.root, &document.key)),
        range: refusal.location.and_then(|location| {
            let text = &planned.documents.get(location.document)?.text;
            let range =
                TextRange::new(location.range.start.into(), location.range.end.into()).ok()?;
            Some(utf16_range(text, range))
        }),
    }
}

fn plan_dto(planned: &Planned, plan: &TransformPlan) -> TransformPlanDto {
    let relative = |key: &str| relative_to(&planned.root, key);
    let mut diff = plan.diff.clone();
    for change in &plan.changes {
        diff = diff.replace(&change.key, &relative(&change.key));
    }
    TransformPlanDto {
        operation: plan.operation.id().to_owned(),
        title: plan.title.clone(),
        summary: plan.summary.clone(),
        assumptions: plan
            .assumptions
            .iter()
            .map(|assumption| TransformNoteDto {
                code: assumption.code.clone(),
                message: assumption.message.clone(),
            })
            .collect(),
        changes: plan
            .changes
            .iter()
            .map(|change| {
                let base = change
                    .document
                    .and_then(|index| planned.documents.get(index))
                    .map_or("", |document| document.text.as_str());
                TransformChangeDto {
                    path: relative(&change.key),
                    created: change.document.is_none(),
                    base_revision: change.base_revision.clone(),
                    edits: change
                        .edits
                        .iter()
                        .map(|edit| TransformEditDto {
                            range: utf16_range(
                                base,
                                TextRange::new(edit.range.start.into(), edit.range.end.into())
                                    .unwrap_or_else(|_| TextRange::empty(TextSize::from(0))),
                            ),
                            text: edit.text.clone(),
                        })
                        .collect(),
                    new_text: change.new_text.clone(),
                }
            })
            .collect(),
        diff,
        verification: TransformVerificationDto::from(&plan.verification),
        applicable: plan.applicable(),
        unit_revisions: plan
            .unit_revisions
            .iter()
            .map(|dependency| TransformUnitRevisionDto {
                path: relative(&dependency.key),
                revision: dependency.revision.clone(),
            })
            .collect(),
    }
}

async fn handle_plan(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> HandlerResult {
    let params: TransformPlanParamsDto = parse(params)?;
    let planned = plan_request(&state, params, token).await?;
    let (plan, refusal) = match &planned.outcome {
        Ok(plan) => (Some(plan_dto(&planned, plan)), None),
        Err(refusal) => (None, Some(refusal_dto(&planned, refusal))),
    };
    to_value(&TransformPlanResultDto {
        plan,
        refusal,
        database: planned.database.clone(),
    })
}

async fn handle_check(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> HandlerResult {
    let params: TransformCheckParamsDto = parse(params)?;
    let revisions = params.revisions;
    let planned = plan_request(&state, params.plan, token).await?;
    let result = tokio::task::spawn_blocking(move || {
        let plan = match &planned.outcome {
            Ok(plan) => plan,
            Err(refusal) => {
                return TransformCheckResultDto {
                    documents: Vec::new(),
                    stale: true,
                    refusal: Some(refusal_dto(&planned, refusal)),
                    database: planned.database.clone(),
                }
            }
        };
        // The request must still produce the plan that was shown: the same documents, from the same
        // bases. Otherwise the check would describe a different edit.
        let shown: BTreeMap<&str, &str> = revisions
            .iter()
            .map(|revision| (revision.path.as_str(), revision.base_revision.as_str()))
            .collect();
        let replanned: BTreeMap<String, &str> = plan
            .changes
            .iter()
            .map(|change| {
                (
                    relative_to(&planned.root, &change.key),
                    change.base_revision.as_str(),
                )
            })
            .collect();
        let same_plan = shown.len() == replanned.len()
            && replanned
                .iter()
                .all(|(path, base)| shown.get(path.as_str()) == Some(base));
        if !same_plan {
            return TransformCheckResultDto {
                documents: Vec::new(),
                stale: true,
                refusal: None,
                database: planned.database.clone(),
            };
        }
        let db = planned.selection.db;
        let errors = |text: &str| -> Vec<String> {
            Text::from_str(text).map_or_else(
                |error| vec![error.to_string()],
                |text| {
                    lilyparse::parse_with_builtins(&text, Some(db))
                        .errors()
                        .iter()
                        .map(|error| error.message.clone())
                        .collect()
                },
            )
        };
        let documents = plan
            .changes
            .iter()
            .map(|change| {
                // The base is the exact text the plan read: an editor buffer, or the file on disk
                // for a document the editor does not hold, or nothing for a created file.
                let base = change
                    .document
                    .and_then(|index| planned.documents.get(index))
                    .map_or("", |document| document.text.as_str());
                let before = errors(base);
                let after = errors(&change.new_text);
                let mut remaining = before.clone();
                let introduced: Vec<String> = after
                    .iter()
                    .filter(|message| {
                        match remaining.iter().position(|existing| existing == *message) {
                            Some(index) => {
                                remaining.remove(index);
                                false
                            }
                            None => true,
                        }
                    })
                    .take(20)
                    .cloned()
                    .collect();
                TransformCheckReportDto {
                    path: relative_to(&planned.root, &change.key),
                    errors_before: u32::try_from(before.len()).unwrap_or(u32::MAX),
                    errors_after: u32::try_from(after.len()).unwrap_or(u32::MAX),
                    introduced,
                }
            })
            .collect();
        TransformCheckResultDto {
            documents,
            stale: false,
            refusal: None,
            database: planned.database.clone(),
        }
    })
    .await
    .map_err(|error| blocking_failure(&error))?;
    to_value(&result)
}

struct Pending {
    set: CommittedSet,
    root: VfsPath,
    at: Instant,
}

fn transactions() -> &'static Mutex<HashMap<String, Pending>> {
    static TRANSACTIONS: OnceLock<Mutex<HashMap<String, Pending>>> = OnceLock::new();
    TRANSACTIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn next_transaction_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.subsec_nanos());
    format!("{:x}-{nanos:x}", NEXT.fetch_add(1, Ordering::Relaxed))
}

fn stale_message(path: &str, reason: StaleReason, dependency: bool, pre_commit: bool) -> String {
    let what = if dependency {
        format!("`{path}`, which the transformation read,")
    } else {
        format!("`{path}`")
    };
    let when = if pre_commit {
        "while the transformation was being written; nothing was written"
    } else {
        "since the transformation was planned; plan it again"
    };
    match reason {
        StaleReason::ExistsNow => format!("{what} exists now; it did not {when}"),
        StaleReason::Unreadable => format!("{what} can no longer be read"),
        StaleReason::Missing => format!("{what} no longer exists"),
        StaleReason::Changed => format!("{what} changed {when}"),
        StaleReason::Duplicate => format!("`{path}` is named twice in one change"),
    }
}

fn unrestored_paths(root: &VfsPath, rollback: &Rollback) -> Vec<String> {
    match rollback {
        Rollback::Restored => Vec::new(),
        Rollback::Incomplete { unrestored } => unrestored
            .iter()
            .map(|path| relative_to(root, path.as_str()))
            .collect(),
    }
}

/// The files a `transform/write` writes, and the dependencies it verifies without writing.
fn file_set(
    root: &VfsPath,
    params: &TransformWriteParamsDto,
) -> Result<(Vec<FileChange>, Vec<FileGuard>), BridgeError> {
    let changes = params
        .files
        .iter()
        .map(|file| {
            Ok(FileChange {
                path: project_path(root, &file.path)?,
                expected: if file.base_revision.is_empty() {
                    Expectation::Absent
                } else {
                    Expectation::Revision(file.base_revision.clone())
                },
                contents: file.content.as_bytes().to_vec(),
            })
        })
        .collect::<Result<Vec<_>, BridgeError>>()?;
    let guards = params
        .dependencies
        .iter()
        .filter(|dependency| !params.files.iter().any(|file| file.path == dependency.path))
        .map(|dependency| {
            Ok(FileGuard {
                path: dependency_path(root, &dependency.path)?,
                expected: if dependency.revision.is_empty() {
                    Expectation::Absent
                } else {
                    Expectation::Revision(dependency.revision.clone())
                },
            })
        })
        .collect::<Result<Vec<_>, BridgeError>>()?;
    Ok((changes, guards))
}

async fn handle_write(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: TransformWriteParamsDto = parse(params)?;
    let (root, _) = project(&state).await?;
    let result =
        tokio::task::spawn_blocking(move || -> Result<TransformWriteResultDto, BridgeError> {
            let (changes, guards) = file_set(&root, &params)?;
            let revision = |bytes: &[u8]| transform::revision(&String::from_utf8_lossy(bytes));
            match commit_file_set(
                &changes,
                &guards,
                &revision,
                lilyproject::ATOMIC_WRITE_TMP_PREFIX,
            ) {
                Ok(set) => {
                    let written = set
                        .paths()
                        .iter()
                        .map(|path| relative_to(&root, path.as_str()))
                        .collect();
                    let id = next_transaction_id();
                    let mut pending = transactions().lock().map_err(|_| {
                        BridgeError::internal("the transaction registry is poisoned")
                    })?;
                    pending.retain(|_, entry| entry.at.elapsed() < TRANSACTION_LIFETIME);
                    pending.insert(
                        id.clone(),
                        Pending {
                            set,
                            root: root.clone(),
                            at: Instant::now(),
                        },
                    );
                    Ok(TransformWriteResultDto {
                        written,
                        transaction: Some(id),
                        refusal: None,
                        failure: None,
                    })
                }
                Err(FileSetError::Stale {
                    path,
                    reason,
                    pre_commit,
                }) => {
                    let dependency = guards.iter().any(|guard| guard.path == path);
                    let path = relative_to(&root, path.as_str());
                    Ok(TransformWriteResultDto {
                        written: Vec::new(),
                        transaction: None,
                        refusal: Some(TransformRefusalDto {
                            kind: TransformRefusalKindDto::StaleBase,
                            code: if dependency {
                                "transform.refused.stale-dependency"
                            } else {
                                "transform.refused.stale-base"
                            }
                            .to_owned(),
                            message: stale_message(&path, reason, dependency, pre_commit),
                            path: Some(path),
                            range: None,
                        }),
                        failure: None,
                    })
                }
                Err(FileSetError::Staging { path, error }) => Ok(TransformWriteResultDto {
                    written: Vec::new(),
                    transaction: None,
                    refusal: None,
                    failure: Some(TransformWriteFailureDto {
                        path: relative_to(&root, path.as_str()),
                        message: format!("{error}; nothing was changed"),
                        restored: true,
                        unrestored: Vec::new(),
                    }),
                }),
                Err(FileSetError::Commit {
                    path,
                    error,
                    rollback,
                }) => Ok(TransformWriteResultDto {
                    written: Vec::new(),
                    transaction: None,
                    refusal: None,
                    failure: Some(TransformWriteFailureDto {
                        path: relative_to(&root, path.as_str()),
                        message: error.to_string(),
                        restored: rollback == Rollback::Restored,
                        unrestored: unrestored_paths(&root, &rollback),
                    }),
                }),
            }
        })
        .await
        .map_err(|error| blocking_failure(&error))??;
    to_value(&result)
}

fn take_transaction(id: &str) -> Result<Pending, BridgeError> {
    transactions()
        .lock()
        .map_err(|_| BridgeError::internal("the transaction registry is poisoned"))?
        .remove(id)
        .filter(|pending| pending.at.elapsed() < TRANSACTION_LIFETIME)
        .ok_or_else(|| {
            BridgeError::invalid_request(format!(
                "no pending transformation write `{id}`: it was finalised, rolled back or expired"
            ))
        })
}

async fn handle_rollback(
    _state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: TransformTransactionParamsDto = parse(params)?;
    let pending = take_transaction(&params.transaction)?;
    let result = tokio::task::spawn_blocking(move || {
        let rollback = pending.set.rollback(lilyproject::ATOMIC_WRITE_TMP_PREFIX);
        TransformRollbackResultDto {
            restored: rollback == Rollback::Restored,
            unrestored: unrestored_paths(&pending.root, &rollback),
        }
    })
    .await
    .map_err(|error| blocking_failure(&error))?;
    to_value(&result)
}

async fn handle_finalize(
    _state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: TransformTransactionParamsDto = parse(params)?;
    drop(take_transaction(&params.transaction)?);
    to_value(&serde_json::json!({}))
}

#[cfg(test)]
mod tests;
