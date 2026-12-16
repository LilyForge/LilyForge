# `lilyforge`: the desktop shell, the `ls` domain, adding a panel slot, a command, or a setting

`apps/lilyforge` is the desktop IDE: a Tauri v2 window around a React/TypeScript frontend, with
everything below the [`lilybridge`](lilybridge.md) boundary staying in Rust. What it holds:

| Area | What it is |
|---|---|
| The shell | Window, transport, stores, design system, dockable panels, the panel registry and nav rail, layout presets, the icon system |
| The editor | Monaco wired to `lilyls` through a thin `ls` domain, and a virtualised Project Explorer |
| Builds | The Build Manager, Output and Problems panels, the command registry and palette, keybindings, the Settings dialog, notifications |
| The preview | Multi-page virtualised SVG, fluid zoom/pan, bidirectional point-and-click |
| The grob tools | The Grob Inspector, Geometry Overlay, Property Viewer and Override Generator |
| The debugger | Collisions, Spacing, the Scheme Console, the Explanation display, the Metadata Explorer, workspace search/replace |
| Quality | The `StatusChip`/evidence vocabulary, the accessibility audit, the visual-regression harness, the `e2e/` suite |

This page covers the mechanics every one of those is built on: the shell, the `ls` translation
pattern, and worked examples for the day something needs one more LSP method, one more panel, one
more command, or needs to know exactly how a `CoreConfig` field becomes a form field with no code of
its own.

---

## The shape of the app

```text
src-tauri/              Rust — depends on lilybridge and lilyls only
  src/main.rs             window creation, AppState, clean shutdown, the artifact URI scheme (220)
  src/state.rs             the Dispatcher, the EventBus, the LanguageServer, the heartbeat
  src/commands.rs          two #[tauri::command]s — see "Why commands.rs exists" below
  src/ls_domain/           the ls translation layer — see below
  capabilities/default.json  the ACL
  tauri.conf.json          window config, CSP

src/                     TypeScript, strict
  bridge/                  client.ts — the ONLY module allowed to import @tauri-apps/api
  stores/                  typed zustand stores over bridge DTOs — no decisions
  editor/                  Monaco, the ls transport/client/providers, tabs, sync — see below
  explorer/                the Project Explorer
  build/                   Build Manager, Output, Problems                             (210)
  commands/                the registry, the palette, keybindings                      (210)
  settings/                the JSON-Schema-driven Settings form                        (210)
  notifications/           toasts, history, copyable error dialogs                     (210)
  preview/                 artifacts, pages, point-and-click                           (220)
  grob/ grob-inspector/    hit-testing and the Inspector                               (230)
  overlay/                 the Geometry Overlay layers and legend                      (230)
  property-viewer/         the snapshot table and the provenance chain                 (230)
  override-generator/      intent form, diff, verification                             (230)
  trace/ debugger/         collisions, spacing, the Scheme console, explanations       (240)
  metadata-explorer/       header/book/score, contexts, artifacts                      (240)
  search/                  workspace search and replace                                (240)
  snippets/ new-project-wizard/ trust/                                                 (240)
  design-system/           tokens, three themes, primitives, icons                     (190, 245)
  shell/workbench/         registry.ts — the one panel table; presets; focus commands   (245)
  shell/panels/            PanelHost (dockview) + the panel components
  shell/status-bar/
  app.tsx, main.tsx
```

## Why `commands.rs` exists, and re-exports `lilybridge::dispatch`

Tauri v2's ACL attributes a `#[tauri::command]` to the crate that *defines* it, not the crate that
calls it. `lilybridge::transport::tauri` defines `dispatch_request`/`cancel_request`, but
`apps/lilyforge/src-tauri` cannot register them via `tauri::generate_handler!` and have the ACL
resolve — the permission would need to name a command in `lilybridge`, and Tauri's build-time
manifest generation only ever looks at the crate being built. `src-tauri/src/commands.rs` defines
its own byte-for-byte equivalent pair instead, each a one-line forward into
`Dispatcher::{dispatch, cancel}`. A third command goes in this file, not in `lilybridge` — and needs
a matching entry in `build.rs`'s `AppManifest::commands(&[...])` and `capabilities/default.json`'s
`permissions` array, or the ACL rejects it at runtime with a "command not allowed" error, not a
compile error.

## Where the shell's own domain logic lives

