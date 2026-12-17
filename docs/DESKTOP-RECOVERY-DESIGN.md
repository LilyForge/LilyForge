# Desktop recovery design

> **Purpose**: define ownership, persistence and threat handling for unsaved desktop source.
> **Audience**: desktop, bridge and project maintainers.

## Ownership and startup order

Monaco owns the live text model. TypeScript observes model generations, debounces ordinary edits
for 500 ms, and sends complete snapshots through typed `recovery/*` bridge requests. Rust alone
decides identity, base fingerprints, disk relationship, retention, quarantine and durable state.
The journal lives in the platform application-data directory, never in a project.

Startup is ordered as follows:

```text
RecoveryService::start
  -> inspect previous marker
  -> atomically write running marker
  -> scan recovery status
  -> restore the ordinary project session
  -> enable the Recovery Centre
```

The final barrier prevents a recovery action racing the asynchronous creation of a session's
Monaco models. `--safe-mode` suppresses automatic project/layout restoration while leaving the
bridge, editor, normal file operations and recovery status available.

## Persisted resources

| Resource | Location | Owner | Failure isolation |
|---|---|---|---|
| Recovery entries | app data `recovery/entries/<opaque-id>.json` | `lilyproject::recovery` | entry quarantined independently; one of a newer schema is left in place, unlisted |
| Lifecycle marker | app data `recovery/session.json` | `lilyproject::recovery` | marker quarantined, state becomes unknown |
| Recent projects | app data `recent-projects.json` | `lilyproject::session` | file quarantined, empty fallback |
| Project session/layout | project `.lilyforge/session.json` | `lilyproject::session` | file quarantined, default session |
| Settings | platform config directory | `lilycore::config`/bridge settings | resource-local fallback |
| Toolchain/cache state | platform cache directory | owning Rust domain | cache is non-authoritative |

Quarantine uses a sibling `.broken-<unix-ms>` name and preserves the malformed input. Project
source is outside every reset or quarantine scope.

## Journal schema and limits

Schema 1 stores one full UTF-8 snapshot per buffer: opaque stable BLAKE3-derived id, project root,
relative/canonical/display paths, BLAKE3 base-byte fingerprint, model generation, BOM and line
ending, capture time, application version, full text and disposition. Full snapshots avoid delta
reconstruction failure. A field added to the entry raises the schema number: an older build refuses
unknown fields, and only the number tells it that the entry is newer rather than damaged.

- per entry: 8 MiB;
- total retained bytes: 128 MiB;
- entries: 200;
- deferred retention: 30 days;
- ordinary debounce: 500 ms.

Writes use a same-directory temporary file, file flush, atomic replace and directory flush on Unix.
Per-file locks, process-monotonic generations and saved/discard tombstones prevent a late
concurrent or debounced write from replacing a newer entry or resurrecting resolved state. A stale
save completion cannot remove a recovery generation created while that save was in flight. Buffers
retain independent identities; the short capacity-and-replace section is serialized to enforce the
global bound.

The first snapshot also records whether its base file was present, missing or inaccessible. This
keeps a newly created empty file distinguishable from an originally missing file even though both
have the same empty-byte fingerprint.

On a native close request the frontend prevents the first close, flushes every dirty Monaco model,
and asks Rust to replace the running marker with a durable clean marker. Only after both operations
succeed does it reissue the close; owned dispatcher work is cancelled after the window is actually
destroyed. A flush failure leaves the window open and the running marker unclean.

## Threats and fault points

| Threat | Control |
|---|---|
| process kill/power loss | running marker is written at startup; clean is written only after shutdown flush |
| torn snapshot or save | injected pre-write/post-write/pre-replace/post-replace tests prove old-or-new bytes |
| late async generation | monotonic generation check and tombstone |
| disk changed since edit base | Rust classifies `changed`; UI never chooses a winner |
| one malformed entry | quarantine only that entry and continue scanning siblings |
| missing/inaccessible project | preserve entry and allow explicit export |
| source disclosure | no text in ordinary logs/reports; journal stays local |
| E2E backdoor in release | embedded WebDriver dependency and registration are feature-gated by `e2e` |

Safe mode ignores the ordinary cache tree and uses a process-isolated cache directory; recovery
and platform data remain available while automatic project/session restoration is suppressed.

## Native application termination

