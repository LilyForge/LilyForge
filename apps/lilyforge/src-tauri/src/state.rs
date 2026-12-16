// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared application state: constructed exactly once, at start-up, and handed to Tauri's own
//! managed-state mechanism — never rebuilt per command.

use std::sync::Arc;

use lilybridge::bus::EventBus;
use lilybridge::dispatch::Dispatcher;
use lilybridge::dto::platform::PlatformCapabilitiesDto;
use lilybridge::handlers::{
    register_grob_handlers, register_shell_handlers, ShellDirs, ShellState,
};
use lilycore::vfs::{CaseSensitivity, OsFileSystem, Vfs};
use lilyls::ServerConfig;

use crate::ls_domain::{self, LsState};

/// How many events [`EventBus`] buffers per subscriber before it starts coalescing
/// (`docs/BRIDGE-PROTOCOL.md` §6). 256 comfortably outruns what the application produces — the
/// heartbeat, editor events and build progress — without holding an unbounded backlog for a webview
/// that has stopped reading.
const EVENT_BUS_CAPACITY: usize = 256;

/// How often the event bus's heartbeat publishes on `$/heartbeat`
/// (`docs/BRIDGE-PROTOCOL.md` §6), so the frontend can tell "quiet because nothing is happening"
/// from "the connection died."
const HEARTBEAT_INTERVAL: std::time::Duration = std::time::Duration::from_secs(15);

/// Everything constructed once at application start and shared for the process's lifetime.
pub(crate) struct AppState {
    /// Routes every `dispatch_request` IPC call. Registered with every handler the application has;
    /// a domain capability with no registered handler yet answers `method-not-found`, honestly,
    /// rather than being faked.
    pub(crate) dispatcher: Arc<Dispatcher>,
    /// Forwarded to the frontend as Tauri events by
    /// [`lilybridge::transport::tauri::spawn_event_forwarder`].
    pub(crate) events: Arc<EventBus>,
    /// The same [`ShellState`] `dispatcher` was registered against, held here **too** — additively,
    /// not a second instance — so `main.rs`'s `lilyforge-artifact://` custom URI- scheme protocol
    /// handler can reach [`ShellState::read_artifact_bytes`] directly. That handler is registered
    /// on the `tauri::Builder` chain, before `.manage(app_state)` runs, so it needs its own
    /// `Arc<ShellState>` captured into its closure rather than reaching through Tauri's
    /// managed-state extractor the way `commands::dispatch_request` does — see `main.rs` for where
    /// this field is read.
    pub(crate) shell_state: Arc<ShellState>,
    /// The `ls` domain's one `LanguageServer`, for the application's one open workspace
    /// (constructed once, not per request, and kept independent of
    /// `lilybridge::handlers::ShellState`'s own, disk-facing project index).
    #[allow(
        dead_code,
        reason = "read through `ls_domain`'s registered handlers, not directly"
    )]
    pub(crate) language_server: Arc<LsState>,
    /// Keeps the heartbeat task alive for the life of the application; dropping it would stop the
    /// heartbeat silently, which is exactly the ambiguity `$/heartbeat` exists to prevent.
    heartbeat: tokio::task::JoinHandle<()>,
}