`apps/lilyforge/src-tauri` depends on exactly `lilybridge` and `lilyls` — `layers.toml`'s
`[[forbidden]]` entries for `lilyforge` block every other crate mechanically, and
`cargo xtask check-layers` fails CI the moment a third one appears. That leaves nowhere in this app
for "which project was open last" or "which toolchain is active" to be computed: those questions are
answered by `crates/lilybridge/src/handlers.rs`, registered onto the shared `Dispatcher` in
`AppState::new` (`src-tauri/src/state.rs`). `lilybridge` may depend on `lilyproject`/`lilytool` for
DTO projection already, so shell-level handlers belong there, not in a new crate `lilyforge` would
otherwise need permission to reach. The Project Explorer's file tree and file operations
(`project/list-files`, `project/save-file`, `project/create-file`, …) are exactly this pattern —
`lilybridge::handlers::ShellState` holds a second, live, disk-facing `Vfs`/`Project`, kept current
by a background file watcher, rather than the app crate reaching for `lilyproject` directly.

`lilyls` is the one deliberate exception to "reach `lilybridge`, never a domain crate directly":
Monaco's LSP connection has to reach a real `LanguageServer`, and routing that through
`lilybridge` (which must never depend on `lilyls` — see below) would mean either duplicating
`lilyls`'s translation inside `lilybridge` or `lilybridge` gaining a dependency it is chartered
never to have. `src-tauri/src/ls_domain/` is where that one, named exception lives.

## The `ls` domain: translating LSP into `LanguageServer` calls

`src-tauri/src/ls_domain/` registers one `Dispatcher` handler per LSP method Monaco needs, each
doing exactly one thing: deserialise the JSON params into `lsp_types`' own request type, call the
matching `lilyls::LanguageServer` method, serialise the result back. `lilybridge` itself never
depends on `lilyls` — this translation lives entirely in the application crate, the one place
`layers.toml` permits it.

**Two macros are the whole pattern.** `register_thin!` (for a `LanguageServer` method that takes
a `&CancellationToken`) and `register_thin_no_token!` (for the six that do not — `lilyls`'s own
choice, `crates/lilyls/src/{rename,outline,links,hints,siginfo,actions}.rs`) each expand to
exactly: deserialise, call, serialise. There is no third shape, on purpose — a handler that needed
to filter a result, reorder it, or decide anything beyond that translation could not be written
with either macro, which is what makes `cargo xtask check-ls-handlers` able to prove thinness
mechanically (every `ls/*` registration is either one of these two macro calls, or one of exactly
two named, line-bounded hand-written exceptions for lifecycle and document sync) rather than
relying on review alone.

### Worked example: adding a new LSP method

Say `lilyls` grows `textDocument/typeDefinition` (hypothetical). Adding it end to end:

1. **Nothing changes in `lilyls` or `lilybridge`** — the method already exists as a typed
   `LanguageServer` method by hypothesis; this domain only translates.
2. **One line in `src-tauri/src/ls_domain/mod.rs`**, inside `register_ls_handlers`, alongside the
   other navigation methods:

   ```rust
   register_thin!(
       dispatcher,
       state,
       "ls/textDocument/typeDefinition",
       type_definition,
       lsp_types::TypeDefinitionParams
   );
   ```

   (`register_thin_no_token!` instead, if `LanguageServer::type_definition` does not take a
   `&CancellationToken` — check the method's own signature, not this page, since `lilyls` decides
   that per method.)
3. **Run `cargo xtask check-ls-handlers`** — it will report the new method registered and thin;
   nothing to fix if the line above is the whole change.
4. **One method on `LspClient`** (`apps/lilyforge/src/editor/lsp/LspClient.ts`), the same shape
   every other method there already has:

   ```ts
   typeDefinition(params: lsp.TypeDefinitionParams): Promise<lsp.Location[] | null> {
     return this.#connection.sendRequest('textDocument/typeDefinition', params);
   }
   ```

   Note the bare LSP method name here, not `ls/`-prefixed — `LilyBridgeMessageTransport.ts` adds
   that prefix once, centrally, for every outgoing request.
5. **A Monaco provider**, if Monaco has one for this capability
   (`apps/lilyforge/src/editor/lsp/providers.ts`) — convert Monaco's call shape to the LSP
   request, convert the response back. `positions.ts`'s `toLspPosition`/`fromLspRange` etc. handle
   the 0-based/1-based translation every provider needs; nothing here does UTF-8/UTF-16 encoding
   conversion, since this client is always UTF-16 (`docs/POSITION-ENCODING.md` §3).
