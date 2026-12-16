// SPDX-License-Identifier: MIT OR Apache-2.0

//! `artifact/*` — build outputs as first-class objects.
//!
//! Backed by this session's build history, never by a directory scan — see
//! [`crate::dto::artifact`]'s module documentation for why. That has one honest consequence worth
//! stating: an artifact this session did not build is not listed, because nothing knows which
//! target, profile or LilyPond produced it. Building the target lists it.

use std::collections::HashSet;
use std::sync::Arc;

use lilycore::cancel::CancellationToken;
use serde_json::Value;

use crate::dispatch::{Dispatcher, HandlerResult};
use crate::dto::artifact::{
    ArtifactCleanParamsDto, ArtifactCleanResultDto, ArtifactListDto, ArtifactListParamsDto,
    ArtifactRecordDto, ArtifactStateDto,
};
use crate::envelope::BridgeError;
use crate::handlers::{to_value, ShellState};

/// Register every `artifact/*` method.
pub fn register_artifact_handlers(dispatcher: &mut Dispatcher, state: &Arc<ShellState>) {
    macro_rules! route {
        ($method:literal, $handler:path) => {{
            let state = Arc::clone(state);
            dispatcher.register($method, move |params, token| {
                let state = Arc::clone(&state);
                async move { $handler(state, params, token).await }
            });
        }};
    }

    route!("artifact/list", handle_list);
    route!("artifact/clean", handle_clean);
}

/// `artifact/list`: every artifact this session's builds produced, with provenance.
async fn handle_list(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: ArtifactListParamsDto = if params.is_null() {
        ArtifactListParamsDto::default()
    } else {
        serde_json::from_value(params)
            .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?
    };

    let mut records = records(&state);

    // "Current" means "produced by this target's most recent build". History is newest first, so
    // the first build seen for a target is that one and every later occurrence is superseded.
    let mut seen_targets: HashSet<String> = HashSet::new();
    let mut current_build: HashSet<String> = HashSet::new();
    for record in &records {
        if seen_targets.insert(record.target_id.clone()) {
            current_build.insert(record.build_id.clone());
        }
    }
    for record in &mut records {
        record.state = if !current_build.contains(&record.build_id) {
            ArtifactStateDto::Superseded
        } else if record.state == ArtifactStateDto::Missing {
            ArtifactStateDto::Missing
        } else {
            ArtifactStateDto::Current
        };
    }

    records.retain(|record| {
        params
            .target_id
            .as_ref()
            .is_none_or(|wanted| &record.target_id == wanted)
            && params
                .format
                .as_ref()
                .is_none_or(|wanted| &record.format == wanted)
            && (params.include_superseded || record.state != ArtifactStateDto::Superseded)
    });

    let total = records.len();
    if let Some(limit) = params.limit {
        records.truncate(limit);
    }

    let output_dir = {
        let cache = state.cache.lock().await;
        cache
            .live
            .as_ref()
            .map(|live| live.project.output_dir().to_string())
    };

    to_value(&ArtifactListDto {
        artifacts: records,
        total,
        output_dir,
    })
}

/// `artifact/clean`: remove derived output, previewing first.
///
/// # What it will and will not delete
///
/// Only files this session's own builds recorded as artifacts, and only ones inside the open
/// project's output directory. That is two independent guards, and both are deliberate: the first
/// means a file LilyForge never produced is never removed, and the second means a build whose
/// profile wrote somewhere unexpected still cannot make a clean reach outside the directory the
/// project declares as its own.
///
/// `apply` defaults to `false`, so the first call is a preview and a confirmation dialog has
/// something concrete to name.
async fn handle_clean(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: ArtifactCleanParamsDto = if params.is_null() {
        ArtifactCleanParamsDto::default()
    } else {
        serde_json::from_value(params)
            .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?
    };

    let output_dir = {
        let cache = state.cache.lock().await;
        cache.live.as_ref().map(|live| live.project.output_dir())
    };
    let Some(output_dir) = output_dir else {
        return Err(BridgeError::invalid_request(
            "no project is open, so there is no output directory to clean",
        ));
    };

    let handles: Vec<(String, String)> = records(&state)
        .into_iter()
        .filter(|record| {
            params
                .target_id
                .as_ref()
                .is_none_or(|wanted| &record.target_id == wanted)
        })
        .map(|record| (record.id, record.name))
        .collect();

    let mut removed = Vec::new();
    let mut bytes = 0;
    for (handle, name) in handles {
        let Some(path) = state.artifact_path(&handle) else {
            continue;
        };
        if !path.starts_with(&output_dir) {
            continue;
        }
        let Ok(metadata) = std::fs::metadata(path.as_std_path()) else {
            continue;
        };
        bytes += metadata.len();
        if params.apply {
            if let Err(error) = std::fs::remove_file(path.as_std_path()) {
                tracing::warn!(%path, %error, "cannot remove an artifact");
                bytes -= metadata.len();
                continue;
            }
        }
        removed.push(name);
    }
    removed.sort_unstable();
    removed.dedup();

    to_value(&ArtifactCleanResultDto {
        applied: params.apply,
        removed,
        bytes,
        output_dir: Some(output_dir.to_string()),
    })
}

/// Every artifact this session's build history recorded, newest build first.
///
/// `state` is set to [`ArtifactStateDto::Missing`] for a file that is no longer on disk; the
/// current/superseded distinction is applied by the caller, which knows the whole list.
fn records(state: &Arc<ShellState>) -> Vec<ArtifactRecordDto> {
    state
        .build_history()
        .iter()
        .flat_map(|entry| {
            entry.outcome.artifacts.iter().map(move |artifact| {
                let path = state.artifact_path(&artifact.id);
                let exists = path
                    .as_ref()
                    .is_some_and(|path| std::fs::metadata(path.as_std_path()).is_ok());
                ArtifactRecordDto {
                    id: artifact.id.clone(),
                    name: path
                        .as_ref()
                        .and_then(|path| path.as_utf8_path().file_name())
                        .unwrap_or(artifact.id.as_str())
                        .to_owned(),
                    kind: artifact.kind,
                    format: artifact.format.clone(),
                    size: artifact.size,
                    state: if exists {
                        ArtifactStateDto::Current
                    } else {
                        ArtifactStateDto::Missing
                    },
                    build_id: entry.id.clone(),
                    built_at_unix_ms: entry.started_at,
                    status: entry.outcome.status.clone(),
                    target_id: entry.target_id.clone(),
                    entry_name: entry.entry_name.clone(),
                    profile: entry.profile.clone(),
                    role: entry.role.clone(),
                    toolchain_version: entry.toolchain.version.clone(),
                    toolchain_binary: entry.toolchain.binary.clone(),
                    diagnostic_count: entry.outcome.diagnostics.len(),
                }
            })
        })
        .collect()
}
