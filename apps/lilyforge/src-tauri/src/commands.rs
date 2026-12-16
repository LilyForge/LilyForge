// SPDX-License-Identifier: GPL-3.0-or-later

//! Thin adapters into `lilybridge::dispatch` — no domain logic.
//!
//! # A real finding from running the transport for the first time
//!
//! `crates/lilybridge/src/transport/tauri.rs` already defines `dispatch_request` and
//! `cancel_request` as `#[tauri::command]`s, and it would seem this application could simply
//! register them with `tauri::generate_handler![dispatch_request, cancel_request]`. That does not
//! work: Tauri v2's ACL attributes a command to the crate that defines it, and a command defined
//! outside the application's own crate is treated as belonging to a *plugin* — one this workspace
//! never registers, so every call fails at the IPC boundary with
//! `"dispatch_request not allowed. Plugin not found"`, before either function's body ever runs. The
//! fix is these two one-line wrappers, defined in this crate so Tauri's build-time ACL scan
//! attributes them to the application itself, the same way every other Tauri app's own commands
//! work with no plugin machinery at all.
//!
//! Each one forwards its arguments to [`lilybridge::dispatch::Dispatcher`] and returns exactly what
//! comes back — no domain data is re-derived, re-validated or re-shaped on the way through, so this
//! is still a thin adapter, not a second implementation of dispatch. See
//! `apps/lilyforge/src-tauri/tests/dispatch_pipeline.rs` for the end-to-end proof this file made
//! necessary.

use std::sync::Arc;

use camino::Utf8PathBuf;
use lilybridge::dispatch::Dispatcher;
use lilybridge::dto::platform::PlatformTargetDto;
use lilybridge::envelope::{CancelRequest, Request, Response};
use lilybridge::handlers::ShellState;
use serde_json::Value;
use tauri::State;

/// Dispatch one request through the shared [`Dispatcher`].
///
/// # Errors
///
/// Never: a dispatch failure is carried inside the returned [`Response`]'s
/// [`lilybridge::envelope::BridgeError`], per the crate's uniform error model, not as a Tauri
/// command error — the frontend handles it identically whichever transport produced it. Mirrors
/// [`lilybridge::transport::tauri::dispatch_request`] exactly.
#[tauri::command]
pub(crate) async fn dispatch_request(
    dispatcher: State<'_, Arc<Dispatcher>>,
    request: Request<Value>,
) -> Result<Response<Value>, ()> {
    Ok(dispatcher.dispatch(request).await)
}

/// Cancel an in-flight request. A notification: no result to report either way. Mirrors
/// [`lilybridge::transport::tauri::cancel_request`] exactly.
// `State<'_, T>` by value, not `&State`: the exact parameter shape Tauri's own `#[tauri::command]`
// extraction expects, matching `lilybridge::transport::tauri::cancel_request`'s own signature.
#[allow(clippy::needless_pass_by_value)]
#[tauri::command]
pub(crate) fn cancel_request(dispatcher: State<'_, Arc<Dispatcher>>, cancel: CancelRequest) {
    dispatcher.cancel(cancel);
}

/// Spawn a fresh instance of this application with `--safe-mode`, without touching this process's
/// own state: a visible **Start in Safe Mode** route after repeated startup failure, not only the
/// documented CLI flag. Pure process/window lifecycle, exactly like `main.rs`'s own window-event
/// handling — no domain logic belongs here, so unlike `dispatch_request`/`cancel_request` this
/// needs no [`ShellState`] at all. The caller (`apps/lilyforge/src/recovery/RecoveryCenter.tsx`)
/// still performs the ordinary clean-shutdown sequence — flush recovery, save session, mark the
/// clean shutdown, then close — on *this* process afterwards, exactly as a normal quit does; this
/// command's only job is getting the next process started first.
///
/// # Errors
///
/// If the running executable's own path cannot be determined, or the new process cannot be
/// spawned (e.g. the binary was moved/deleted since this process started).
#[tauri::command]
pub(crate) fn relaunch_in_safe_mode() -> Result<(), String> {
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    std::process::Command::new(executable)
        .arg("--safe-mode")
        .spawn()
        .map_err(|error| error.to_string())?;
    Ok(())
}