6. **Tests**: one `ls_domain_thin.rs` test comparing the dispatcher's response to a direct
   `LanguageServer` call over an identically-constructed fixture (`tests/ls_domain_thin.rs`'s own
   module doc explains why one representative per macro is a real, non-redundant proof rather than
   a sampling gap — every handler built with the same macro is mechanically identical code).

On the frontend side, the equivalent rule is ADR-0004 (**the GUI makes no decisions**), enforced
two ways:

- **Mechanically, in part**: `eslint.config.js`'s `no-restricted-syntax` heuristic flags common
  decision shapes (a multi-branch `if`/`switch` deriving a new value from DTO fields) inside
  `src/stores/` and `src/shell/`. It is a heuristic, not a proof — it catches the obvious cases,
  not every possible one.
- **By review, for the rest**: a store holds exactly the shape its bridge call returns and exposes
  setters; a component formats a DTO field for display (a date, a byte count, a translated label)
  but never branches on one to decide *what happened*. If a component needs to know whether a
  toolchain check failed versus never ran, that distinction is a field the Rust side already
  computed (`ToolchainDto`'s own status enum, not a frontend `if (error) ... else if (!data) ...`
  reconstruction of it).

## The project-opening lifecycle

`project/restore-session` reopens whichever project `lilyproject::session::RecentProjects` last
recorded. That covers "the app remembers what you had open," but not the general lifecycle: opening
a project the shell has never seen before, or switching away from the one that is currently open.
That is additive, beside `restore-session` rather than a reshaping of it:

- **`project/open { path }`** (`crates/lilybridge/src/handlers.rs::handle_project_open`) — opens
  `path` for real and replaces whichever project was live. Unlike `restore-session`, a path that
  fails to open is a real `BridgeError`, not a silent "nothing restored": the user just picked this
  path, so a failure is real, actionable information, not routine degradation. A directory opens
  directly (manifest-less directories included — `lilyproject::model::Project::open`'s own
  synthetic-manifest support, unchanged); a standalone `.ly` file opens its *parent* directory as
  the project and reports the file back as `active-file`, since `Project::open` has no single-file
  mode and inventing one there would be a domain change nothing needs.
- **`project/close`** — releases the live project and every piece of session state that named it,
  without opening another one in its place.