On macOS, AppKit asks `applicationShouldTerminate:` for Command-Q, the native Quit menu, Dock
termination and quit Apple events. The desktop shell preserves Tauri's delegate and adds this
method in a same-size subclass ([ADR-0014](adr/0014-native-termination-barrier.md)). It cancels the
native termination request and requests an ordinary close of the main window. The event loop stays
available for the existing frontend recovery flush, session persistence and clean marker.

`finish_shutdown` then destroys the window; the `Destroyed` handler cancels owned work and ends the
process. A failed close request cancels native termination. This does not save project files or
change the bounded shutdown fallback policy. Forced termination and process crashes still rely on
the continuously written journal, rather than on a shutdown callback.

## Recovery actions

Restore replaces the relevant Monaco model and leaves it dirty. It never calls the save bridge.
Export writes an explicitly selected copy. Compare loads the recovered text (`recovery/read`) and,
when the entry's original project is open, the current disk text (`project/read-file`), and
renders them read-only, side by side; nothing is written and nothing is fetched until the user
opens the comparison for that one entry. Defer retains the entry. Discard requires a second
action. A normal durable save supplies the current model generation; only after the source replace
succeeds may Rust resolve the matching journal entry.

## Repeated-crash detection and the Safe Mode relaunch route

`SessionMarker` additionally tracks `consecutive_unclean_starts`: `RecoveryService::start` sets it
to the previous marker's count plus one whenever the previous marker was still `Running` (an
unclean exit), and to zero otherwise; `mark_clean` always resets it to zero, so a completed clean
shutdown — ordinary or a Safe Mode relaunch — breaks the streak. `RecoveryStartup::
should_suggest_safe_mode` is true at `SAFE_MODE_SUGGESTION_THRESHOLD` (3) consecutive unclean
starts, while not already in safe mode itself. `recovery/status` exposes both the raw count and
the computed suggestion so the frontend never re-derives the threshold.