/// Destroy the calling window immediately, once the frontend's flush/save/mark-clean-shutdown
/// sequence has already completed (`apps/lilyforge/src/app.tsx`'s native-close-request handler:
/// this replaces its earlier second call to the ordinary, cancelable `window.close()`).
///
/// A real build showed that second `close()` call is not reliable: it reissues the same
/// cancelable `CloseRequested` request the frontend's own listener already intercepted once, and
/// depending on exactly when that request is re-delivered relative to the listener recognising
/// its own `allowClose` flag, the window can be left open indefinitely even though the flush
/// itself durably succeeded (`recovery/mark-clean-shutdown` had already landed). `Window::destroy`
/// is not cancelable and does not round-trip through that listener at all, so once the frontend
/// has decided to close, this makes the decision immediate and unambiguous — `main.rs`'s
/// `on_window_event` still runs the owned-work shutdown and the real process exit from the
/// `Destroyed` event this produces, exactly as it does for every other path to that event.
///
/// # Errors
///
/// If the platform windowing system refuses the destroy request.
// `Window<R>` by value, not `&Window<R>`: the exact parameter shape Tauri's own
// `#[tauri::command]` extraction expects, matching `cancel_request`'s identical allowance above
// for `State<'_, T>`. `destroy()` only needs `&self`, hence the lint; the parameter itself is not
// optional.
#[allow(clippy::needless_pass_by_value)]
#[tauri::command]
pub(crate) fn finish_shutdown<R: tauri::Runtime>(window: tauri::Window<R>) -> Result<(), String> {
    window.destroy().map_err(|error| error.to_string())
}

/// Build the HTTP response for one `lilyforge-artifact://{handle}` request — the actual decision
/// logic behind `main.rs`'s custom URI-scheme protocol handler (the hot path a running preview
/// page's `fetch()` takes for an artifact's bytes, `docs/BRIDGE-PROTOCOL.md`), pulled out into its
/// own plain, synchronous function so it is unit-testable with **no** running Tauri process at all
/// — unlike `dispatch_request`/`cancel_request` above, which this crate's own
/// `tests/dispatch_pipeline.rs` tests over a real `tauri::test::MockRuntime` webview, this function
/// touches nothing Tauri-specific beyond `http::Response`, a plain type the `http` crate defines
/// and `tauri::http` only re-exports, so a bare `#[test]` exercises exactly the same
/// status/header/body decisions the real protocol handler in `main.rs` delegates to it — see this
/// module's own `tests` below.
///
/// `main.rs`'s protocol handler calls this from inside a `tauri::async_runtime::spawn_blocking`
/// closure (`shell_state.read_artifact_bytes`'s own doc: it blocks on a filesystem read) and hands
/// the result straight to the request's `UriSchemeResponder`; nothing here is Tauri-async-runtime-
/// specific, which is exactly why it can be tested without one.
/// The Content-Security-Policy every documentation page is served with.
///
/// The framed document's own policy, sent as a response header rather than configured on the
/// application page: the manuals are a **separate origin** from the shell, so the shell's CSP does
/// not constrain them, and what is being framed is files the *user* pointed
/// `documentation.root` at.
///
/// `default-src 'none'` with three narrow additions is what a `texi2any` manual actually needs:
/// its own stylesheets, its engraved example images, and the inline `<style>` block the generator
/// writes into every page. Everything else is refused, including the one thing the manuals do
/// contain — a small syntax-highlighting `<script>` that reads `localStorage`. Losing it costs the
/// highlighting toggle and nothing else; the page renders, and no script from a directory the user
/// chose runs inside this application.
const DOCUMENTATION_CSP: &str = "default-src 'none'; img-src 'self'; style-src 'self' \
                                 'unsafe-inline'; font-src 'self'; form-action 'none'; \
                                 base-uri 'none'; frame-ancestors *";

