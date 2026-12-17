// SPDX-License-Identifier: MIT OR Apache-2.0

//! `snippets/*` — scoped snippets and their one-writer persistence (`docs/SNIPPETS.md`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use lilycore::cancel::CancellationToken;
use lilycore::vfs::VfsPath;
use lilyproject::snippet::{
    load_scope_file, read_scope_file, render_body, save_scope_file, LoadedSnippetFile,
    SnippetError, SnippetFile, SnippetId, SnippetQuery, SnippetRegistry, SnippetScope,
};
use serde_json::Value;

use crate::containment::writable_destination;
use crate::dispatch::{Dispatcher, HandlerResult};
use crate::dto::snippet::{
    SnippetDefinitionDto, SnippetDto, SnippetListParamsDto, SnippetListResultDto,
    SnippetMutationDto, SnippetMutationResultDto, SnippetProblemDto, SnippetRecoveryDto,
    SnippetRenderParamsDto, SnippetRenderResultDto, SnippetScopeDto, SnippetTabstopDto,
    SnippetValidateParamsDto, SnippetValidateResultDto,
};
use crate::envelope::BridgeError;
use crate::handlers::{to_value, ShellState};

/// Register every `snippets/*` method.
pub fn register_snippet_handlers(dispatcher: &mut Dispatcher, state: &Arc<ShellState>) {
    macro_rules! route {
        ($method:literal, $handler:path) => {{
            let state = Arc::clone(state);
            dispatcher.register($method, move |params, token| {
                let state = Arc::clone(&state);
                async move { $handler(state, params, token).await }
            });
        }};
    }

    route!("snippets/list", handle_list);
    route!("snippets/render", handle_render);
    route!("snippets/validate", handle_validate);
    route!("snippets/mutate", handle_mutate);
}

