// SPDX-License-Identifier: MIT OR Apache-2.0

//! `target/*` — listing, resolving and building the things a user actually asks for.
//!
//! Thin over [`lilyproject::target`]. The one operation with real logic here is
//! `handle_build_many`, which drives the existing scheduler for a set of targets with the
//! concurrency the scheduler already bounds, rather than introducing a second scheduler for
//! "build all".

use std::sync::Arc;

use lilycore::cancel::CancellationToken;
use lilyproject::target::{self, BuildTargetId};
use serde_json::Value;

use crate::dispatch::{Dispatcher, HandlerResult};
use crate::dto::target::{
    AcceptedTargetDto, BuildTargetDto, BuildTargetsParamsDto, BuildTargetsResultDto,
    RefusedTargetDto, ResolveTargetParamsDto, ResolveTargetResultDto, TargetListDto,
};
use crate::envelope::BridgeError;
use crate::handlers::{to_value, ShellState};

/// Register every `target/*` method.
pub fn register_target_handlers(dispatcher: &mut Dispatcher, state: &Arc<ShellState>) {
    macro_rules! route {
        ($method:literal, $handler:path) => {{
            let state = Arc::clone(state);
            dispatcher.register($method, move |params, token| {
                let state = Arc::clone(&state);
                async move { $handler(state, params, token).await }
            });
        }};
    }

    route!("target/list", handle_list);
    route!("target/resolve", handle_resolve);
    route!("target/build-many", handle_build_many);
}

/// `target/list`: every target, every profile the project offers, and the defaults.
///
/// With no project open this answers an empty list rather than an error: "there is nothing to
/// build yet" is a true answer to the question, and the target selector renders it as an empty
/// state.
async fn handle_list(
    state: Arc<ShellState>,
    _params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let cache = state.cache.lock().await;
    let Some(live) = &cache.live else {
        return to_value(&TargetListDto::default());
    };
    let project = &live.project;

    to_value(&TargetListDto {
        targets: target::targets(project)
            .iter()
            .map(BuildTargetDto::from)
            .collect(),
        profiles: target::available_profiles(project),
        default_profile: target::default_profile(project),
        default_target: target::default_target(project).map(|target| target.id.key()),
        root: project.root().to_string(),
    })
}

/// `target/resolve`: turn a persisted target id, or an (entry, profile) pair, back into a live
/// target.
async fn handle_resolve(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: ResolveTargetParamsDto = if params.is_null() {
        ResolveTargetParamsDto::default()
    } else {
        serde_json::from_value(params)
            .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?
    };

    let cache = state.cache.lock().await;
    let Some(live) = &cache.live else {
        return to_value(&ResolveTargetResultDto::default());
    };
    let project = &live.project;

    let resolved = match (&params.id, &params.entry) {
        (Some(id), _) => BuildTargetId::parse_key(project.root().clone(), id)
            .and_then(|id| target::resolve(project, &id)),
        (None, Some(entry)) => {
            let profile = params
                .profile
                .clone()
                .unwrap_or_else(|| target::default_profile(project));
            target::target_for(project, entry, &profile)
        }
        (None, None) => target::default_target(project),
    };

    to_value(&ResolveTargetResultDto {
        target: resolved.as_ref().map(BuildTargetDto::from),
    })
}

/// `target/build-many`: build a selected set of targets, or every available one.
///
/// # Bounded concurrency without a second scheduler
///
/// Every target is enqueued through the same `build/run` path a single build takes, so
/// `lilybuild::scheduler` applies its own concurrency bound, coalescing and cancellation to all of
/// them exactly as it does to one. This handler's only job is to expand a set of target ids into
/// that many requests and to report which ones it could not expand — it never runs a build itself,
/// which is what keeps "build all" from being a parallel implementation of building.
///
/// A target that cannot be built is **refused with its reason**, not skipped: a project with four
/// parts and one broken include builds three and explains the fourth.
async fn handle_build_many(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> HandlerResult {
    let params: BuildTargetsParamsDto = if params.is_null() {
        BuildTargetsParamsDto::default()
    } else {
        serde_json::from_value(params)
            .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?
    };

    let wanted = {
        let cache = state.cache.lock().await;
        let Some(live) = &cache.live else {
            return Err(BridgeError::invalid_request("no project is open"));
        };
        let project = &live.project;

        if params.ids.is_empty() {
            target::targets(project)
        } else {
            let root = project.root().clone();
            params
                .ids
                .iter()
                .filter_map(|id| {
                    BuildTargetId::parse_key(root.clone(), id)
                        .and_then(|id| target::resolve(project, &id))
                })
                .collect()
        }
    };

    let mut result = BuildTargetsResultDto::default();
    for wanted_target in wanted {
        let id = wanted_target.id.key();
        if !wanted_target.is_available() {
            result.refused.push(RefusedTargetDto {
                target_id: id,
                reason: wanted_target
                    .unavailable
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("; "),
            });
            continue;
        }

        let request = serde_json::json!({
            "entry": wanted_target.id.entry().as_str(),
            "profile": wanted_target.id.profile(),
            "target": id,
            "trust": params.trust,
            "toolchain": params.toolchain,
        });
        match crate::handlers::run_build(Arc::clone(&state), request, token.clone()).await {
            Ok(accepted) => result.accepted.push(AcceptedTargetDto {
                target_id: id,
                id: accepted,
            }),
            Err(error) => result.refused.push(RefusedTargetDto {
                target_id: id,
                reason: error.message.clone(),
            }),
        }
    }

    to_value(&result)
}

/// Every target id in the open project, for a caller that needs to validate one.
///
/// # Errors
///
/// Never fails; answers an empty list when no project is open.
pub async fn target_ids(state: &Arc<ShellState>) -> Vec<String> {
    let cache = state.cache.lock().await;
    cache.live.as_ref().map_or_else(Vec::new, |live| {
        target::targets(&live.project)
            .iter()
            .map(|target| target.id.key())
            .collect()
    })
}