/// Build the HTTP response for one `lilyforge-docs://` request — the decision logic behind
/// `main.rs`'s second custom URI-scheme protocol handler, the documentation browser's, pulled out
/// for the same reason [`artifact_protocol_response`] was: it is a plain, synchronous function that
/// a `#[test]` exercises with no running Tauri process.
///
/// # Why this scheme is addressed by path and the artifact scheme is not
///
/// `lilyforge-artifact://` takes an opaque handle, because the frontend must never name a path to
/// a native action. A manual cannot work that way: its pages link to each other and to their
/// images with ordinary relative URLs (`href="rhythms.html"`, `src="../8c/lily-e8ec9c7f.png"`),
/// and a webview resolves those itself before asking for them. So this scheme takes a path — and
/// keeps the invariant by never letting the webview name the *root*: the root is whichever tree
/// the session has open, chosen by the backend, and every request is resolved inside it by
/// `lilytool::docs::serve::resolve` — not a link, because this crate's dependencies are
/// deliberately `lilybridge` and `lilyls` and nothing else — which refuses a climb, a symbolic
/// link out and a file type a manual is not made of.
///
/// Every refusal and every read failure is the same 404. A webview learning *which* of its guesses
/// was closer is a webview being told about a filesystem it cannot see.
pub(crate) fn docs_protocol_response(
    shell_state: &ShellState,
    relative: &str,
) -> tauri::http::Response<Vec<u8>> {
    let response = match shell_state.read_documentation_file(relative) {
        Some((bytes, media)) => tauri::http::Response::builder()
            .status(tauri::http::StatusCode::OK)
            .header(tauri::http::header::CONTENT_TYPE, media)
            .header(
                tauri::http::header::CONTENT_SECURITY_POLICY,
                DOCUMENTATION_CSP,
            )
            // The media type is this application's own, from the file's extension, so a page that
            // is not what its name says must not be re-guessed by the engine.
            .header(tauri::http::header::X_CONTENT_TYPE_OPTIONS, "nosniff")
            .body(bytes),
        None => tauri::http::Response::builder()
            .status(tauri::http::StatusCode::NOT_FOUND)
            .body(Vec::new()),
    };

    // As in `artifact_protocol_response`: a builder failure cannot happen with fixed headers and a
    // media type from this crate's own table, and is handled rather than unwrapped anyway.
    response.unwrap_or_else(|_error| {
        tauri::http::Response::builder()
            .status(tauri::http::StatusCode::INTERNAL_SERVER_ERROR)
            .body(Vec::new())
            .unwrap_or_else(|_error| tauri::http::Response::new(Vec::new()))
    })
}