async fn handle_list(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> HandlerResult {
    token.check().map_err(|_| BridgeError::cancelled())?;
    let params: SnippetListParamsDto = if params.is_null() {
        SnippetListParamsDto::default()
    } else {
        serde_json::from_value(params)
            .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?
    };
    let roots = roots(&state).await;
    let result = tokio::task::spawn_blocking(move || open_list(&roots, &params))
        .await
        .map_err(|error| BridgeError::internal(format!("snippet loading panicked: {error}")))??;
    to_value(&result)
}

async fn handle_render(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: SnippetRenderParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;
    let roots = roots(&state).await;
    let result = tokio::task::spawn_blocking(move || {
        let opened = open_registry(&roots)?;
        let id = SnippetId::new(params.id).map_err(input_error)?;
        let definition = opened
            .registry
            .effective(&id)
            .filter(|definition| definition.snippet.enabled)
            .ok_or_else(|| {
                BridgeError::invalid_request(format!("no enabled snippet named `{id}`"))
            })?;
        let preview = render_body(&definition.snippet.body, &params.values).map_err(input_error)?;
        Ok::<_, BridgeError>(SnippetRenderResultDto {
            scope: definition.scope.into(),
            text: preview.text,
            tabstops: preview
                .tabstops
                .into_iter()
                .map(|tabstop| SnippetTabstopDto {
                    index: tabstop.index,
                    default: tabstop.default,
                    occurrences: tabstop.occurrences,
                })
                .collect(),
        })
    })
    .await
    .map_err(|error| BridgeError::internal(format!("snippet rendering panicked: {error}")))??;
    to_value(&result)
}

#[allow(clippy::unused_async)]
async fn handle_validate(
    _state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: SnippetValidateParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;
    let converted = lilyproject::snippet::Snippet::try_from(params.snippet);
    let result = match converted {
        Ok(snippet) => {
            let file = SnippetFile {
                schema_version: lilyproject::snippet::SNIPPET_SCHEMA_VERSION,
                snippets: vec![snippet.clone()],
            };
            match file.validate() {
                Ok(()) => {
                    let preview =
                        render_body(&snippet.body, &BTreeMap::new()).map_err(input_error)?;
                    SnippetValidateResultDto {
                        valid: true,
                        problems: Vec::new(),
                        preview: Some(SnippetRenderResultDto {
                            scope: SnippetScopeDto::Project,
                            text: preview.text,
                            tabstops: preview
                                .tabstops
                                .into_iter()
                                .map(|tabstop| SnippetTabstopDto {
                                    index: tabstop.index,
                                    default: tabstop.default,
                                    occurrences: tabstop.occurrences,
                                })
                                .collect(),
                        }),
                    }
                }
                Err(error) => invalid_result(&error),
            }
        }
        Err(error) => invalid_result(&error),
    };
    to_value(&result)
}

async fn handle_mutate(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> HandlerResult {
    let mutation: SnippetMutationDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;
    if let SnippetMutationDto::Export { destination, .. } = &mutation {
        let destination = VfsPath::new(destination).map_err(|error| {
            BridgeError::invalid_request(format!("invalid export path: {error}"))
        })?;
        writable_destination(&state, &destination).await?;
    }
    let _writer = state.snippet_writer.lock().await;
    token.check().map_err(|_| BridgeError::cancelled())?;
    let roots = roots(&state).await;
    let result = tokio::task::spawn_blocking(move || mutate(&roots, mutation))
        .await
        .map_err(|error| BridgeError::internal(format!("snippet mutation panicked: {error}")))??;
    to_value(&result)
}

#[derive(Debug, Clone)]
struct SnippetRoots {
    user: VfsPath,
    project: Option<VfsPath>,
}

async fn roots(state: &Arc<ShellState>) -> SnippetRoots {
    let project = state
        .cache
        .lock()
        .await
        .live
        .as_ref()
        .map(|live| live.project.root().clone());
    SnippetRoots {
        user: state
            .dirs
            .config_dir
            .join("snippets.json")
            .unwrap_or_else(|_| state.dirs.config_dir.clone()),
        project,
    }
}

struct OpenedRegistry {
    registry: SnippetRegistry,
    recoveries: Vec<SnippetRecoveryDto>,
}

fn open_registry(roots: &SnippetRoots) -> Result<OpenedRegistry, BridgeError> {
    let user = load(roots, SnippetScope::User)?;
    let workspace = load(roots, SnippetScope::Workspace)?;
    let project = load(roots, SnippetScope::Project)?;
    let mut recoveries = Vec::new();
    for (scope, loaded) in [
        (SnippetScope::User, &user),
        (SnippetScope::Workspace, &workspace),
        (SnippetScope::Project, &project),
    ] {
        if let (Some(preserved), Some(reason)) = (
            loaded.recovered_from.as_ref(),
            loaded.recovery_problem.as_ref(),
        ) {
            recoveries.push(SnippetRecoveryDto {
                scope: scope.into(),
                preserved: preserved.to_string(),
                reason: reason.clone(),
            });
        }
    }
    Ok(OpenedRegistry {
        registry: SnippetRegistry::resolve(user.file, workspace.file, project.file),
        recoveries,
    })
}

fn open_list(
    roots: &SnippetRoots,
    params: &SnippetListParamsDto,
) -> Result<SnippetListResultDto, BridgeError> {
    let opened = open_registry(roots)?;
    let version = params
        .lilypond_version
        .as_deref()
        .map(str::parse)
        .transpose()
        .map_err(|error| {
            BridgeError::invalid_request(format!("invalid LilyPond version: {error}"))
        })?;
    let snippets = opened
        .registry
        .search(&SnippetQuery {
            text: params.text.clone(),
            tag: params.tag.clone(),
            mode: params.mode.map(Into::into),
            scope: params.scope.map(Into::into),
            lilypond_version: version,
            include_disabled: params.include_disabled,
            include_shadowed: params.include_shadowed,
        })
        .into_iter()
        .map(|definition| SnippetDefinitionDto {
            snippet: (&definition.snippet).into(),
            scope: definition.scope.into(),
            effective: definition.effective,
            shadowed_by: definition.shadowed_by.map(Into::into),
        })
        .collect();
    Ok(SnippetListResultDto {
        snippets,
        recoveries: opened.recoveries,
    })
}

fn mutate(
    roots: &SnippetRoots,
    mutation: SnippetMutationDto,
) -> Result<SnippetMutationResultDto, BridgeError> {
    let (transferred, destination) = match mutation {
        SnippetMutationDto::Save {
            scope,
            original_id,
            snippet,
        } => {
            save_definition(roots, scope.into(), original_id, snippet)?;
            (None, None)
        }
        SnippetMutationDto::Delete { scope, id } => {
            delete_definition(roots, scope.into(), id)?;
            (None, None)
        }
        SnippetMutationDto::Copy {
            from_scope,
            id,
            to_scope,
            new_id,
            title,
        } => {
            copy_definition(roots, from_scope.into(), id, to_scope.into(), new_id, title)?;
            (None, None)
        }
        SnippetMutationDto::Import {
            source,
            scope,
            replace,
        } => {
            let count = import_definitions(roots, &source, scope.into(), replace)?;
            (Some(count), None)
        }
        SnippetMutationDto::Export {
            scope,
            ids,
            destination: target,
        } => {
            let count = export_definitions(roots, scope.into(), ids, &target)?;
            (Some(count), Some(target))
        }
    };

    Ok(SnippetMutationResultDto {
        list: open_list(
            roots,
            &SnippetListParamsDto {
                include_disabled: true,
                include_shadowed: true,
                ..SnippetListParamsDto::default()
            },
        )?,
        transferred,
        destination,
    })
}

fn save_definition(
    roots: &SnippetRoots,
    scope: SnippetScope,
    original_id: Option<String>,
    snippet: SnippetDto,
) -> Result<(), BridgeError> {
    let path = scope_path(roots, scope)?;
    let mut loaded = load_scope_file(&path).map_err(input_error)?;
    let snippet = lilyproject::snippet::Snippet::try_from(snippet).map_err(input_error)?;
    if let Some(original_id) = original_id {
        let original_id = SnippetId::new(original_id).map_err(input_error)?;
        loaded
            .file
            .update(scope, &original_id, snippet)
            .map_err(input_error)?;
    } else {
        loaded.file.create(scope, snippet).map_err(input_error)?;
    }
    save_scope_file(&path, &loaded.file).map_err(input_error)
}

fn delete_definition(
    roots: &SnippetRoots,
    scope: SnippetScope,
    id: String,
) -> Result<(), BridgeError> {
    let path = scope_path(roots, scope)?;
    let mut loaded = load_scope_file(&path).map_err(input_error)?;
    loaded
        .file
        .delete(scope, &SnippetId::new(id).map_err(input_error)?)
        .map_err(input_error)?;
    save_scope_file(&path, &loaded.file).map_err(input_error)
}

fn copy_definition(
    roots: &SnippetRoots,
    from_scope: SnippetScope,
    id: String,
    to_scope: SnippetScope,
    new_id: Option<String>,
    title: Option<String>,
) -> Result<(), BridgeError> {
    let registry = open_registry(roots)?.registry;
    let id = SnippetId::new(id).map_err(input_error)?;
    let source = registry
        .definitions()
        .iter()
        .find(|definition| definition.scope == from_scope && definition.snippet.id == id)
        .ok_or_else(|| BridgeError::invalid_request(format!("no `{id}` in {from_scope:?}")))?;
    let mut copied = source.snippet.clone();
    if let Some(new_id) = new_id {
        copied.id = SnippetId::new(new_id).map_err(input_error)?;
    }
    if let Some(title) = title {
        copied.title = title;
    }
    let path = scope_path(roots, to_scope)?;
    let mut target = load_scope_file(&path).map_err(input_error)?;
    target.file.create(to_scope, copied).map_err(input_error)?;
    save_scope_file(&path, &target.file).map_err(input_error)
}

fn import_definitions(
    roots: &SnippetRoots,
    source: &str,
    scope: SnippetScope,
    replace: bool,
) -> Result<usize, BridgeError> {
    let source = VfsPath::new(source)
        .map_err(|error| BridgeError::invalid_request(format!("invalid import path: {error}")))?;
    let text = std::fs::read_to_string(source.as_std_path()).map_err(|error| {
        BridgeError::invalid_request(format!("cannot read import file {source}: {error}"))
    })?;
    let incoming = SnippetFile::parse(&text).map_err(input_error)?;
    let path = scope_path(roots, scope)?;
    let mut target = load_scope_file(&path).map_err(input_error)?;
    let count = target
        .file
        .import(scope, &incoming, replace)
        .map_err(input_error)?;
    save_scope_file(&path, &target.file).map_err(input_error)?;
    Ok(count)
}

fn export_definitions(
    roots: &SnippetRoots,
    scope: SnippetScope,
    ids: Vec<String>,
    destination: &str,
) -> Result<usize, BridgeError> {
    let source = load_scope_file(&scope_path(roots, scope)?).map_err(input_error)?;
    let ids: BTreeSet<_> = ids
        .into_iter()
        .map(SnippetId::new)
        .collect::<Result<_, _>>()
        .map_err(input_error)?;
    let exported = source.file.export(&ids);
    if !ids.is_empty() && exported.snippets.len() != ids.len() {
        return Err(BridgeError::invalid_request(
            "one or more selected snippet ids do not exist in that scope",
        ));
    }
    let path = VfsPath::new(destination)
        .map_err(|error| BridgeError::invalid_request(format!("invalid export path: {error}")))?;
    save_scope_file(&path, &exported).map_err(input_error)?;
    Ok(exported.snippets.len())
}

fn load(roots: &SnippetRoots, scope: SnippetScope) -> Result<LoadedSnippetFile, BridgeError> {
    match scope_path_optional(roots, scope)? {
        Some(path) => read_scope_file(&path).map_err(input_error),
        None => Ok(LoadedSnippetFile {
            file: SnippetFile::default(),
            recovered_from: None,
            recovery_problem: None,
        }),
    }
}

fn scope_path(roots: &SnippetRoots, scope: SnippetScope) -> Result<VfsPath, BridgeError> {
    scope_path_optional(roots, scope)?.ok_or_else(|| {
        BridgeError::invalid_request(format!(
            "no project is open, so the {scope:?} snippet scope is unavailable"
        ))
    })
}

fn scope_path_optional(
    roots: &SnippetRoots,
    scope: SnippetScope,
) -> Result<Option<VfsPath>, BridgeError> {
    match scope {
        SnippetScope::Builtin => Err(BridgeError::invalid_request(
            "builtin snippets are read-only; copy one to an editable scope",
        )),
        SnippetScope::User => Ok(Some(roots.user.clone())),
        SnippetScope::Workspace => roots
            .project
            .as_ref()
            .map(|root| root.join(".lilyforge/workspace-snippets.json"))
            .transpose()
            .map_err(|error| {
                BridgeError::internal(format!("invalid workspace snippet path: {error}"))
            }),
        SnippetScope::Project => roots
            .project
            .as_ref()
            .map(|root| root.join(".lilyforge/snippets.json"))
            .transpose()
            .map_err(|error| {
                BridgeError::internal(format!("invalid project snippet path: {error}"))
            }),
    }
}

fn invalid_result(error: &SnippetError) -> SnippetValidateResultDto {
    SnippetValidateResultDto {
        valid: false,
        problems: problems(error),
        preview: None,
    }
}

fn problems(error: &SnippetError) -> Vec<SnippetProblemDto> {
    match error {
        SnippetError::InvalidDocument { problems, .. } => problems
            .iter()
            .map(|problem| SnippetProblemDto {
                snippet_id: problem.snippet_id.clone(),
                field: problem.field.clone(),
                offset: problem.offset,
                message: problem.message.clone(),
            })
            .collect(),
        _ => vec![SnippetProblemDto {
            snippet_id: None,
            field: "id".to_owned(),
            offset: None,
            message: error.to_string(),
        }],
    }
}

fn input_error(error: SnippetError) -> BridgeError {
    let SnippetError::InvalidDocument { problems, .. } = error else {
        return BridgeError::invalid_request(error.to_string());
    };
    let detail = problems
        .into_iter()
        .map(|problem| {
            problem.offset.map_or_else(
                || format!("{}: {}", problem.field, problem.message),
                |offset| format!("{} at byte {offset}: {}", problem.field, problem.message),
            )
        })
        .collect::<Vec<_>>()
        .join("; ");
    BridgeError::invalid_request(detail)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use lilyproject::snippet::{
        Snippet, SnippetMode, MAX_SNIPPETS_PER_FILE, SNIPPET_SCHEMA_VERSION,
    };

    use super::*;
    use crate::bus::EventBus;
    use crate::envelope::Request;
    use crate::handlers::{register_shell_handlers, ShellDirs};

    fn harness() -> (tempfile::TempDir, Dispatcher, Arc<ShellState>) {
        let directory = tempfile::tempdir().unwrap();
        let root = VfsPath::new(
            camino::Utf8PathBuf::from_path_buf(directory.path().to_path_buf()).unwrap(),
        )
        .unwrap();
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
        register_snippet_handlers(&mut dispatcher, &state);
        (directory, dispatcher, state)
    }

    async fn request(dispatcher: &Dispatcher, method: &str, params: Value) -> Value {
        dispatcher
            .dispatch(Request::new(method, params))
            .await
            .outcome
            .into_std()
            .unwrap()
    }

    /// The budget: snippet search and open under 100 ms for 10,000 snippets — the most one scope
    /// file may hold. Measured through the bridge, so it includes reading and validating the file,
    /// resolving the scopes and serialising the result: what a keystroke in the Manager waits for.
    #[tokio::test]
    async fn ten_thousand_snippets_open_and_search_inside_the_prompts_budget() {
        let (_directory, dispatcher, state) = harness();
        let file = SnippetFile {
            schema_version: SNIPPET_SCHEMA_VERSION,
            snippets: (0..MAX_SNIPPETS_PER_FILE)
                .map(|index| Snippet {
                    id: SnippetId::new(format!("user-{index:05}")).unwrap(),
                    title: format!("Phrase {index}"),
                    description: format!("A measured phrase for part {}", index % 40),
                    tags: BTreeSet::from([format!("part-{}", index % 40)]),
                    body: "${1:c4} ${2:d4} $0".to_owned(),
                    modes: BTreeSet::from([SnippetMode::Music]),
                    lilypond_version: None,
                    enabled: true,
                    quick_insert: BTreeSet::new(),
                    follow_up: None,
                })
                .collect(),
        };
        std::fs::create_dir_all(state.dirs.config_dir.as_std_path()).unwrap();
        std::fs::write(
            state
                .dirs
                .config_dir
                .join("snippets.json")
                .unwrap()
                .as_std_path(),
            file.to_portable_json().unwrap(),
        )
        .unwrap();

        // `LILYFORGE_TIMING_BUDGET_SCALE` multiplies the budget on a machine known to be slow; CI sets
        // it for its slower runners. Unset, the shipped bound applies.
        let scale = std::env::var("LILYFORGE_TIMING_BUDGET_SCALE")
            .ok()
            .and_then(|value| value.parse::<u32>().ok())
            .unwrap_or(1);
        let budget = (if cfg!(debug_assertions) { 1_000 } else { 100 }) * u128::from(scale);
        for (params, expected) in [
            (serde_json::json!({}), None),
            (
                serde_json::json!({ "text": "phrase 9999", "include-shadowed": true }),
                Some(1),
            ),
            (serde_json::json!({ "tag": "part-7" }), Some(250)),
        ] {
            let started = std::time::Instant::now();
            let value = request(&dispatcher, "snippets/list", params.clone()).await;
            let elapsed = started.elapsed();
            let result: SnippetListResultDto = serde_json::from_value(value).unwrap();
            if let Some(expected) = expected {
                assert_eq!(result.snippets.len(), expected, "{params}");
            } else {
                assert!(result.snippets.len() > MAX_SNIPPETS_PER_FILE);
            }
            assert!(
                elapsed.as_millis() < budget,
                "{params} took {elapsed:?}, over {budget} ms"
            );
        }
    }

    #[tokio::test]
    async fn list_exposes_builtin_groups_from_rust_owned_data() {
        let (_directory, dispatcher, _state) = harness();
        let value = request(&dispatcher, "snippets/list", serde_json::json!({})).await;
        let result: SnippetListResultDto = serde_json::from_value(value).unwrap();
        assert!(result.snippets.len() >= 21);
        assert!(result.snippets.iter().any(|definition| {
            definition
                .snippet
                .quick_insert
                .contains(&crate::dto::snippet::QuickInsertGroupDto::LayoutOverrides)
        }));
    }

    #[tokio::test]
    async fn validate_reports_placeholder_offset_and_preview_order() {
        let (_directory, dispatcher, _state) = harness();
        let invalid = serde_json::json!({
            "snippet": {
                "id": "mine", "title": "Mine", "description": "Mine",
                "tags": [], "body": "${name}", "modes": ["music"],
                "lilypond-version": null, "enabled": true, "quick-insert": [],
                "follow-up": null
            }
        });
        let value = request(&dispatcher, "snippets/validate", invalid).await;
        let result: SnippetValidateResultDto = serde_json::from_value(value).unwrap();
        assert!(!result.valid);
        assert_eq!(result.problems[0].offset, Some(0));

        let valid = serde_json::json!({
            "snippet": {
                "id": "mine", "title": "Mine", "description": "Mine",
                "tags": [], "body": "${2:b} ${1:a} $0", "modes": ["music"],
                "lilypond-version": null, "enabled": true, "quick-insert": [],
                "follow-up": null
            }
        });
        let value = request(&dispatcher, "snippets/validate", valid).await;
        let result: SnippetValidateResultDto = serde_json::from_value(value).unwrap();
        assert!(result.valid);
        assert_eq!(
            result
                .preview
                .unwrap()
                .tabstops
                .iter()
                .map(|tabstop| tabstop.index)
                .collect::<Vec<_>>(),
            vec![1, 2, 0]
        );
    }

    #[tokio::test]
    async fn mutate_render_and_corrupt_scope_recovery_work_through_the_dispatcher() {
        let (directory, dispatcher, _state) = harness();
        let saved = request(
            &dispatcher,
            "snippets/mutate",
            serde_json::json!({
                "action": "save",
                "scope": "user",
                "original_id": null,
                "snippet": {
                    "id": "mine", "title": "Mine", "description": "Mine",
                    "tags": ["test"], "body": "${1:c4} $1$0", "modes": ["music"],
                    "lilypond-version": null, "enabled": true,
                    "quick-insert": ["structure"], "follow-up": null
                }
            }),
        )
        .await;
        let saved: SnippetMutationResultDto = serde_json::from_value(saved).unwrap();
        assert!(saved
            .list
            .snippets
            .iter()
            .any(|definition| definition.snippet.id == "mine"));

        let rendered = request(
            &dispatcher,
            "snippets/render",
            serde_json::json!({ "id": "mine", "values": { "1": "d8" } }),
        )
        .await;
        let rendered: SnippetRenderResultDto = serde_json::from_value(rendered).unwrap();
        assert_eq!(rendered.text, "d8 d8");
        assert_eq!(rendered.scope, SnippetScopeDto::User);

        let path = directory.path().join("config/snippets.json");
        std::fs::write(&path, "{ broken").unwrap();
        let value = request(&dispatcher, "snippets/list", serde_json::json!({})).await;
        let recovered: SnippetListResultDto = serde_json::from_value(value).unwrap();
        assert_eq!(recovered.recoveries.len(), 1);
        assert_eq!(recovered.recoveries[0].scope, SnippetScopeDto::User);
        assert!(!path.exists());
        assert!(std::path::Path::new(&recovered.recoveries[0].preserved).exists());
    }
}
