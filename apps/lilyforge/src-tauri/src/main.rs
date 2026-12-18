// SPDX-License-Identifier: GPL-3.0-or-later

//! The LilyForge desktop IDE.
//!
//! # Charter
//!
//! **Owns**: presentation and interaction — the Tauri v2 shell, window lifecycle, and exposing
//! the domain crates through `lilybridge`'s Tauri transport. **Owns no decision**
//! ([`ADR-0004`](https://github.com/LilyForge/LilyForge/blob/main/docs/adr/0004-logic-in-rust.md)):
//! every computation happens in Rust below the boundary, never here.
//!
//! **Depends on**: `lilybridge` and `lilyls` among workspace crates, and no other — `layers.toml`'s
//! `[[forbidden]]` entries for this crate enforce the rest mechanically, and
//! `cargo xtask check-layers` fails CI the moment a third one appears.
//!
//! # Status
//!
//! The shell: window, panels, the `lilybridge` Tauri IPC transport, the custom URI schemes for
//! artifacts and documentation, and Monaco wired to `lilyls` through [`crate::ls_domain`]'s thin
//! translation layer. Every other capability — builds, the preview, the grob tools, the debugger,
//! playback — is a [`lilybridge::handlers`] domain, reached through `crate::commands`; none of its
//! logic lives in this crate.

// `docs/CONVENTIONS.md` §1.1 requires both at every crate root.
#![deny(missing_docs)]
#![deny(unsafe_code)]
// Tauri's own convention: on Windows, suppress the console window a `main` would otherwise open
// behind a GUI application. A no-op attribute on every other platform.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod ls_domain;
mod navigation;
// ADR-0014 confines the Objective-C boundary to this macOS-only module. Every other module
// retains the workspace's denied unsafe-code policy.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod native_termination;
mod state;
mod system;
mod updater;

use lilycore::config::{LogConfig, LogFormat, LogLevel};
use lilycore::obs::{self, ObsConfig};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{Emitter as _, Manager as _};

use crate::state::AppState;

/// The event a native menu click is forwarded to the frontend as: payload is the clicked item's
/// `MenuItem` id, chosen to equal the `commands/registry` id it mirrors
/// (`project.newFromTemplate`, `project.openFolder`, ...) so the one frontend listener
/// (`Shell.tsx`) can just look the command up and run it — no second, Rust-side copy of what each
/// item actually does.
const MENU_COMMAND_EVENT: &str = "lilyforge://menu-command";