pub(crate) fn artifact_protocol_response(
    shell_state: &ShellState,
    handle: &str,
    request_origin: Option<&tauri::http::HeaderValue>,
) -> tauri::http::Response<Vec<u8>> {
    let response = match shell_state.read_artifact_bytes(handle) {
        Some(bytes) => {
            // `unwrap_or_else` rather than `unwrap_or_default`: the fallback must be computed
            // (a fixed string), not `Default::default()`'d, and `unwrap_or_default` on
            // `Option<String>` would give an *empty* content type, not the documented
            // `application/octet-stream` — a subtly different, wrong answer `clippy::unwrap_used`
            // would not catch.
            let content_type = shell_state
                .artifact_content_type(handle)
                .unwrap_or_else(|| "application/octet-stream".to_owned());
            tauri::http::Response::builder()
                .status(tauri::http::StatusCode::OK)
                .header(tauri::http::header::CONTENT_TYPE, content_type)
                .body(bytes)
        }
        // The documented "no longer available; rebuild to view it" case
        // (the preview's *Error handling*), reported as a plain 404 rather
        // than any bespoke error body: `preview/artifacts`'s frontend fetch wrapper
        // (`apps/lilyforge/src/preview/artifacts/`) treats a non-2xx response as that same "not
        // available" state, matching how it already treats a `build/fetch-artifact` dispatcher
        // failure.
        None => tauri::http::Response::builder()
            .status(tauri::http::StatusCode::NOT_FOUND)
            .body(Vec::new()),
    };
    // `Response::builder()...body(...)` fails only if a header value itself were malformed, which
    // cannot happen here (a MIME string this crate's own `content_type_for_format` produced, and
    // fixed status codes) — handled rather than `.unwrap()`ed anyway, per `docs/CONVENTIONS.md`
    // §1.4's "no panicking constructs outside tests" even for a branch this function cannot
    // realistically reach.
    let mut response = response.unwrap_or_else(|_error| {
        tauri::http::Response::builder()
            .status(tauri::http::StatusCode::INTERNAL_SERVER_ERROR)
            .body(Vec::new())
            .unwrap_or_else(|_error| tauri::http::Response::new(Vec::new()))
    });

    // Tauri's custom-protocol API is a distinct origin from the application page. Its rustdoc
    // therefore requires an exact Access-Control-Allow-Origin response header for native
    // `fetch()`/XHR. Reflect only the finite set of origins this application itself can have:
    // packaged macOS/Linux/iOS, packaged Windows/Android, and this repository's fixed dev URL.
    // An arbitrary Origin is deliberately not reflected.
    if let Some(origin) = request_origin.filter(|origin| {
        matches!(
            origin.as_bytes(),
            b"tauri://localhost"
                | b"http://tauri.localhost"
                | b"https://tauri.localhost"
                | b"http://localhost:1420"
        )
    }) {
        response.headers_mut().insert(
            tauri::http::header::ACCESS_CONTROL_ALLOW_ORIGIN,
            origin.clone(),
        );
    }

    response
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use lilybridge::bus::EventBus;
    use lilybridge::handlers::{ShellDirs, ShellState};
    use lilycore::config::ConfigDirs;

    use super::*;

    #[test]
    fn explorer_receives_one_quoted_argument_whatever_the_name() {
        for (path, expected) in [
            ("C:/scores/suite.pdf", r#""C:\scores\suite.pdf""#),
            ("C:/scores/a&calc.pdf", r#""C:\scores\a&calc.pdf""#),
            ("C:/my scores/a, b.pdf", r#""C:\my scores\a, b.pdf""#),
            ("//server/share/x.pdf", r#""\\server\share\x.pdf""#),
        ] {
            assert_eq!(platform::explorer_path(path.into()).unwrap(), expected);
        }
        assert!(platform::explorer_path("C:/a\" /select,x.pdf".into()).is_err());
    }

    /// Isolate every directory `lilybridge::handlers` touches, exactly like
    /// `tests/dispatch_pipeline.rs`'s own `isolate_platform_dirs` — a second copy rather than a
    /// shared helper because this file has no way to `use` an integration test's own module, and
    /// the whole point of this test module is not needing `tests/dispatch_pipeline.rs`'s
    /// machinery at all.
    fn isolate_platform_dirs() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().to_str().expect("utf8 tmp path");
        std::env::set_var(ConfigDirs::CONFIG_DIR_VAR, format!("{path}/config"));
        std::env::set_var(ConfigDirs::CACHE_DIR_VAR, format!("{path}/cache"));
        std::env::set_var(ConfigDirs::DATA_DIR_VAR, format!("{path}/data"));
        dir
    }

    /// A shell with a real documentation tree open, and the tree's directory guard.
    ///
    /// Opened by naming the root directly rather than by driving `docs/*`: this module tests the
    /// protocol's own decisions, and going through discovery would make the test depend on
    /// whichever LilyPond this machine has.
    fn shell_with_documentation() -> (tempfile::TempDir, tempfile::TempDir, ShellState) {
        let platform = isolate_platform_dirs();
        let tree = tempfile::tempdir().expect("tempdir");
        let html = tree.path().join("html/Documentation/notation");
        std::fs::create_dir_all(&html).expect("a manual directory");
        std::fs::write(html.join("writing-pitches.html"), "<html>pitches</html>").expect("a page");
        std::fs::write(tree.path().join("secret.html"), "<html>not yours</html>")
            .expect("a file outside the tree");

        let root = tree.path().join("html");
        let dirs = ShellDirs::discover().expect("platform dirs");
        let state = ShellState::new(dirs, Arc::new(EventBus::new(8)));
        state.set_documentation_root(Some(
            lilycore::vfs::VfsPath::new(root.to_str().expect("utf8")).expect("absolute"),
        ));
        (platform, tree, state)
    }

    #[test]
    fn a_manual_page_is_served_with_a_policy_that_forbids_script() {
        let (_platform, _tree, state) = shell_with_documentation();

        let response =
            docs_protocol_response(&state, "/Documentation/notation/writing-pitches.html");

        assert_eq!(response.status(), tauri::http::StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(tauri::http::header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok()),
            Some("text/html; charset=utf-8")
        );
        let policy = response
            .headers()
            .get(tauri::http::header::CONTENT_SECURITY_POLICY)
            .and_then(|value| value.to_str().ok())
            .expect("every page carries its own policy");
        assert!(
            policy.starts_with("default-src 'none'"),
            "the framed document starts from nothing: {policy}"
        );
        assert!(
            !policy.contains("script-src"),
            "no script source is granted at all, so `default-src 'none'` decides it: {policy}"
        );
        assert_eq!(
            response
                .headers()
                .get(tauri::http::header::X_CONTENT_TYPE_OPTIONS)
                .and_then(|value| value.to_str().ok()),
            Some("nosniff"),
            "the media type is this application's own, from the extension"
        );
        assert_eq!(response.body(), b"<html>pitches</html>");
    }

    #[test]
    fn a_climb_out_of_the_tree_is_a_404_like_every_other_refusal() {
        let (_platform, _tree, state) = shell_with_documentation();

        for refused in [
            "/../secret.html",
            "/Documentation/../../secret.html",
            "/Documentation/notation/nothing.html",
            // Inside the tree, and still not part of a manual.
            "/Documentation/notation/writing-pitches.ly",
        ] {
            let response = docs_protocol_response(&state, refused);
            assert_eq!(
                response.status(),
                tauri::http::StatusCode::NOT_FOUND,
                "{refused} is refused"
            );
            assert!(
                response.body().is_empty(),
                "{refused}: a 404 says nothing about the filesystem behind it"
            );
        }
    }

    #[test]
    fn with_no_documentation_open_every_request_is_a_404() {
        let _platform = isolate_platform_dirs();
        let dirs = ShellDirs::discover().expect("platform dirs");
        let state = ShellState::new(dirs, Arc::new(EventBus::new(8)));

        let response =
            docs_protocol_response(&state, "/Documentation/notation/writing-pitches.html");
        assert_eq!(response.status(), tauri::http::StatusCode::NOT_FOUND);
    }

    #[test]
    fn lilyforges_own_manual_is_served_with_no_documentation_open_and_under_the_same_policy() {
        let _platform = isolate_platform_dirs();
        let dirs = ShellDirs::discover().expect("platform dirs");
        let state = ShellState::new(dirs, Arc::new(EventBus::new(8)));

        for page in ["snippets", "inspection-tour"] {
            let response =
                docs_protocol_response(&state, &format!("/LilyForge/user-guide/{page}.html"));
            assert_eq!(response.status(), tauri::http::StatusCode::OK);
            assert_eq!(
                response
                    .headers()
                    .get(tauri::http::header::CONTENT_SECURITY_POLICY)
                    .and_then(|value| value.to_str().ok()),
                Some(DOCUMENTATION_CSP),
                "the embedded manual is no more trusted than a tree on disk"
            );
            let body = String::from_utf8_lossy(response.body());
            assert!(body.contains("<nav class=\"toc\""), "a real manual page");
            assert!(!body.contains("<script"), "and one with nothing to run");
            if page == "inspection-tour" {
                assert!(
                    body.contains("phrases.ily") && body.contains("Slur.thickness"),
                    "the complete example is available without installed documentation"
                );
            }
        }

        for refused in [
            "/LilyForge/user-guide/snippets.md",
            "/LilyForge/../Documentation/notation/writing-pitches.html",
            "/LilyForgeX/index.html",
        ] {
            assert_eq!(
                docs_protocol_response(&state, refused).status(),
                tauri::http::StatusCode::NOT_FOUND,
                "{refused}"
            );
        }
    }

    // This module deliberately stops at `ShellState`'s own public surface
    // (`read_artifact_bytes`/`artifact_content_type`) rather than driving a real build end to end
    // the way `crates/lilybridge/src/handlers.rs`'s own
    // `starting_a_build_transitions_from_queue_to_history_with_a_real_outcome` test does: setting
    // up a "most recently opened project" for `project/restore-session` to find needs
    // `lilyproject::session::RecentProjects`, and `apps/lilyforge/src-tauri` may not depend on
    // `lilyproject` at all (`layers.toml`'s `[[forbidden]] lilyforge -> lilyproject`, enforced by
    // `cargo xtask check-layers` for **every** dependency kind, including `[dev-dependencies]` —
    // this crate's whole point is having no direct line to a domain crate). The real end-to-end
    // proof — a genuine `lilypond` build producing an artifact that `ShellState::
    // read_artifact_bytes`/`artifact_content_type` then serve correctly — therefore lives in
    // `crates/lilybridge`'s own test suite instead
    // (`crates/lilybridge/src/handlers.rs::a_real_build_produces_artifacts_the_preview_state_can_
    // serve`), which legitimately depends on `lilyproject` and already has the fixture-project
    // helper this would otherwise have had to duplicate a third time. What remains genuinely
    // specific to *this* crate — `artifact_protocol_response`'s own status/header/body shaping —
    // is exactly what the test below exercises.
    #[test]
    fn an_unknown_handle_is_reported_as_404_not_a_panic() {
        let _guard = isolate_platform_dirs();
        let dirs = ShellDirs::discover().expect("platform directories resolve");
        let state = ShellState::new(dirs, Arc::new(EventBus::new(64)));

        let response = artifact_protocol_response(&state, "not-a-real-handle", None);
        assert_eq!(response.status(), tauri::http::StatusCode::NOT_FOUND);
        assert!(response.body().is_empty());
    }

    #[test]
    fn a_trusted_app_origin_receives_the_exact_cors_header() {
        let _guard = isolate_platform_dirs();
        let dirs = ShellDirs::discover().expect("platform directories resolve");
        let state = ShellState::new(dirs, Arc::new(EventBus::new(64)));
        let origin = tauri::http::HeaderValue::from_static("tauri://localhost");

        let response = artifact_protocol_response(&state, "not-a-real-handle", Some(&origin));

        assert_eq!(
            response
                .headers()
                .get(tauri::http::header::ACCESS_CONTROL_ALLOW_ORIGIN),
            Some(&origin)
        );
    }

    #[test]
    fn an_untrusted_origin_is_never_reflected() {
        let _guard = isolate_platform_dirs();
        let dirs = ShellDirs::discover().expect("platform directories resolve");
        let state = ShellState::new(dirs, Arc::new(EventBus::new(64)));
        let origin = tauri::http::HeaderValue::from_static("https://evil.example");

        let response = artifact_protocol_response(&state, "not-a-real-handle", Some(&origin));

        assert!(!response
            .headers()
            .contains_key(tauri::http::header::ACCESS_CONTROL_ALLOW_ORIGIN));
    }
}

// ---------------------------------------------------------------------------------------------
// The native actions this application is granted.
//
// # The rule these exist to keep
//
// **The webview never names an absolute path to an operating-system call.** Each command below
// takes a `PlatformTargetDto` — an artifact handle, a project-relative path, the output directory
// or the project root — and asks `lilybridge` to resolve it against state it already owns. A path
// outside the open project and this session's artifact store is refused before any OS call
// happens, and a project-relative path that tries to escape the root is refused twice: once by
// `VfsPath::join`'s own normalisation, once by an explicit containment check.
//
// # Why they are this application's own commands rather than a plugin
//
// Granting reveal/open/export is a decision with packaging and
// qualification consequences, not a configuration detail. Defining them here means the grant is
// named after the action, lives in one file, is auditable in `capabilities/default.json` beside
// the four commands this application already owns, and adds **no new third-party dependency** to
// what packaging will sign and declare.
//
// # Print
//
// There is no `print` command. No desktop platform exposes printing headlessly, so printing is
// `open_external` plus the system application's own print command — the "documented external
// route" the design permits. A button that appeared to print directly would be a lie about what happens,
// and `PlatformCapabilitiesDto::print` says exactly this.
// ---------------------------------------------------------------------------------------------

/// Show one file in Finder, Explorer or the desktop file manager.
///
/// # Errors
///
/// If the target does not resolve, is not there, or the platform's file manager cannot be
/// launched — each reported by name rather than as one opaque failure.
#[tauri::command]
pub(crate) async fn reveal_path(
    shell_state: State<'_, Arc<ShellState>>,
    target: PlatformTargetDto,
) -> Result<(), String> {
    let path = resolve_target(&shell_state, target).await?;
    tauri::async_runtime::spawn_blocking(move || platform::reveal(&path))
        .await
        .map_err(|error| format!("reveal panicked: {error}"))?
}

/// Hand one file to the operating system's default application for its type.
///
/// # Errors
///
/// As [`reveal_path`].
#[tauri::command]
pub(crate) async fn open_external(
    shell_state: State<'_, Arc<ShellState>>,
    target: PlatformTargetDto,
) -> Result<(), String> {
    let path = resolve_target(&shell_state, target).await?;
    tauri::async_runtime::spawn_blocking(move || platform::open_external(&path))
        .await
        .map_err(|error| format!("open panicked: {error}"))?
}

/// Which of these actions this build can perform.
///
/// Declared by the application because the grants are the application's; `lilybridge` is told once
/// at start-up (`AppState::new`) and answers `platform/capabilities` from that. This command
/// exists so a client that has not dispatched anything yet can still ask.
// `State<'_, T>` by value, not `&State`: the parameter shape Tauri's own `#[tauri::command]`
// extraction expects — the same allowance `cancel_request` above already carries, and for the same
// reason. This body only needs `&self`, hence the lint.
#[allow(clippy::needless_pass_by_value)]
#[tauri::command]
pub(crate) fn platform_capabilities(
    shell_state: State<'_, Arc<ShellState>>,
) -> lilybridge::dto::platform::PlatformCapabilitiesDto {
    shell_state.platform_capabilities()
}

/// Resolve a target to an absolute path, through `lilybridge`'s own validation.
async fn resolve_target(
    shell_state: &Arc<ShellState>,
    target: PlatformTargetDto,
) -> Result<Utf8PathBuf, String> {
    let resolved = lilybridge::domain::platform::resolve(shell_state, &target)
        .await
        .map_err(|error| error.message)?;
    if !resolved.as_std_path().exists() {
        return Err(format!(
            "{resolved} is no longer there; rebuild the target to produce it again"
        ));
    }
    Ok(resolved.as_utf8_path().to_owned())
}

/// The three platform-specific invocations, in one place.
///
/// `std::process::Command` rather than a plugin: each of these is one documented, stable
/// invocation per platform, and the whole surface is the twenty lines below. See this section's
/// own note on why no new dependency is introduced for it.
mod platform {
    use camino::Utf8Path;

    /// Show `path` in the platform's file manager, with the file itself selected where the
    /// platform supports selecting one.
    ///
    /// # Errors
    ///
    /// If the file manager cannot be launched.
    pub(super) fn reveal(path: &Utf8Path) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        let mut command = {
            let mut command = std::process::Command::new("open");
            command.arg("-R").arg(path.as_str());
            command
        };
        #[cfg(target_os = "windows")]
        let mut command = {
            use std::os::windows::process::CommandExt as _;
            let mut command = std::process::Command::new("explorer");
            // One argument, comma included: that is how `explorer` spells "select this file".
            command.raw_arg(format!("/select,{}", explorer_path(path)?));
            command
        };
        #[cfg(all(unix, not(target_os = "macos")))]
        let mut command = {
            // No portable "reveal and select" exists on Linux: the freedesktop
            // `org.freedesktop.FileManager1` interface does it, but only where a file manager
            // implementing it is running. Opening the containing directory is the honest,
            // universally available fallback, and it is what the user asked for minus the
            // selection.
            let directory = path.parent().unwrap_or(path);
            let mut command = std::process::Command::new("xdg-open");
            command.arg(directory.as_str());
            command
        };

        spawn(&mut command, "reveal")
    }

    /// Hand `path` to the operating system's default application.
    ///
    /// # Errors
    ///
    /// If the launcher cannot be started.
    pub(super) fn open_external(path: &Utf8Path) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        let mut command = {
            let mut command = std::process::Command::new("open");
            command.arg(path.as_str());
            command
        };
        #[cfg(target_os = "windows")]
        let mut command = {
            use std::os::windows::process::CommandExt as _;
            // `explorer <file>` opens the file with its default application. Never `cmd /C start`:
            // `cmd` reads `&`, `|`, `^` and `%` in a file name as syntax, and the name of an
            // artifact comes from the project.
            let mut command = std::process::Command::new("explorer");
            command.raw_arg(explorer_path(path)?);
            command
        };
        #[cfg(all(unix, not(target_os = "macos")))]
        let mut command = {
            let mut command = std::process::Command::new("xdg-open");
            command.arg(path.as_str());
            command
        };

        spawn(&mut command, "open")
    }

    /// `path` as `explorer` reads it: with backslashes, since a leading `/` starts an option, and
    /// always in quotes, since `explorer` splits an unquoted argument at a comma.
    ///
    /// # Errors
    ///
    /// If `path` holds a quotation mark, which no Windows file name can.
    #[cfg(any(target_os = "windows", test))]
    pub(super) fn explorer_path(path: &Utf8Path) -> Result<String, String> {
        if path.as_str().contains('"') {
            return Err(format!("{path} is not a Windows file name"));
        }
        Ok(format!("\"{}\"", path.as_str().replace('/', "\\")))
    }

    /// Start `command`, detached, reporting a launch failure by name.
    ///
    /// Deliberately does **not** wait: `open`/`xdg-open` return immediately, but a file manager
    /// that has to start first can take seconds, and blocking a Tauri command on it would freeze
    /// the action for the user. A launcher that starts and then fails is the operating system's
    /// business to report, in its own window, which is where a user would look for it anyway.
    fn spawn(command: &mut std::process::Command, action: &str) -> Result<(), String> {
        command
            .spawn()
            .map(|_child| ())
            .map_err(|error| format!("cannot {action}: {error}"))
    }
}