- **`project/recent`** — every entry `lilyproject::session::RecentProjects` still remembers (it
  was recording on `restore-session`'s own path, and `project/open` also calls
  `RecentProjects::record` — `Open Recent`'s data source).
- **`ls/reset-workspace { root }`** (`apps/lilyforge/src-tauri/src/ls_domain/sync.rs::LsState::
  reinitialize_workspace`) — the one `ls` method with no LSP-specification counterpart. A second
  `ls/initialize` cannot rebind `LanguageServer` to a different workspace: `initialize` refuses a
  second call outright (`ServerError::AlreadyInitialized`), and `shutdown` leaves the session in
  `ShuttingDown`, not `Uninitialized`. This method swaps in a fresh `LanguageServer` and replays the
  same `initialize`/`initialized` handshake — still a thin translation, not new LSP behaviour, just
  invoked from here instead of `ls/initialize`'s own registration. `useLspSession.ts` calls this
  unconditionally, including for the very first project of a session, so there is exactly one
  lifecycle path rather than two that have to agree.

**What a switch tears down**, all inside `handle_project_open`/`handle_project_close` unless noted:
the previous `LiveProject` (its `Drop` stops the file watcher — the same teardown path a normal
process exit already used, not a second one built for this), the Build Manager's queue/history
(`BuildSessionState::reset`, cancelling anything still in flight via `Scheduler::cancel`), the
retained point-and-click/preview state (`PreviewState::clear`), and, on the frontend
(`src/project/projectLifecycle.ts::performOpenProject`/`performCloseProject`), every open Monaco
tab (`useTabsStore.closeAll`), live diagnostics (`useDiagnosticsStore.clear`), and the preview
panel's own session (`usePreviewStore.clear`) — the Build Manager store instead **refetches**
(`useBuildStore.refresh`), since the backend's own reset already made the queue/history empty and
refetching is how every other store already learns of a server-side change, not a second, ad hoc
"clear" that could drift from what the server actually did.

**Unsaved-buffer confirmation** on a switch or close is entirely a frontend concern — the backend
has no notion of "dirty," only Monaco's model does. `requestOpenProject`/`requestCloseProject`
(`projectLifecycle.ts`) check `useTabsStore`'s own `isDirty` across every open document before
proceeding; if anything is dirty, they raise a pending switch on `useProjectSwitchStore` instead of
acting immediately, and `ProjectSwitchDialog` (mounted once in `Shell.tsx`, the same "always-mounted
host reacting to a store" pattern `SettingsDialog`/`NotificationsHost` already use) is what a
command's `run()` — with no hook context of its own — actually shows to the user.

**GUI entry points**, all routed through the same `requestOpenProject`/`requestCloseProject`: the
Command Palette (`Project: Open Folder`/`Open File`/`Open Recent`/`Close`, see "Adding a command to
the registry" above for why these use `ideOnlyReason`), the empty-state buttons
`EditorAreaPanel.tsx` renders when no project is open, and `Open Recent`'s own dialog
(`src/project/OpenRecentDialog.tsx`, fetching `project/recent` fresh every time it opens). The
native picker itself is `src/bridge/dialog.ts` — the one module permitted to import
`@tauri-apps/plugin-dialog`, mirroring `bridge/client.ts`'s own "one module calls into Tauri" rule
(`docs/CONVENTIONS.md` §2), enforced by the same `eslint.config.js` `no-restricted-imports` list.

## Adding a panel slot, step by step

Twelve panels are registered today — Explorer, Editor, Preview, Output/Problems, Build, Grob
Inspector, Collisions, Spacing, Scheme Console, Explanation, Metadata and Search. They all come from
one table, so adding a thirteenth is a matter of editing that table rather than four hand-kept
lists:

1. **Register the panel in `shell/workbench/registry.ts`**, not directly in `PanelHost.tsx`
   (`docs/UX-UI.md`): add one `WorkbenchPanelDescriptor` to `WORKBENCH_PANELS` — id, an existing
   `titleKey` (or a new, statically-extractable one), the `commandId` the `focusCommandId` helper
   derives, a `WorkbenchGroup` (`project`/`authoring`/ `inspection`/`debugging`), a
   `defaultLocation`, and an optional icon (resolved by name through `design-system/icons.ts`, never
   a direct `lucide-react` import). This is the *only* place a panel's title/group/icon is decided —
   `NavRail`, the Command Palette's "Focus: …" commands, and `registry.test.ts`'s own drift check
   all read this one table. Then:
   - Add the matching Dockview placement to `shell/workbench/layout.ts`'s `DEFAULT_PANEL_LAYOUT`
     (an `id` + an `AddPanelPositionOptions`, chained onto an already-placed panel's own id).
   - Add the panel's React component to `PanelHost.tsx`'s `PANEL_COMPONENTS` map, wrapped in the
     existing `withBoundary(area, Component)` helper. A dev-time check in that file throws
     immediately if this map's keys and `WORKBENCH_PANELS`'s ids ever drift apart — a new panel in
     one and not the other fails loudly, not silently, the first time the app runs in development.
2. **Give it a store**, if it needs bridge-backed state, under `src/stores/`, following the
   existing stores' shape exactly: the store holds the DTO, a loading/error status, and setters —
   no derived decision logic (see above).
3. **Wire any new bridge methods** the panel needs on the Rust side first — either as a new
   `lilybridge` handler (if the answer is shell-level, like the existing four) or, more likely for
   real editor/preview/debugger content, as new DTOs and dispatcher methods the relevant domain
   crate backs directly. This is normal `lilybridge` domain work — see [that page](lilybridge.md)
   for adding a DTO domain — not something specific to the shell.
4. **Style it** with this design system's tokens and primitives (`src/design-system/`) — never a
   one-off colour or spacing value. If an existing primitive does not fit, extend or add one there,
   verified against the same WCAG contrast test and `axe-core` pass every existing primitive has.
5. **Persist anything about its layout** through `layoutStore`'s existing opaque `LayoutState`
   blob (backed by `lilyproject::session::SessionState`'s `layout` field) rather than inventing a
   new persisted field — `dockview`'s own `toJSON()`/`fromJSON()` already captures a new panel's
   position and size with no code change on this app's part.
6. **Test it** the way every existing panel and primitive is tested: Vitest + Testing Library for
   behaviour, `axe-core` for one component in isolation if it introduces new interactive
   structure, and by hand in the running dev build for anything jsdom's absent layout engine
   cannot exercise (see the note on `Tree`/`Table` below).

## Adding a command to the registry

Every user-invokable action registers once, with a stable id, a label and a handler
(`src/commands/registry/index.ts`'s `Command` interface). The Command Palette and keybinding
configuration both read this one registry — neither wires a keyboard shortcut of its own, which is
the entire reason a registry exists rather than each feature owning its own `addEventListener`.

The label is the command's English name. What a person reads is `commandTitles.<id>` in each
locale, with the id's dots written as hyphens (`commands/commandLabel.ts`); a new command needs
that entry in English and Italian, and `commandLabel.test.tsx` fails without it.

**Every command reachable from the palette needs a real `lilyforge` CLI equivalent** (ADR-0004's
rule, which `registerDefaultCommands.test.ts` enforces mechanically: `CLI_EQUIVALENTS` must name
exactly the same ids `DEFAULT_COMMANDS` does, no more and no fewer). This is what keeps IDE-only
actions — theme switching, panel visibility — out of the palette: they have no `lilyforge`
subcommand to point at, so they stay ordinary UI (the existing `ThemeSwitcher` dropdown), never a
registered `Command`.

**The one documented exception: `Command.ideOnlyReason` (`commands/registry/index.ts`).** The
project-opening lifecycle needs genuine Command Palette entries — `Project: Open Folder`,
`Project: Open File`, `Project: Open Recent`, `Project: Close`
(`commands/registerProjectCommands.ts`) — for actions that are not merely *missing* a CLI equivalent
today, but structurally *cannot have one*: a native OS file/folder dialog has no headless analogue
at all (the CLI already takes a path as a plain argument; it does not "open a dialog"), and "the
project currently open" is not a concept the CLI's one-shot process model has anywhere to keep
between commands. Forcing a fake `CLI_EQUIVALENTS` entry for either would document something untrue;
omitting the commands would leave the IDE with no discoverable way to open a project at all.
`ideOnlyReason: string` is the escape hatch: set it, state concisely *why* no CLI equivalent exists,
and `registerProjectCommands.test.ts` checks only that the string is non-empty — same mechanical
enforcement as `CLI_EQUIVALENTS`, applied to the smaller set of commands where the rule's own
premise (a CLI analogue could exist) does not hold. Keep new IDE-only commands in their own file
with their own such test, the way `registerProjectCommands.ts` does, rather than folding them into
`DEFAULT_COMMANDS` — that keeps `registerDefaultCommands.test.ts`'s "every entry names a real
`lilyforge` invocation" assertion meaningful for the commands it actually applies to.

**The check spans every module: `commands/commandCoverage.test.ts`.** There are several command
files (default, file, project, toolchain/target, navigation), and checking only one would let a
command be registered with neither a CLI equivalent nor a stated reason it has none — exactly the
drift the rule exists to prevent. That test asserts, over the whole registry, that each command
satisfies **exactly one** of the two: it names a real `lilyforge` invocation, or it says why no
headless analogue can exist. Both is a mistake too — if a command has an equivalent, the reason
saying it cannot have one is false, and the reason is what a reviewer reads. It also asserts that
every entry in an equivalence table names a command that actually exists, which is how two stale
`target.*` entries written ahead of their commands were once found.

Worked example: adding "Build: Open Cache" (hypothetical — `lilyforge build cache list` exists,
`build/cache-list` does not yet as a bridge method):

1. **A bridge method first**, if the command needs one — this is normal `lilybridge` domain work
   (see [that page](lilybridge.md)), not something specific to the command system. Skip this step
   for a command that only needs client-side state (`settings.open` is exactly this: it only flips
   `useSettingsUiStore`).
2. **A store method**, if the command drives a bridge call, following every other store's own
   shape — `useBuildStore`'s own `run`/`cancel`/`loadToolchains` are the pattern to copy.
3. **One entry in `DEFAULT_COMMANDS`** (`src/commands/registerDefaultCommands.ts`):

   ```ts
   {
     id: 'build.openCache',
     label: 'Build: Open Cache',
     category: 'Build',
     run: async () => {
       const client = getCurrentBridgeClient();
       if (!client) return;
       await useBuildStore.getState().loadCacheEntries(client);
       useCacheUiStore.getState().open();
     },
   }
   ```

   `run()` reads `bridge/currentClient.ts`, never a prop or a hook argument — a `Command` has no
   component tree to receive one from, and that module's own doc explains why this is the one
   sanctioned escape hatch rather than a pattern to reach for elsewhere.
4. **One entry in `CLI_EQUIVALENTS`**, in the same file: `'build.openCache': 'lilyforge build
   cache list'`. `registerDefaultCommands.test.ts` fails the moment these two lists disagree,
   either direction.
5. **A default keybinding is optional** (`defaultKeybinding: 'mod+shift+k'`, say) — pick one that
   does not collide with an existing default; `commands/keybindings/logic.test.ts`'s
   `findConflict` is what the Keybindings settings screen calls at rebind time, but nothing checks
   two *defaults* against each other automatically, so check `DEFAULT_COMMANDS` by eye.
6. **Nothing else** — the palette, the keybinding listener (`useGlobalKeybindings`) and the
   Keybindings settings list all read the registry reactively; a command registered once is
   immediately reachable from all three.

## How a setting reaches the Settings dialog

What a setting *means* comes from the backend: `settings/schema` serves the JSON Schema of
`lilybridge::config::WorkbenchConfig`, and `lilybridge::config::applies_when` states, per key,
whether a change takes effect now, at the next build or after a restart — a Rust test fails when a
key in the schema has no entry. How a setting is *presented* — its category, label, help and control
— is `src/settings/registry.ts`'s, because a Rust field's documentation comment is not a label a
person should read. `registry.test.ts` reads the backend's table and fails when a setting has no
registry entry or an entry names a setting that no longer exists.

**Adding a setting** is therefore two edits: the Rust field (with its `applies_when` entry), and its
`registry.ts` entry. Until the second exists, the setting still appears — in **Other**, with a
control `src/settings/jsonSchema.ts` infers from its schema, and anything that walker has not seen
before degrades to a read-only display rather than breaking the dialog.

**Origin display** (which layer — default, user, workspace, project, runtime — supplied the
value shown) is not computed by the form either: `SettingsDto.origins` already carries it,
resolved by `lilycore::config::Resolution::origins()` before the DTO ever reached the frontend.
The form only looks up the dotted key in that already-resolved list.

**Validation** happens before anything is written: `settings/set` previews the merged resolution
at the `Runtime` layer first, and refuses with `lilycore::config`'s own validation message if the
preview reports a problem for that key — the frontend never guesses at what is valid, and a
rejected value never reaches the user's configuration file.

## The CSP, and what would need to change it

`tauri.conf.json`'s CSP is `default-src 'self'`, with `script-src 'self'` and no `unsafe-eval`
anywhere, mirrored byte-for-byte in `index.html`'s `<meta>` tag so that a plain-browser
`npm run dev` session (no Tauri host) sees the same restriction a packaged app would. Two
directives are wider than the default, each for a stated reason:

- **`style-src 'self' 'unsafe-inline'`** — the component libraries the shell uses write inline
  styles for layout, which is what `dockview` and `react-aria-components` do to position and size
  things.
- **`connect-src`** additionally allows `lilyforge-artifact:`, WKWebView's explicit
  `lilyforge-artifact://localhost` origin, and `http://lilyforge-artifact.localhost` — the preview's
  custom URI scheme for fetching build artifacts, which is how an SVG page reaches the preview
  without routing megabytes through the IPC channel. It is deliberate and documented rather than
  incidental.

**The Monaco/LSP integration needs no widening at all**: `LspClient` routes every `ls/*` request
through the same `BridgeClient`/Tauri-IPC path every other domain uses, never a local socket of its
own.

If a future panel genuinely needs a different source, that is a deliberate change to make in
`tauri.conf.json` and `index.html` together, verified again by `scripts/security-audit.mjs` — never
a silent widening.

## Testing this app

- `cargo test --package lilyforge` — `tests/dispatch_pipeline.rs` (the Tauri IPC transport
  exercised end to end over `tauri::test`'s mock runtime) and `tests/ls_domain_thin.rs` (every
  representative `ls/*` handler's response compared against a direct `LanguageServer` call over an
  identically-built fixture).
- `cargo xtask check-ls-handlers` — the mechanical thinness proof `check-layers`' own CI job runs
  alongside.
- `cd apps/lilyforge && npm test` — Vitest + Testing Library + `axe-core`: every store, every
  primitive, the panel shell's docking/persistence/corrupt-fallback behaviour, one whole-shell
  `axe-core` pass, the LSP position-conversion math, the tabs store's open/dirty/split/dispose
  logic, and the Explorer's flat-list-to-tree builder — all pure logic, tested without mounting a
  real Monaco instance in jsdom; the command registry and keybinding-conflict logic, the JSON-Schema
  walker, the build log/diagnostic merge helpers, and a real keyboard-driven Command Palette
  interaction test (open, filter, run, close) — `Shell.axe. test.tsx` is what caught a genuine
  infinite-render-loop regression in the registry's reactive hook before it shipped (a fresh array
  returned from a `zustand` selector on every call, fixed with `zustand/react/shallow` — see
  `commands/registry/index.ts`'s own doc for the mechanism).
- `crates/lilybridge`'s own test suite includes a real-`lilypond`-backed end-to-end test
  (`starting_a_build_transitions_from_queue_to_history_with_a_real_outcome`) driving `build/run`
  through the full queue→running→history transition against an actual toolchain, not a mock.
- `npm run audit:security` — a real Playwright/Chromium check: zero outbound network requests
  during a normal session, and a genuinely CSP-blocked injected `<script>`.
- `npm run test:visual` — the deterministic Playwright visual-regression suite
  (`playwright.config.ts` + `tests/visual/`), screenshotting `harness.html`'s mocked-`BridgeClient`
  scenarios (`src/test/harness/`). Presentation only, never proof of domain correctness — see
  `docs/UX-UI.md` §8 for the exact distinction from a real desktop pass. Update a baseline
  intentionally with `npm run test:visual:update`, never to silence an unreviewed diff.
- **What is not automated**: `Tree`/`Table`'s 50,000-row virtualization claim. jsdom has no layout
  engine, so `Virtualizer` never reaches the steady state an automated assertion could check
  reliably; the real numbers (36 mounted rows, 235–238 DOM nodes, measured in a real Chromium
  browser) are recorded in those components' own test files rather than asserted by a jsdom test
  that could not actually prove them. Follow that precedent — record a manually-measured number
  honestly — rather than writing a jsdom assertion that would pass for the wrong reason.

**Three more layers of testing:**

- **Per-panel `axe-core` coverage** (`shell/panels/debuggerPanels.axe.test.tsx`): the whole-shell
  `Shell.axe.test.tsx` pass above only ever renders whichever tab `dockview` left active in a tabbed
  group's default layout — it does **not** exercise every panel that group contains, since
  `dockview` mounts a tabbed group's other tabs lazily, only once a user actually clicks them. A
  panel added to an existing tabbed group (as the debugger panels were, alongside Build/Grob
  Inspector) needs its own direct render in this file to actually get `axe-core` coverage — render
  it with no `BridgeClientProvider`/`LspClientProvider` at all (both context hooks default to
  `undefined` with no provider, so this checks the same honest "no client yet" empty state a fresh
  launch shows), then assert zero violations the same way `Shell.axe.test.tsx` does. A dialog that
  renders `null` when closed (`TrustConfirmationDialog`, `NewProjectWizardDialog`) needs its own
  store forced into an "open" state first — see that test file's own
  `useTrustConfirmationStore. setState(...)`/`useNewProjectWizardStore.setState({ isOpen: true })`
  calls for the pattern.
- **`npm run i18n:status`** (`i18next-cli status`, no locale argument) — exits non-zero if *any*
  secondary locale has fewer translated keys than the primary `en` one; this is the check that
  makes "the `it` locale is complete" a verified fact rather than a claim, and the one to add a new
  secondary locale's own CI job to, the day this project ships a third language. Distinct from
  `i18n:extract:check`, which only proves extraction is up to date against source — it says
  nothing about whether a *second* locale file has caught up with a first one's own key additions.
- **`e2e/`, at the workspace root** — a `tauri-driver` suite, entirely separate from this app's own
  `npm test`: it drives the real, compiled desktop binary through WebDriver, the one place anything
  in this repository exercises genuine Tauri IPC rather than `tauri::test`'s mock runtime
  (`tests/dispatch_pipeline.rs`, above) or a browser preview against the Vite dev server with no
  Tauri host at all. `tauri-driver` itself supports Linux and Windows only, never macOS — see
  `e2e/README.md` for exactly what that means for where a contributor can actually run it;
  [`docs/DESKTOP-SUPPORT.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/DESKTOP-SUPPORT.md) records where it has run and with which result.
