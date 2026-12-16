// SPDX-License-Identifier: MIT OR Apache-2.0

//! `platform/*` — resolving what a native action may act on, and performing the one action that is
//! a file copy rather than an operating-system call.
//!
//! # The division of labour
//!
//! Reveal, open-with-default-application and print are **operating-system calls**, so they belong
//! to the application's own Tauri command layer where the capability grant lives. This module
//! supplies the one thing that layer must not get from the webview: the *path*. A client names a
//! [`PlatformTargetDto`], `platform/resolve` validates it against state this crate already owns,
//! and the native side acts on what comes back.
//!
//! Export is different: it is a file copy, with no operating-system call at all beyond `write`, so
//! it is performed here. That keeps the copy inside the layer that knows what an artifact is and
//! guarantees it can never touch the build cache — it reads a resolved artifact and writes
//! somewhere the user picked, and nothing else.
//!
//! # What may be named
//!
//! An artifact this session built, a file inside the open project, the project's output directory,
//! or the project root. Everything else is refused. A project-relative path that escapes the root
//! — `../../.ssh/id_rsa` — is refused by [`VfsPath::join`]'s own normalisation before it is ever
//! compared, and then again by the containment check, because one guard on a path is one fewer
//! than this deserves.

use std::sync::Arc;

use lilycore::cancel::CancellationToken;
use lilycore::vfs::{FileKind, FileSystem, OsFileSystem, VfsPath};
use serde_json::Value;

use crate::containment::{is_inside, writable_destination};
use crate::dispatch::{Dispatcher, HandlerResult};
use crate::dto::platform::{
    ExportResultDto, PlatformCapabilitiesDto, PlatformTargetDto, PlatformTargetParamsDto,
    ResolvedPathDto,
};
use crate::envelope::BridgeError;
use crate::handlers::{to_value, ShellState};

/// Register every `platform/*` method.
pub fn register_platform_handlers(dispatcher: &mut Dispatcher, state: &Arc<ShellState>) {
    macro_rules! route {
        ($method:literal, $handler:path) => {{
            let state = Arc::clone(state);
            dispatcher.register($method, move |params, token| {
                let state = Arc::clone(&state);
                async move { $handler(state, params, token).await }
            });
        }};
    }

    route!("platform/capabilities", handle_capabilities);
    route!("platform/resolve", handle_resolve);
    route!("platform/export", handle_export);
}

/// `platform/capabilities`: which native actions this build can perform.
///
/// # Why the bridge answers a question about the *application's* capability grants
///
/// The grants live in `apps/lilyforge/src-tauri/capabilities/default.json`, which this crate never
/// sees. What it can state is which actions the domain layer supports at all — and the application
/// tells it, once, at start-up, through [`ShellState::set_platform_capabilities`]. A transport with
/// no native side (the CLI, the WebSocket server, a test) therefore reports everything unavailable,
/// which is exactly true for it: those processes have no file manager to reveal into.
#[allow(clippy::unused_async)]
async fn handle_capabilities(
    state: Arc<ShellState>,
    _params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    to_value(&state.platform_capabilities())
}

/// `platform/resolve`: turn a named target into a validated absolute path.
async fn handle_resolve(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: PlatformTargetParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;
    let path = resolve(&state, &params.target).await?;
    to_value(&describe(&path))
}

/// `platform/export`: copy one resolved file to a destination the user chose.
///
/// Never mutates the build cache: the source is opened read-only and the destination is somewhere
/// the user picked in a native save dialog a moment ago.
async fn handle_export(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: PlatformTargetParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;
    let destination = params.destination.clone().ok_or_else(|| {
        BridgeError::invalid_request("`destination` is required; it is the path the user chose")
    })?;
    let destination = VfsPath::new(&destination).map_err(|error| {
        BridgeError::invalid_request(format!("`{destination}` is not a usable path: {error}"))
    })?;

    writable_destination(&state, &destination).await?;

    let source = resolve(&state, &params.target).await?;
    if OsFileSystem
        .metadata(&source)
        .is_ok_and(|metadata| metadata.kind == FileKind::Directory)
    {
        return Err(BridgeError::invalid_request(
            "that is a directory; export copies one file at a time",
        ));
    }

    let bytes = tokio::task::spawn_blocking({
        let source = source.clone();
        let destination = destination.clone();
        move || copy(&source, &destination)
    })
    .await
    .map_err(|error| BridgeError::internal(format!("export panicked: {error}")))??;

    to_value(&ExportResultDto {
        destination: destination.to_string(),
        bytes,
    })
}

