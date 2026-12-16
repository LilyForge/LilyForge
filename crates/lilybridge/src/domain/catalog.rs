// SPDX-License-Identifier: MIT OR Apache-2.0

//! `catalog/*` — the version-matched builtin database, askable.
//!
//! # Which version answers
//!
//! The catalogue is only useful if it describes the LilyPond the user is actually building with.
//! Every request therefore resolves a version in this order: the `version` parameter if it names
//! one, else the active toolchain's version, else the newest database this build embeds. The
//! answer always states which release it describes and whether that is the one that was asked for
//! (`exact_version`), so an approximation is visible rather than silent — the same discipline
//! [`lilyparse::builtins::BuiltinDb::for_version`] already applies internally.

use std::sync::Arc;

use lilycore::cancel::CancellationToken;
use lilyparse::builtins::catalog::{self, CatalogKind, CatalogQuery};
use lilyparse::builtins::{BuiltinDb, BuiltinDbVersion};
use serde_json::Value;

use crate::dispatch::{Dispatcher, HandlerResult};
use crate::dto::catalog::{
    CatalogEntryDto, CatalogEntryParamsDto, CatalogEntryResultDto, CatalogSearchParamsDto,
    CatalogSearchResultDto, ContextDetailDto, InterfaceDetailDto, PropertyDetailDto,
};
use crate::envelope::BridgeError;
use crate::handlers::{ensure_toolchain_registry, to_value, ShellState};

/// Register every `catalog/*` method.
pub fn register_catalog_handlers(dispatcher: &mut Dispatcher, state: &Arc<ShellState>) {
    macro_rules! route {
        ($method:literal, $handler:path) => {{
            let state = Arc::clone(state);
            dispatcher.register($method, move |params, token| {
                let state = Arc::clone(&state);
                async move { $handler(state, params, token).await }
            });
        }};
    }

    route!("catalog/search", handle_search);
    route!("catalog/entry", handle_entry);
}

/// `catalog/search`: ranked search across grobs, interfaces, contexts and properties.
async fn handle_search(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> HandlerResult {
    let params: CatalogSearchParamsDto = if params.is_null() {
        CatalogSearchParamsDto::default()
    } else {
        serde_json::from_value(params)
            .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?
    };

    let (db, exact) = resolve_db(&state, params.version.as_deref(), token).await?;
    let query = CatalogQuery {
        text: params.text.clone(),
        kind: params.kind.map(CatalogKind::from),
        grob: params.grob.clone(),
        limit: None,
    };

    // Searched unbounded, then truncated here, so `total` is the honest number of matches rather
    // than `min(matches, limit)` — a panel showing "50 of 812" needs the 812.
    let answer = catalog::search(db, &query);
    let total = answer.value.len();
    let entries = answer
        .value
        .iter()
        .take(params.limit.unwrap_or(usize::MAX))
        .map(CatalogEntryDto::from)
        .collect();

    to_value(&CatalogSearchResultDto {
        version: answer.version.to_string(),
        exact_version: exact,
        entries,
        total,
    })
}

/// `catalog/entry`: everything known about one named grob, property, interface or context.
async fn handle_entry(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> HandlerResult {
    let params: CatalogEntryParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;

    let (db, exact) = resolve_db(&state, params.version.as_deref(), token).await?;
    let mut result = CatalogEntryResultDto {
        version: db.version().to_string(),
        exact_version: exact,
        ..CatalogEntryResultDto::default()
    };

    match CatalogKind::from(params.kind) {
        CatalogKind::Grob => {
            if let Some(answer) = catalog::grob(db, &params.name) {
                let accepts = catalog::properties_of(db, &params.name)
                    .map(|answer| answer.value)
                    .unwrap_or_default();
                result.grob = Some(crate::dto::catalog::grob_detail(&answer.value, accepts));
            }
        }
        CatalogKind::Property => {
            result.property = catalog::property(db, &params.name)
                .map(|answer| PropertyDetailDto::from(&answer.value));
        }
        CatalogKind::Interface => {
            result.interface = catalog::interface(db, &params.name)
                .map(|answer| InterfaceDetailDto::from(&answer.value));
        }
        CatalogKind::Context => {
            result.context = catalog::context(db, &params.name)
                .map(|answer| ContextDetailDto::from(&answer.value));
        }
    }

    to_value(&result)
}

/// The database to answer from, and whether it is the release that was asked for.
///
/// `BuiltinDb::for_version` never returns nothing for a version this build could plausibly be
/// asked about — it falls back to the nearest not-newer release, and failing that the oldest — so
/// the only `None` here is an empty embedded set, which this crate never ships.
async fn resolve_db(
    state: &Arc<ShellState>,
    requested: Option<&str>,
    token: CancellationToken,
) -> Result<(&'static BuiltinDb, bool), BridgeError> {
    let wanted = match requested {
        Some(text) => BuiltinDbVersion::parse(text).ok_or_else(|| {
            BridgeError::invalid_request(format!(
                "`{text}` is not a LilyPond version; expected `2.26.0`"
            ))
        })?,
        None => active_version(state, token).await,
    };

    let db = BuiltinDb::for_version(wanted).ok_or_else(|| {
        BridgeError::internal("this build embeds no builtin database to answer from")
    })?;
    Ok((db, db.version() == wanted))
}

/// The active toolchain's version, or the newest release this build embeds when there is no
/// toolchain at all.
///
/// Editor-only mode is a supported state — open, edit, save and recovery stay usable with no valid
/// toolchain — and a catalogue that refused to answer without a LilyPond would make the property
/// fields it feeds stop completing exactly when a user is least able to fix it.
pub(crate) async fn active_version(
    state: &Arc<ShellState>,
    token: CancellationToken,
) -> BuiltinDbVersion {
    active_toolchain_version(state, token)
        .await
        .unwrap_or_else(newest_embedded)
}

/// The active toolchain's version, or `None` when there is no toolchain — for a caller that must
/// report whether the version came from an installation or from the newest embedded release
/// (`transform/*`, through `lilyparse::transform::select_database`).
pub(crate) async fn active_toolchain_version(
    state: &Arc<ShellState>,
    token: CancellationToken,
) -> Option<BuiltinDbVersion> {
    if ensure_toolchain_registry(state, token).await.is_err() {
        return None;
    }
    let cache = state.cache.lock().await;
    cache
        .toolchains
        .as_ref()
        .and_then(lilytool::ToolchainRegistry::default)
        .map(|toolchain| {
            let version = toolchain.version();
            BuiltinDbVersion::new(version.major, version.minor, version.patch)
        })
}

/// The newest release this build embeds.
///
/// Asked for as a deliberately impossible-to-exceed version rather than hard-coded, so adding a
/// database to `lilyparse` changes this answer without changing this line — `for_version` returns
/// the newest that is not newer than what was asked for.
fn newest_embedded() -> BuiltinDbVersion {
    BuiltinDb::for_version(BuiltinDbVersion::new(u16::MAX, u16::MAX, u16::MAX))
        .map_or_else(|| BuiltinDbVersion::new(2, 26, 0), BuiltinDb::version)
}