/// The native "File" menu (previously absent, leaving Tauri's own bare default —
/// just "Close Window" — where a musician would expect New/Open/Recent/Close). Every item mirrors
/// an existing Command Palette entry by id rather than duplicating its behaviour here, so this
/// function only has to get the *menu shape* right; `on_menu_event` below does the one bit of
/// actual wiring, forwarding the clicked id to the frontend's own `registerProjectCommands.ts`.
///
/// Starts from [`Menu::default`] (the app/Edit/View/Window/Help submenus a musician expects for
/// free) and replaces its bare "File" submenu — matched by label, not position, since `default`
/// only builds one at all on macOS/Windows (`tauri::menu::menu::Menu::default`'s own source skips
/// it entirely on Linux/BSD) — with the real one below, rather than hand-reassembling every other
/// submenu `default` already gets right.
fn build_menu(app: &tauri::AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let new_project = MenuItem::with_id(
        app,
        "project.newFromTemplate",
        "New Project…",
        true,
        Some("CmdOrCtrl+Shift+N"),
    )?;
    let open_folder = MenuItem::with_id(
        app,
        "project.openFolder",
        "Open Folder…",
        true,
        Some("CmdOrCtrl+O"),
    )?;
    let open_file = MenuItem::with_id(
        app,
        "project.openFile",
        "Open File…",
        true,
        Some("CmdOrCtrl+Shift+O"),
    )?;
    let open_recent =
        MenuItem::with_id(app, "project.openRecent", "Open Recent", true, None::<&str>)?;
    let close_project =
        MenuItem::with_id(app, "project.close", "Close Project", true, None::<&str>)?;

    // Save, Save All, Save As and Revert. As a Monaco keybinding alone, Save
    // fired only while focus was inside an editor and appeared in no menu at all, which for the
    // most-used action in the product is a real defect rather than an omission. As with every
    // other item here, the id *is* the frontend command id: this menu forwards the click and owns
    // no behaviour of its own.
    let save = MenuItem::with_id(app, "editor.save", "Save", true, Some("CmdOrCtrl+S"))?;
    let save_all = MenuItem::with_id(
        app,
        "editor.saveAll",
        "Save All",
        true,
        Some("CmdOrCtrl+Alt+S"),
    )?;
    let save_as = MenuItem::with_id(
        app,
        "editor.saveAs",
        "Save As…",
        true,
        Some("CmdOrCtrl+Shift+S"),
    )?;
    let revert = MenuItem::with_id(app, "editor.revert", "Revert", true, None::<&str>)?;

    // Settings was reachable only through the Command Palette and ⌘/Ctrl+, — no menu named it on
    // any platform, so a Windows user who did not already know the shortcut had no way in at all.
    // macOS keeps it in the application menu, where its users look for it; everywhere else it goes
    // in File, the convention for apps without an application menu.
    let settings = MenuItem::with_id(app, "settings.open", "Settings…", true, Some("CmdOrCtrl+,"))?;

    let file_menu = Submenu::with_items(
        app,
        "File",
        true,
        &[
            &new_project,
            &PredefinedMenuItem::separator(app)?,
            &open_folder,
            &open_file,
            &open_recent,
            &PredefinedMenuItem::separator(app)?,
            &save,
            &save_all,
            &save_as,
            &revert,
            &PredefinedMenuItem::separator(app)?,
            &close_project,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::close_window(app, None)?,
        ],
    )?;
    if !cfg!(target_os = "macos") {
        // Ahead of Close Project, in its own group: `items` is New, sep, Open×3, sep, Save×4, sep.
        file_menu.insert(&settings, 11)?;
        file_menu.insert(&PredefinedMenuItem::separator(app)?, 12)?;
    }

    let menu = Menu::default(app)?;
    if cfg!(target_os = "macos") {
        insert_settings_in_app_menu(app, &menu, &settings)?;
    }
    let stock_file_position = menu.items()?.iter().position(|item| {
        item.as_submenu()
            .and_then(|submenu| submenu.text().ok())
            .as_deref()
            == Some("File")
    });
    match stock_file_position {
        Some(position) => {
            let _removed = menu.remove_at(position)?;
            menu.insert(&file_menu, position)?;
        }
        // Linux/BSD: `Menu::default` never builds a "File" submenu at all — append ours as the
        // first item, ahead of Edit, matching every other platform's left-to-right convention.
        None => menu.insert(&file_menu, 0)?,
    }

    append_help_items(app, &menu)?;
    Ok(menu)
}

/// Puts Settings in the macOS application menu, right after About and its separator, the place
/// every Mac app keeps it. Falls back to the end of that menu if it is shorter than expected.
fn insert_settings_in_app_menu(
    app: &tauri::AppHandle,
    menu: &Menu<tauri::Wry>,
    settings: &MenuItem<tauri::Wry>,
) -> tauri::Result<()> {
    let Some(app_menu) = menu
        .items()?
        .into_iter()
        .find_map(|item| item.as_submenu().cloned())
    else {
        menu.insert(&Submenu::with_items(app, "Settings", true, &[settings])?, 0)?;
        return Ok(());
    };
    let position = app_menu.items()?.len().min(2);
    app_menu.insert(settings, position)?;
    app_menu.insert(&PredefinedMenuItem::separator(app)?, position + 1)?;
    Ok(())
}

/// Check for Updates and the two support actions, in the platform's own Help menu when it builds
/// one. Each id is a frontend command id, like every other menu item here.
fn append_help_items(app: &tauri::AppHandle, menu: &Menu<tauri::Wry>) -> tauri::Result<()> {
    let items = [
        ("updates.check", "Check for Updates…"),
        ("help.copySystemInfo", "Copy System Information"),
        ("help.exportDiagnostics", "Export Diagnostic Report…"),
    ]
    .into_iter()
    .map(|(id, text)| MenuItem::with_id(app, id, text, true, None::<&str>))
    .collect::<tauri::Result<Vec<_>>>()?;
    let help = menu.items()?.into_iter().find_map(|item| {
        item.as_submenu()
            .filter(|submenu| submenu.text().ok().as_deref() == Some("Help"))
            .cloned()
    });
    let help = if let Some(help) = help {
        help
    } else {
        let help = Submenu::with_items(app, "Help", true, &[])?;
        menu.append(&help)?;
        help
    };
    for item in &items {
        help.append(item)?;
    }
    Ok(())
}