This is a deliberate approximation of "repeated startup failure": it counts consecutive unclean
*exits*, not confirmed startup crashes specifically (which would need an additional "reached the
interactive workbench" signal nothing else needs). A user who quits mid-session through a real crash
three times in a row sees the same suggestion a genuine startup-crash loop would produce; both are
exactly the situation Safe Mode exists to help with.

The Recovery Centre surfaces this as a **Start in Safe Mode** button. Its handler calls the
`relaunch_in_safe_mode` Tauri command — pure process lifecycle (`std::env::current_exe` plus
`std::process::Command::spawn`, no domain logic, registered in `apps/lilyforge/src-tauri` exactly
like `dispatch_request`/`cancel_request`) — which spawns a second copy of the same installed binary
with `--safe-mode`, then requests an ordinary native window close for the current process. That
request reaches the existing native-close-request handler unchanged, so the ordinary bounded
flush/save/mark-clean sequence below still runs for the process being replaced.

## Bounded shutdown

The native close handler races its flush/save/mark-clean sequence against a 2 s bound
(`docs/PERFORMANCE.md`'s shutdown target). On timeout it closes the window anyway and warns the
user, rather than leaving the application unclosable: recovery entries are already durably
journalled continuously (the 500 ms per-buffer debounce), so a timeout can only cost the last,
still-debouncing edit and the final clean marker — the running marker simply stays unclean, exactly
as a real crash would leave it, and Recovery Centre opens on the next launch. This is the "preserve
recovery state and report incomplete cleanup at the next start" fallback.

Builds are cancelled explicitly and first, by `AppState::shutdown` calling `ShellState::
cancel_active_builds` before the dispatcher's own root cancellation: a build's cancellation token
is deliberately independent of the dispatcher root (so an ordinary build outlives unrelated request
cancellation), which means nothing else would reach a running LilyPond/Guile process tree on
ordinary window close. Before this call existed, closing the window during an active build left
that process running past shutdown — a real orphan, not a hypothetical one, proven and closed by
`shutdown_cancels_active_builds_and_leaves_no_orphan_process` in `crates/lilybridge/src/
handlers.rs`, which kills a genuinely hanging Guile evaluation and asserts the real OS process is
gone via `pgrep`, not just that in-memory bookkeeping cleared.

### The process itself would not exit — three findings from a real build, not from documentation

Before these fixes, no quit path on macOS actually ended the process: the window disappeared but a
real, windowless `lilyforge-desktop` kept running indefinitely (`ps` proved it, repeatedly, across
both the raw `cargo build` executable and a real code-signed `.app` bundle) until force-killed.
Chasing this on a real build, not by reading Tauri's documentation, surfaced three distinct
findings, each fixed separately:

1. **Closing the last window does not end a Tauri process on macOS by itself.** This matches
   ordinary macOS convention (an app may legitimately keep running with no open window) but is
   wrong for a single-window utility IDE with no Dock/menu-bar presence to reopen from. Fix:
   `main.rs`'s `on_window_event` now ends the process itself once the window is actually
   `Destroyed`.
2. *(Closed since, by the native termination barrier described above and in
   [ADR-0014](adr/0014-native-termination-barrier.md). What follows is the finding as it was made.)*
   **`Cmd+Q` does not reach any of `CloseRequested`, `Destroyed` or `ExitRequested`** in this Rust
   event loop at all — a real trace of every `RunEvent` this app receives, captured across a full
   `Cmd+Q` from a real build, went straight from ordinary input events to a bare `RunEvent::Exit`
   with none of the three in between. macOS routes `Cmd+Q` through a native termination path this
   version of Tauri does not surface as a cancelable Rust event the way it does the red close
   button, `Cmd+W` or `File > Close Window`. A defensive `ExitRequested` handler remains in
   `main.rs`'s `.run()` closure in case some other path (or a future Tauri version, or Windows/
   Linux) does reach it, but on the measured macOS behavior today, **`Cmd+Q` does not run the
   frontend's flush/save/mark-clean sequence.** This is a genuine, disclosed, bounded-impact
   limitation, not a silently accepted one: recovery entries are already continuously journalled
   (the same 500 ms debounce), so the only real costs are the last sub-debounce edit and an
   unnecessary `Unclean` marker (and therefore an unnecessary Recovery Centre open) on the next
   launch — never a lost buffer. Closing it fully would need intercepting this at the native
   `NSApplicationDelegate` layer, which has not been done; it is recorded here and in
   [DESKTOP-SUPPORT.md](DESKTOP-SUPPORT.md) as follow-up work, and accepted as a carried-forward limitation
   (`docs/DESKTOP-SUPPORT.md`).
3. **`tauri::AppHandle::exit()` does not synchronously end the process.** The first fix used it from
   the `Destroyed` handler; a trace statement placed immediately after the call printed anyway, on a
   real build, proving the call returned rather than ending the process — the process was still
   running, windowless, indefinitely afterward. It requests a termination the run loop was not
   reliably completing on its own on this platform/version. Fixed by calling `std::process::exit(0)`
   directly instead: unconditional, immediate, and — because `state.shutdown()` runs first in the
   same handler and only *requests* cancellation of owned work rather than awaiting its completion
   (the same distinction shutdown draws generally) — correct without needing the event loop's
   further cooperation.

A fourth, related finding shaped the interface rather than needing a workaround: the frontend used
to call the ordinary, cancelable `window.close()` a *second* time to reissue the close after its
own flush completed, expecting the second `CloseRequested` to fall through the frontend's own
`allowClose` guard into the native default. On a real build this was unreliable — the window could
stay open indefinitely even though the flush had already durably succeeded (`recovery/
mark-clean-shutdown` had already landed and the session marker already read `Clean`). A dedicated
`finish_shutdown` command (`apps/lilyforge/src-tauri/src/commands.rs`) calls Tauri's non-cancelable
`Window::destroy` directly instead, so once the frontend has decided to close there is no second,
ambiguous round trip through the same listener — see `apps/lilyforge/src/bridge/windowLifecycle.ts`
for the resulting `requestNativeClose` (start the cancelable sequence) versus `finishShutdown`
(end it, unconditionally) split.

## Validation split

The macOS embedded-provider smoke suite and a real kill/relaunch recovery scenario were executed on
21 August 2026. The larger native/VoiceOver matrix remains recorded scenario by scenario in
[DESKTOP-SUPPORT.md](DESKTOP-SUPPORT.md), with the Windows and Linux runs that followed.

The canonical driver is `@wdio/tauri-service` 1.3.0 with
`tauri-plugin-wdio-webdriver` 1.3.0's embedded provider. This was selected from the current Tauri
WebDriver guide and verified against real WKWebView. The service's diagnostic still probes for the
legacy external `tauri-driver`; that warning is non-fatal in embedded mode.

Primary references consulted on 21 August 2026:

- <https://v2.tauri.app/develop/tests/webdriver/>
- <https://webdriver.io/docs/desktop-testing/tauri/>
- <https://github.com/tauri-apps/tauri-plugin-wdio>