/// Copy `source` to `destination`, creating the destination's parent directory.
///
/// **Blocks.** Distinguishes the failures that matter — a missing source and a permission failure
/// are different answers — rather than reporting one opaque I/O error.
fn copy(source: &VfsPath, destination: &VfsPath) -> Result<u64, BridgeError> {
    if !OsFileSystem.exists(source) {
        return Err(BridgeError::invalid_request(format!(
            "{source} is no longer there; rebuild the target to produce it again"
        )));
    }
    if let Some(parent) = destination.parent() {
        std::fs::create_dir_all(parent.as_std_path()).map_err(|error| {
            BridgeError::invalid_request(format!("cannot create {parent}: {error}"))
        })?;
    }
    std::fs::copy(source.as_std_path(), destination.as_std_path()).map_err(|error| {
        BridgeError::invalid_request(format!("cannot write {destination}: {error}"))
    })
}

/// Validate one target and produce its absolute path.
///
/// Public because `apps/lilyforge/src-tauri`'s own `reveal_path`/`open_external` commands need it:
/// they perform the operating-system call, and this is the one thing they must not take from the
/// webview. Calling it is the *only* way that layer obtains a path.
///
/// # Errors
///
/// [`BridgeError::invalid_request`] for a handle this session never indexed, a project-relative
/// path that leaves the project, or any target at all when no project is open.
pub async fn resolve(
    state: &Arc<ShellState>,
    target: &PlatformTargetDto,
) -> Result<VfsPath, BridgeError> {
    match target {
        PlatformTargetDto::Artifact { id } => state.artifact_path(id).ok_or_else(|| {
            BridgeError::invalid_request(
                "that artifact is not one this session built; rebuild the target to produce it \
                 again",
            )
        }),
        PlatformTargetDto::ProjectFile { path } => {
            let (root, _output) = project_dirs(state).await?;
            let resolved = root.join(path).map_err(|error| {
                BridgeError::invalid_request(format!(
                    "`{path}` is not inside this project: {error}"
                ))
            })?;
            // `VfsPath::join` takes an absolute path as it is, and neither it nor a comparison of
            // the two paths sees a symbolic link, so this is where a target is kept in the project.
            let inside = tokio::task::spawn_blocking({
                let (resolved, root) = (resolved.clone(), root);
                move || is_inside(&resolved, &root)
            })
            .await
            .map_err(|error| BridgeError::internal(format!("path check panicked: {error}")))?;
            if !inside {
                return Err(BridgeError::invalid_request(format!(
                    "`{path}` is outside this project"
                )));
            }
            Ok(resolved)
        }
        PlatformTargetDto::OutputDir => Ok(project_dirs(state).await?.1),
        PlatformTargetDto::ProjectRoot => Ok(project_dirs(state).await?.0),
    }
}

/// The open project's root and output directory.
async fn project_dirs(state: &Arc<ShellState>) -> Result<(VfsPath, VfsPath), BridgeError> {
    let cache = state.cache.lock().await;
    let live = cache.live.as_ref().ok_or_else(|| {
        BridgeError::invalid_request("no project is open, so there is nothing to act on")
    })?;
    Ok((live.project.root().clone(), live.project.output_dir()))
}

/// What a resolved path looks like right now.
fn describe(path: &VfsPath) -> ResolvedPathDto {
    let metadata = OsFileSystem.metadata(path).ok();
    ResolvedPathDto {
        path: path.to_string(),
        exists: metadata.is_some(),
        is_directory: metadata.is_some_and(|metadata| metadata.kind == FileKind::Directory),
    }
}

/// The capabilities a process with no native side has: none.
///
/// Named rather than written as a literal at each call site, so "the CLI reports nothing granted"
/// is a statement in one place instead of a default nobody chose.
#[must_use]
pub const fn headless_capabilities() -> PlatformCapabilitiesDto {
    PlatformCapabilitiesDto {
        reveal: false,
        open_external: false,
        export: false,
        print: false,
    }
}