/// The plugins every build registers.
///
/// The native "Open Folder"/"Open File" picker is a plugin, not a hand-rolled command: it never
/// touches project state itself — it only returns the path the user picked, which the frontend then
/// sends through `project/open` (`crates/lilybridge/src/handlers.rs`), exactly like every other
/// domain capability this shell exposes. The updater does nothing until the user asks; see
/// [`updater`].
fn with_plugins(builder: tauri::Builder<tauri::Wry>) -> tauri::Builder<tauri::Wry> {
    builder
        .plugin(navigation::guard())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updater::UpdaterState::default())
}

/// Answer one `lilyforge-docs://` request, off the thread the webview dispatched it on.
///
/// The URI is `lilyforge-docs://localhost/{path}` on macOS, Linux and iOS, and
/// `http://lilyforge-docs.localhost/{path}` on Windows and Android — Tauri v2's own documented
/// per-platform origin for a custom scheme — so `uri().path()` is the path either way, and the
/// query and fragment a manual page appends to a link are not part of it.
///
/// The path is taken verbatim, with no percent-decoding and no dependency added for one: every
/// file name in a `texi2any` manual is already restricted to letters, digits, `.`, `-` and `_`,
/// which is what its `_00xx` escaping exists to guarantee (`docs/DOCUMENTATION-SERVICE.md` §1.4).
/// A request carrying a percent escape is therefore not naming a manual page, and a 404 is the
/// right answer to it.
///
/// Blocking, hence `spawn_blocking`: reading a page is filesystem I/O, and a manual page pulls its
/// engraved examples in the moment it loads.
fn serve_documentation(
    shell_state: &std::sync::Arc<lilybridge::handlers::ShellState>,
    request: &tauri::http::Request<Vec<u8>>,
    responder: tauri::UriSchemeResponder,
) {
    let relative = request.uri().path().to_owned();
    let shell_state = shell_state.clone();
    tauri::async_runtime::spawn_blocking(move || {
        responder.respond(commands::docs_protocol_response(&shell_state, &relative));
    });
}

#[cfg_attr(
    not(target_os = "macos"),
    allow(
        clippy::unnecessary_wraps,
        reason = "`tauri::Builder::setup` requires a `Result`; only macOS has a fallible step"
    )
)]
fn setup_desktop(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(target_os = "macos")]
    native_termination::install(app.handle())?;
    let events = app.state::<AppState>().events.clone();
    lilybridge::transport::tauri::spawn_event_forwarder(app.handle().clone(), events);
    Ok(())
}