impl AppState {
    /// Resolve the platform directories, build the dispatcher and register this shell's handlers.
    ///
    /// # Errors
    ///
    /// If the platform configuration/cache/data directories cannot be determined at all — in
    /// practice, no home directory and no `LILYFORGE_CONFIG_DIR`/`LILYFORGE_CACHE_DIR` override.
    /// A missing LilyPond installation or a project that fails to (re)open are not failures of
    /// this constructor: they are ordinary, reportable outcomes of the handlers themselves
    /// (`lilybridge::handlers`'s own module documentation).
    pub(crate) fn new() -> anyhow::Result<Self> {
        let dirs = ShellDirs::discover()
            .map_err(|error| anyhow::anyhow!("cannot resolve platform directories: {error}"))?;

        let events = Arc::new(EventBus::new(EVENT_BUS_CAPACITY));

        let mut dispatcher = Dispatcher::new();
        let safe_mode = std::env::args().any(|argument| argument == "--safe-mode");
        let shell_state = Arc::new(ShellState::new_with_options(
            dirs,
            Arc::clone(&events),
            safe_mode,
            env!("CARGO_PKG_VERSION"),
        ));
        register_shell_handlers(&mut dispatcher, &shell_state);
        // `grob`/`geometry`/`trace`, additive alongside the
        // handlers above — same `ShellState`, no new managed state.
        register_grob_handlers(&mut dispatcher, &shell_state);
        // The product-completion domains, each in its
        // own `lilybridge::domain` module and each registered the same additive way.
        lilybridge::domain::toolchain::register_toolchain_handlers(&mut dispatcher, &shell_state);
        lilybridge::domain::target::register_target_handlers(&mut dispatcher, &shell_state);
        lilybridge::domain::catalog::register_catalog_handlers(&mut dispatcher, &shell_state);
        lilybridge::domain::docs::register_docs_handlers(&mut dispatcher, &shell_state);
        lilybridge::domain::snippet::register_snippet_handlers(&mut dispatcher, &shell_state);
        lilybridge::domain::theme::register_theme_handlers(&mut dispatcher, &shell_state);
        lilybridge::domain::transform::register_transform_handlers(&mut dispatcher, &shell_state);
        lilybridge::domain::generate::register_generate_handlers(&mut dispatcher, &shell_state);
        lilybridge::domain::playback::register_playback_handlers(&mut dispatcher, &shell_state);
        lilybridge::domain::artifact::register_artifact_handlers(&mut dispatcher, &shell_state);
        lilybridge::domain::manifest::register_manifest_handlers(&mut dispatcher, &shell_state);
        lilybridge::domain::platform::register_platform_handlers(&mut dispatcher, &shell_state);

        // What this application's own `capabilities/default.json` actually grants
        //. Declared here rather than assumed by `lilybridge`, so a transport
        // with no native side reports nothing granted — which is true for it — and so changing the
        // grant file and changing this statement are one edit apart, in one crate.
        shell_state.set_platform_capabilities(PlatformCapabilitiesDto {
            reveal: true,
            open_external: true,
            export: true,
            // Printing is the documented external route: hand the file to the system application
            // and print from there. No desktop platform exposes printing headlessly, and a control
            // that appeared to print directly would be a lie about what happens.
            print: true,
        });

        // A real, `OsFileSystem`-backed `Vfs` — not the fixture-only `Vfs::in_memory()` every test
        // uses — with no workspace root bound yet; `ls/initialize`'s own `workspace_folders`
        // (D1) is what opens one, the normal LSP way, once the frontend has a project to send.
        let ls_vfs = Vfs::new(
            Arc::new(OsFileSystem),
            CaseSensitivity::default_for_platform(),
        );
        let language_server =
            ls_domain::new_ls_state(ls_vfs, ServerConfig::default(), Arc::clone(&events));
        ls_domain::register_ls_handlers(&mut dispatcher, &language_server);

        let heartbeat = events.spawn_heartbeat(HEARTBEAT_INTERVAL);

        Ok(Self {
            dispatcher: Arc::new(dispatcher),
            events,
            shell_state,
            language_server,
            heartbeat,
        })
    }

    /// Final teardown after the frontend has flushed recovery state and durably marked the
    /// session clean: cancel every remaining in-flight request rather than let the process exit
    /// out from under it.
    ///
    /// Builds are cancelled explicitly, first: a build's [`lilybridge::handlers::ShellState`]
    /// cancellation token is independent of the dispatcher's root token by design (so an ordinary
    /// build keeps running while unrelated requests are cancelled), which means the dispatcher's
    /// own shutdown below does not reach a running LilyPond/Guile process tree on its own. Without
    /// this call, closing the window during an active build left that process running as an orphan.
    pub(crate) fn shutdown(&self) {
        self.shell_state.cancel_active_builds();
        self.dispatcher.shutdown();
        self.heartbeat.abort();
    }
}