// `tauri::generate_handler!` expands each named command into a sibling item beside the macro
// call, which after `.manage(...)`/`.setup(...)` reads to clippy as "an item after a statement" —
// a false positive on the macro's own expansion shape, not on any item this function actually
// writes; narrowly allowed here rather than at the crate root.
#[allow(clippy::items_after_statements)]
fn main() {
    // Routed through `tracing`, exactly as every other Rust binary in the workspace
    // (`docs/CONVENTIONS.md` §4) — Tauri's own internal logging is bridged into it by this
    // crate's `tracing` feature on the `tauri` dependency, not left on a second, parallel path.
    let log_config = LogConfig {
        level: LogLevel::Info,
        file: None,
        format: LogFormat::Compact,
    };
    // Held for the rest of `main`: dropping it flushes the log writer before the process exits.
    let _guard = obs::init(&ObsConfig::from_log_config(&log_config)).ok();

    // `AppState::new()` below constructs `lilybridge::handlers::ShellState`, which starts the
    // event bus's heartbeat (`EventBus::spawn_heartbeat`) via a plain `tokio::spawn` — and does so
    // here, before `tauri::Builder::default()...run(...)` exists to provide one. A bare `tokio::spawn`
    // needs an *entered* runtime on the current thread (`tokio::runtime::Handle::current()`), which
    // `tauri::async_runtime`'s own lazy, `tauri::async_runtime::spawn`-triggered default runtime does
    // not supply for code that isn't going through that module. So: build one runtime ourselves,
    // enter it (kept alive as `_enter`, for `main`'s whole remaining lifetime, which spans the
    // blocking `.run()` call below), and hand its handle to `tauri::async_runtime::set` so Tauri's
    // own internal async work shares it too, rather than lazily starting a second, separate runtime
    // the moment something first calls `tauri::async_runtime::spawn` (exactly the pattern
    // Tauri's own `async_runtime::set` documentation recommends for "share the current runtime with
    // Tauri").
    let runtime = tokio::runtime::Runtime::new().unwrap_or_else(|error| {
        tracing::error!(%error, "failed to start the async runtime; exiting");
        std::process::exit(1);
    });
    let _enter = runtime.enter();
    tauri::async_runtime::set(runtime.handle().clone());

    let app_state = match AppState::new() {
        Ok(state) => state,
        Err(error) => {
            tracing::error!(%error, "failed to initialise the application; exiting");
            std::process::exit(1);
        }
    };
    let dispatcher = app_state.dispatcher.clone();
    // Captured before `.manage(app_state)` below moves it: the protocol handler closure needs its
    // own `Arc<ShellState>`, independent of Tauri's managed-state extractor
    // (`state.rs::AppState::shell_state`'s own doc explains why).
    let protocol_shell_state = app_state.shell_state.clone();
    let docs_protocol_shell_state = app_state.shell_state.clone();

    let builder = tauri::Builder::default();
    #[cfg(feature = "e2e")]
    let builder = builder.plugin(tauri_plugin_wdio_webdriver::init());

    with_plugins(builder)
        .manage(dispatcher)
        // Native platform commands extract this exact type, not the enclosing AppState.
        // Register the same Arc used by the dispatcher and custom protocols.
        .manage(app_state.shell_state.clone())
        .manage(app_state)
        // The preview's analysis ("Binary payloads, concretely"): the hot
        // path a running preview page's `fetch()` takes for an artifact's bytes. Raw bytes, no
        // JSON envelope, no base64 — unlike `build/fetch-artifact`
        // (`crates/lilybridge/src/handlers.rs::handle_fetch_artifact`), which exists so the same
        // capability is real over every transport (stdio, WebSocket) and directly testable in
        // Rust, but is not what this application's own webview uses by default for a multi-
        // megabyte SVG page. See `apps/lilyforge/README.md`'s "Preview architecture" section and
        // `docs/BRIDGE-PROTOCOL.md`'s `FetchArtifact` entry for the full comparison and why this
        // mechanism was chosen over the alternatives Tauri v2 offers.
        //
        // Registered here, on the `Builder` chain, rather than inside `.setup(...)` below: Tauri
        // v2's `register_asynchronous_uri_scheme_protocol` is a `Builder` method, not something
        // reachable from a running `App`/`AppHandle` once `.build()`/`.run()` has been called.
        .register_asynchronous_uri_scheme_protocol(
            "lilyforge-artifact",
            move |_ctx, request, responder| {
                // The request URI is `lilyforge-artifact://localhost/{handle}` on macOS/Linux/iOS, or
                // `http://lilyforge-artifact.localhost/{handle}` on Windows/Android (Tauri v2's own
                // documented per-platform origin for a custom scheme) — either way,
                // `request.uri().path()` is `/{handle}`, so stripping the leading `/` is the only
                // parsing this handler does, mirroring Tauri's own documented example for this exact
                // API (`tauri::App::register_uri_scheme_protocol`'s rustdoc). `handle` is
                // `ArtifactHandleDto::id`: an opaque token, never a path this handler decodes or
                // interprets itself — only `ShellState::read_artifact_bytes` (via
                // `commands::artifact_protocol_response`) knows what it maps to.
                let handle = request.uri().path().trim_start_matches('/').to_owned();
                let request_origin = request
                    .headers()
                    .get(tauri::http::header::ORIGIN)
                    .cloned();
                let shell_state = protocol_shell_state.clone();
                // Off the async/UI thread: `ShellState::read_artifact_bytes` is a blocking filesystem
                // read (its own doc comment says so explicitly), and a synchronous
                // `register_uri_scheme_protocol` handler would otherwise perform it inline, on
                // whichever thread the webview's own request dispatch runs on — exactly why the
                // *asynchronous* variant of this API, with its own `UriSchemeResponder` callback, was
                // chosen over the simpler synchronous one.
                //
                // The actual status/header/body decision lives in `commands::artifact_protocol_response`
                // — a plain, synchronous function with no Tauri-runtime dependency of its own — so it
                // is unit-testable on its own (`commands.rs`'s own `tests` module) without a running
                // Tauri process; this closure's only job is the async/threading plumbing around it.
                tauri::async_runtime::spawn_blocking(move || {
                    let response = commands::artifact_protocol_response(
                        &shell_state,
                        &handle,
                        request_origin.as_ref(),
                    );
                    responder.respond(response);
                });
            },
        )
        // The manuals. A second scheme rather than a second meaning for the
        // first one — `lilyforge-artifact` takes an opaque handle by design, and a manual's own
        // relative links cannot be expressed as handles. See
        // `commands::docs_protocol_response` for why addressing by path keeps the invariant.
        .register_asynchronous_uri_scheme_protocol("lilyforge-docs", {
            let shell_state = docs_protocol_shell_state;
            move |_ctx, request, responder| {
                serve_documentation(&shell_state, &request, responder);
            }
        })
        .menu(build_menu)
        .on_menu_event(|app, event| {
            if let Err(error) = app.emit(MENU_COMMAND_EVENT, event.id().0.clone()) {
                tracing::warn!(%error, menu_item = %event.id().0, "could not forward a menu click to the frontend");
            }
        })
        .setup(setup_desktop)
        .invoke_handler(tauri::generate_handler![
            commands::dispatch_request,
            commands::cancel_request,
            commands::relaunch_in_safe_mode,
            commands::finish_shutdown,
            // The
            // three native actions this application grants itself, each named after what it does
            // and each taking a validated target rather than a path from the webview.
            commands::reveal_path,
            commands::open_external,
            commands::platform_capabilities,
            updater::check_for_update,
            updater::install_update,
            updater::cancel_update,
            system::system_info,
            system::save_diagnostic_report,
            system::choose_save_path,
        ])
        .on_window_event(|window, event| {
            // The frontend intercepts `CloseRequested`, flushes every dirty model, and writes the
            // clean marker through the typed bridge before allowing the close. Cancelling the
            // dispatcher on that first, preventable event would race and defeat that flush; only
            // tear owned work down after the window was actually destroyed.
            //
            // Ending the process here is required, not implied: this is a single-window
            // application with no menu-bar/background presence, and Tauri's own default —
            // matching ordinary macOS convention for apps that legitimately keep running with no
            // open window — does *not* end the process once its one window closes. Without an
            // explicit call every quit path left a real, windowless orphan process behind
            // indefinitely — confirmed on a real build, not inferred (no
            // LilyPond/Guile child or owned task may leak; the whole application process outliving
            // its only window is the same failure one level up). See the `std::process::exit`
            // call below for why it, specifically, rather than `AppHandle::exit`.
            if matches!(event, tauri::WindowEvent::Destroyed) {
                let app_handle = window.app_handle();
                if let Some(state) = app_handle.try_state::<AppState>() {
                    state.shutdown();
                }
                // Not `AppHandle::exit`: measured on a real build to only *request* a
                // termination the run loop was not reliably acting on — the process stayed alive,
                // windowless, indefinitely, with tracing placed immediately after the call
                // confirming it returned rather than ending the process. `state.shutdown()` above
                // has already synchronously requested cancellation of every owned task (it does
                // not itself wait for their completion, and does not need to: cancellation is a
                // request, not a promise of already-stopped work, the same distinction the design
                // draws for shutdown generally), so nothing further needs the event loop's
                // cooperation. `std::process::exit` is unconditional and immediate.
                std::process::exit(0);
            }
        })
        .build(tauri::generate_context!())
        .unwrap_or_else(|error| {
            tracing::error!(%error, "the application failed to start");
            std::process::exit(1);
        })
        .run(|app_handle, event| {
            // Runtime exit requests use the same close/flush barrier as AppKit termination
            // (native_termination on macOS) and the window's own close control.
            if let tauri::RunEvent::ExitRequested { api, .. } = event {
                api.prevent_exit();
                if let Some(window) = app_handle.get_webview_window("main") {
                    if let Err(error) = window.close() {
                        tracing::warn!(%error, "could not reissue a close request on ExitRequested");
                    }
                }
            }
        });
}
