# `apps/lilyforge` — the desktop IDE

**Status**: feature-complete for the first release. The shell, the editor, the Build Manager,
Output/Problems panels, a Command Palette with configurable keybindings, the Settings dialog and
notifications, the score preview — multi-page, virtualised SVG rendering with fluid zoom/pan and
bidirectional point-and-click — the Grob Inspector, Geometry Overlay, Property Viewer with on-demand
trace evidence, and Override Generator, the typographic debugger — collisions, spacing/break
analysis, a Scheme console, and evidence-bound explanations — and the authoring and proofreading
tools: the documentation browser, snippets, transformations, generated projects and playback. A
musician can write, build, see the engraved score, inspect why any grob looks the way it does down
to real trace evidence, generate and verify an override, and diagnose a collision or spacing problem
— all without leaving the application.

It is one coherent workbench, measured through the deterministic workload corpus and baseline in
[`docs/PERFORMANCE.md`](../../docs/PERFORMANCE.md): a single panel-metadata registry
(`shell/workbench/registry.ts`) backs a compact `NavRail` discovery/focus mechanism, three explicit
layout presets (Authoring/Inspection/Debugging), a `StatusChip`/`EvidencePresentation` vocabulary
replacing five independently-duplicated badge implementations, and a deterministic Playwright
visual-regression harness. See [`docs/UX-UI.md`](../../docs/UX-UI.md) for the full audit and design
record, the visual target the
performance work kept intact while profiling the real desktop application.

## What it is

The LilyForge desktop IDE: a Tauri v2 shell around a React/TypeScript frontend. It **owns
presentation and interaction, and no decision**
([ADR-0004](../../docs/adr/0004-logic-in-rust.md)): every computation happens in Rust, in the
domain crates below the [`lilybridge`](../../docs/BRIDGE-PROTOCOL.md) boundary; the frontend
formats values for display and draws what it is handed. See
[`docs/ARCHITECTURE.md`](../../docs/ARCHITECTURE.md) §3.11 for the full charter.

## Layout

```text
apps/lilyforge/
├── src-tauri/                 Rust — depends on lilybridge and lilyls only, nothing else
│   ├── src/main.rs             window creation, state, clean shutdown, the lilyforge-artifact://
│   │                            custom URI-scheme protocol registration
│   ├── src/state.rs             AppState: the Dispatcher, the EventBus, the LanguageServer, the heartbeat,
│   │                            a retained Arc<ShellState> for the protocol handler to reach
│   ├── src/commands.rs          two thin #[tauri::command]s + artifact_protocol_response, the
│   │                            plain, Tauri-runtime-free function the protocol handler delegates to
│   │                            (unit-tested with no running Tauri process at all — see its own doc)
│   ├── src/ls_domain/           the `ls` dispatcher domain — thin LSP translation (see its own module doc)
│   │   ├── mod.rs                 register_thin!/register_thin_no_token! macros + every thin handler
│   │   ├── lifecycle.rs           initialize / initialized / shutdown
│   │   └── sync.rs                didOpen/didChange/didClose + the debounced diagnostics publish
│   ├── tests/ls_domain_thin.rs  proves the `ls` domain is a pure translation
│   ├── capabilities/default.json  the ACL: core:default plus exactly these two commands — unchanged by
│   │                            the preview's custom protocol, which is not part of the command ACL at all
│   └── tauri.conf.json          window config, restrictive CSP — connect-src now also allows
│                                lilyforge-artifact: and http://lilyforge-artifact.localhost
└── src/                        TypeScript, strict
    ├── bridge/                   client.ts (the one invoke()/listen() module) + BridgeContext.tsx
    ├── stores/                   typed zustand stores over bridge DTOs — no decisions
    ├── editor/
    │   ├── monaco/                 setup.ts (worker + language registration), theme.ts, Editor.tsx,
    │   │                           language/lilypond.monarch.ts (the fallback tokenizer)
    │   ├── transport/               LilyBridgeMessageTransport.ts — the vscode-jsonrpc reader/writer
    │   │                            pair adapting BridgeClient to a real MessageConnection
    │   ├── lsp/                     LspClient.ts (one method per ls/* capability), providers.ts
    │   │                            (Monaco↔LSP provider adapters), diagnostics.ts, positions.ts,
    │   │                            useLspSession.ts + LspClientContext.tsx
    │   ├── tabs/                    tabsStore.ts, TabBar/EditorGroup/SplitPane.tsx
    │   └── sync/                    fileSync.ts (open/save/reload), ConfirmDialog.tsx, EncodingStatus.tsx
    ├── explorer/
    │   ├── tree/                    ProjectExplorer.tsx, buildFileTree.ts, decorations.tsx
    │   └── operations/               fileOps.ts, RowActions.tsx, PromptDialog.tsx
    ├── build/                    the Build Manager, Output and Problems panels
    │   ├── manager/                BuildManagerPanel.tsx — start/queue/cancel/history/auto-build
    │   ├── output/                  OutputPanel.tsx, logLines.ts (file:line:column detection)
    │   ├── problems/                ProblemsPanel.tsx, diagnosticsMerge.ts, buildMarkers.ts
    │   │                            (Monaco-marker sync), applyFix.ts
    │   └── statusPresentation.ts   the one place "warnings are not a failure" is decided for display
    ├── commands/                 the command registry, palette and keybindings
    │   ├── registry/                Command, registerCommand/getCommands/useCommandRegistry
    │   ├── palette/                 CommandPalette.tsx — fuzzy search (fuzzysort), keyboard-driven
    │   ├── keybindings/              format.ts, logic.ts (conflict detection), useGlobalKeybindings.ts,
    │   │                             KeybindingsSettings.tsx
    │   └── registerDefaultCommands.ts  every command exposed here has a documented CLI equivalent
    ├── settings/                 the Settings dialog
    │   ├── registry.ts              how each setting is presented: category, label, help, control
    │   ├── jsonSchema.ts            the small JSON-Schema-subset walker schemars actually emits
    │   └── SettingsDialog.tsx       settings + keybindings, in one imperatively-opened dialog
    ├── notifications/            toasts, history centre, copyable error dialogs
    ├── preview/                  the score preview
    │   ├── artifacts/              fetchArtifact.ts — the custom-protocol hot path + dispatcher fallback,
    │   │                           the one file exempted from the workspace-wide fetch() ban
    │   ├── pointclick/              svgAnchors.ts (structural anchor identification), pointClickActions.ts
    │   │                           (the two pointclick/* requests + click→source), usePointClickSync.ts
    │   │                           (debounced cursor→highlight)
    │   ├── pages/                   virtualization.ts (pure layout math), remapScrollPosition.ts (the scroll remap),
    │   │                           PreviewPage.tsx (one fetched, inlined page), PreviewPages.tsx (the
    │   │                           virtualised continuous/single-page container)
    │   ├── previewStore.ts          zoom/fit-mode/layout-mode/sync-toggle/highlight state — the
    │   │                           documented exception to "stores hold exactly bridge-DTO shapes"
    │   └── PreviewPanel.tsx         picks the build to show, hosts the toolbar, wires everything together
    ├── i18n/                     i18next; en locale; extraction via i18next-cli
    ├── design-system/
    │   ├── tokens/                spacing/typography/radii/elevation + the WCAG contrast checker
    │   ├── themes/                light, dark, high-contrast + ThemeProvider/ThemeSwitcher
    │   └── primitives/            Button, Input, Select, Tabs, Tooltip, Menu, Dialog, Tree, Table
    ├── shell/
    │   ├── panels/                PanelHost (dockview + the ls session), EditorAreaPanel, SidebarPanel,
    │   │                           BottomPanel (Output/Problems tabs + the build-diagnostics marker sync)
    │   ├── layout/                (persistence logic lives in stores/layoutStore.ts)
    │   └── status-bar/            toolchain, theme switcher, encoding, notification history button
    ├── bridge/currentClient.ts   a non-hook mirror of the live BridgeClient, for commands
    ├── app.tsx                    root: bridge connection, error boundary, theme provider
    └── main.tsx
```

## Running it

```bash
# Rust half alone (no Node needed):
cargo build --package lilyforge

# The full application, dev mode (requires Node; installs the Tauri CLI's own prerequisites —
# on Linux, WebKitGTK and friends, see .github/workflows/ci.yml's `frontend` job):
cd apps/lilyforge
npm install
npm run tauri -- dev

# The frontend alone, in a plain browser (no Tauri backend — every bridge call degrades
# honestly to its error state, which is a real and useful way to work on layout/theming):
npm run dev
```

Packaging, code signing and installers are the packaging step's job, not this one's.

## Frontend checks

```bash
cd apps/lilyforge
npm run typecheck        # tsc -b --noEmit, strict + noUncheckedIndexedAccess
npm run lint              # eslint, including the invoke()-outside-bridge and domain-logic heuristics
npm test                  # vitest run — 158 tests: stores, primitives, docking, i18n, a11y, LSP
                           #   position math, the tabs store, the Explorer's tree builder, the
                           #   command registry/keybinding conflict logic, the JSON-Schema walker,
                           #   the build log/diagnostic merge helpers, and the Command Palette's
                           #   own keyboard-driven open/filter/run flow
npm run i18n:extract:check  # fails if extraction would change the committed en locale
npm run i18n:lint           # hard-coded-string heuristic
npm run build               # tsc -b && vite build
npm run audit:security      # real-browser network + CSP audit against the production build
```

`audit:security` needs a Chromium binary the first time: `npx playwright install chromium`.

## Why the Rust crate is named differently from its directory

The Cargo package is `lilyforge`, built at `apps/lilyforge/src-tauri`; its binary is
`lilyforge-desktop`, not `lilyforge` — that name is already `apps/lilyforge-cli`'s (the command a
user types, per [`docs/CLI.md`](../../docs/CLI.md)), and Cargo defaults an unnamed `[[bin]]` to
the package name, which would collide with it in `target/debug/`. `tauri.conf.json`'s
`productName` ("LilyForge") is what a user actually sees; the binary's file name on disk is not
user-facing.

## The two Rust dependencies, and why exactly these two

`apps/lilyforge/src-tauri` depends on exactly `lilybridge` (the wire protocol, and every domain
capability that is not LSP) and `lilyls` (the editor's own, named, charter-permitted exception —
`docs/ARCHITECTURE.md` §3.11) — plus `lilycore` for shared vocabulary types every layer uses
directly. `layers.toml`'s `[[forbidden]]` entries for `lilyforge` enforce the rest mechanically, and
`cargo xtask check-layers` fails CI the moment a third domain crate appears.

`lilyls` is driven only through `src/ls_domain/`, a thin, verified translation layer — see that
module's own doc for the full design, and `cargo xtask check-ls-handlers` (run in CI alongside
`check-layers`) for the mechanical enforcement: every `ls/*` handler is either a
`register_thin!`/`register_thin_no_token!` macro call (thin by construction) or one of the two
hand-written lifecycle/sync exceptions, each under a stated line bound.

## The editor

- **Monaco, no CDN.** Bundled via `monaco-editor`'s own npm package plus Vite's native
  `?url`-suffixed worker import (`src/editor/monaco/setup.ts`) — not a third-party bundling
  plugin. Every `vite-plugin-monaco-editor-*` package on the registry assumes `esbuild` is always
  resolvable from a Vite install (true through Vite 7, false since Vite 8 moved to Rolldown) and,
  once that is worked around, still mis-resolves this `monaco-editor` version's own `exports` map
  the same way a naive `esm/vs/...` subpath import does — `vite.config.ts`'s own comment has the
  full story of both failures and the fix (the public subpath omits `esm/vs/`, which the map
  itself adds). Verified CDN-free by `npm run audit:security` with an active editor session.
- **The `ls` transport.** `src/editor/transport/LilyBridgeMessageTransport.ts` adapts
  `vscode-jsonrpc`'s reader/writer duplex onto `BridgeClient`'s request/response-with-events shape
  — not `monaco-languageclient`: its current major version requires `@codingame/monaco-vscode-api`,
  a full VS Code workbench simulation with (at the time of writing) real moderate-severity
  DOMPurify advisories in its language-pack sub-dependencies, for capability this app does not
  need (it drives Monaco's own provider APIs directly, never a VS Code extension host).
- **DOMPurify.** Monaco sanitises hover text with a copy of DOMPurify inside its own package, older
  than the version it declares, so `npm audit` can be clean while the old copy ships.
  `vite.config.ts` replaces it with the `dompurify` in `package.json`, and `npm run perf:bundle`
  fails if any other copy is in the bundle.
- **Position encoding.** Always UTF-16 for this client (`docs/POSITION-ENCODING.md` §3 — Monaco's
  own model indexes in UTF-16 code units, matching LSP's mandatory default); `ls/initialize`'s
  negotiation still runs, honestly, it just always lands there. Stated rather than left for a
  reader to wonder whether UTF-8 support was forgotten.
- **Every language-server capability is wired**: completion, hover, diagnostics (pushed via
  `ls/textDocument/publishDiagnostics`, debounced server-side, no second frontend debounce),
  navigation, semantic tokens (legend read from `initialize`'s own response, never hard-coded),
  formatting (document/range/on-type), code actions, rename (with prepare), folding/selection
  ranges, document links, inlay hints, signature help. `workspace/symbol` has no standalone-Monaco
  provider surface to attach to (`registerWorkspaceSymbolProvider` is a VS Code workbench command,
  not part of the editor's own API) — `LspClient.workspaceSymbols` still exists for a future
  symbol-search UI.
- **Editing workflow**: tabs and groups (`src/editor/tabs/`), a horizontal/vertical two-pane split
  sharing one Monaco model per open file, open/save/reload through `project/read-file`/
  `project/save-file` (never a direct filesystem call), external-change detection via
  `project/file-changed` with a real reload-vs-keep-mine conflict dialog, unsaved-buffer
  confirmation on close, undo/redo (Monaco's own per-model stack, alive as long as the model is —
  which is as long as any group still has the file open), and a status-bar line-ending control
  that converts through Monaco's own `setEOL` live and through `lilycore::text::
  convert_line_endings` on save — never a hand-rolled string replace on either side.
- **Project Explorer** (`src/explorer/`): the design system's virtualised `Tree` primitive over
  `FileTreeDto`, refetched on every `project/file-changed` event (cheap, and immune to a hand-
  merged incremental patch drifting from the backend's own index); VCS and entry-point decorations;
  create/rename/delete through the `project/*-file` bridge methods; a per-row actions button rather
  than a right-click-only menu (a real, disclosed gap — see *Known follow-ups*).

## Opening and switching projects

`project/restore-session` reopens whichever project was last recorded. Opening a project the shell
has never seen before, or switching away from the one open now, is additive to it:

- **`Project: Open Folder`/`Project: Open File`** (Command Palette, or the empty-state buttons the
  editor area shows when no project is open) invoke the native OS dialog (`src/bridge/dialog.ts`,
  the `@tauri-apps/plugin-dialog` plugin — the one module permitted to call it, mirroring
  `bridge/client.ts`'s own rule) and send the chosen path through `project/open`. A folder opens
  directly, including a manifest-less one (`lilyproject`'s existing synthetic-manifest support); a
  standalone `.ly` file opens its parent directory as the project and is opened as the initial tab.
- **`Project: Open Recent`** lists every project `lilyproject::session::RecentProjects` remembers
  (`project/recent`), fetched fresh each time the dialog opens.
- **`Project: Close`** releases the open project back to the empty state.
- **Unsaved changes are confirmed first**, exactly like closing a dirty tab: switching or closing
  with a dirty buffer open raises a confirmation dialog rather than silently discarding it.
- **A switch tears down cleanly**: the previous project's file watcher, Build Manager queue and
  history, retained preview/point-and-click state, diagnostics, and every open Monaco tab, then
  reinitialises the `ls` domain's `LanguageServer` against the new workspace
  (`ls/reset-workspace` — a second `ls/initialize` cannot rebind an already-initialized session).
  See `docs/book`'s developer guide, "The project-opening lifecycle," for the full breakdown of
  what gets cleared and where.
- **These four palette commands have no CLI equivalent by nature** (a native file dialog, an
  in-process "currently open project" the CLI's one-shot process model has no analogue for) — they
  use `Command.ideOnlyReason` rather than a fabricated `CLI_EQUIVALENTS` entry; see the developer
  guide's "Adding a command to the registry" section.

## The Build Manager, Output/Problems, Command Palette, Settings, Notifications

- **Build Manager** (`src/build/manager/`): start a build (full/preview/check, mirroring
  `lilyforge build`'s own flags exactly — nothing is possible here that is not possible
  headlessly), a live queue with per-entry progress and cancel, history with a succeeded/failed
  filter expandable to the full outcome, and auto-build-on-save. Toolchain selection is
  deliberately **read-only**: `lilyforge build` itself has no `--lilypond` override flag, so this
  panel lists what `build/toolchain-list` reports without offering a per-build override the
  backend has no capability for — see `BuildManagerPanel.tsx`'s own module doc.
- **Output panel** (`src/build/output/`): the running build's log if one is queued or in flight,
  else the most recent finished build's, virtualised through the design system's `Table` primitive,
  filterable by stream (stdout/stderr) and a text heuristic over level, searchable, with
  `file:line:column` references opened in the editor at that exact position. Renders whichever
  elision marker the source already carries — a live `BuildLogDto.elided` count, or the elision line
  already written into a finished build's own `outcome.log` — never truncates on its own.
- **Problems panel** (`src/build/problems/`): every diagnostic merged from the exact same
  live-analysis-plus-build stream Monaco's own markers render (`diagnosticsMerge.ts`) — "one
  source of diagnostic truth, two presentations." A build's own diagnostics are additionally fed
  onto Monaco's marker API under a distinct owner (`buildMarkers.ts`), so a build-only diagnostic
  (a rejected `-d` option, say) shows in the editor gutter too, not only in this panel. Grouped by
  file or severity, filterable by severity and source component, click-to-navigate, and an inline
  quick fix that applies the identical edits Monaco's own lightbulb would (`applyFix.ts` — the same
  `model.pushEditOperations` primitive, not a second "apply this fix").
- **Command registry, palette, keybindings** (`src/commands/`): every user-invokable action
  registers once (`registry/index.ts`) with a stable id, a label and a handler; the Command Palette
  (`palette/CommandPalette.tsx`) fuzzy-searches it (`fuzzysort` — see `docs/DEPENDENCIES.md` §7)
  and shows each command's current keybinding; keybindings are user-remappable
  (`keybindings/KeybindingsSettings.tsx`) with conflict detection that always asks before
  overwriting, never silently. Six default commands ship (`registerDefaultCommands.ts`), each with
  a documented `lilyforge` CLI equivalent — `registerDefaultCommands.test.ts` cross-checks the
  list mechanically, which is what keeps IDE-only actions (theme switching, panel visibility) out
  of the palette: they have no CLI equivalent to name.
- **Settings** (`src/settings/`): a form generated entirely from `lilycore::config::CoreConfig`'s
  own JSON Schema (`settings/schema`) — `jsonSchema.ts` walks `$ref`/`$defs`, `oneOf`-of-`const`
  enums, nullable strings, numbers and booleans; anything else degrades to a read-only key/value
  display rather than crashing. Each field shows its resolved value and origin layer
  (`SettingsDto.origins`); a rejected value is shown inline, at the field, with the schema's own
  validation message (`settings/set` validates before writing, never silently coerces). Every
  field currently shows a restart-required notice — no `lilycore::config::ConfigHandle` is
  instantiated anywhere in this application yet, so nothing hot-applies today; see
  `SettingsForm.tsx`'s own module doc for exactly what that means and where the boundary actually
  is (read from the real code, not assumed).
- **Notifications** (`src/notifications/`): non-invasive toasts (`role="status"`, never a modal,
  auto-dismissing for info/warning, staying until acknowledged for a genuine failure), a history
  centre reachable from the status bar, and a one-action "copy details" button carrying the
  complete error chain for a genuine failure — never for a build that only warns
  (`docs/BUILDS.md`'s own exit-code distinction, verified in `statusPresentation.test.ts`).

## The score preview

`src/preview/`:

- **`preview/artifacts/fetchArtifact.ts`**: two paths to one artifact's bytes.
  `fetchArtifactViaProtocol` — the one this application uses by default — is a `fetch()` against
  `lilyforge-artifact://localhost/{handle}`, resolved entirely inside the webview by a custom
  URI-scheme protocol `apps/lilyforge/src-tauri/src/main.rs` registers directly on the
  `tauri::Builder` chain (`register_asynchronous_uri_scheme_protocol`), never touching
  `@tauri-apps/api` or the JSON envelope at all. **This is the one deliberate, documented exception
  to "no direct `invoke()` outside `src/bridge/`"** — it is not an `invoke()` call, it is a
  same-origin-scheme `fetch()` the webview itself resolves, architecturally closer to an
  `<img src="app-asset://…">` load than to IPC. `eslint.config.js` narrows its workspace-wide
  `no-restricted-globals` ban on `fetch` (`docs/NON-GOALS.md` §7) to exempt exactly this one file,
  with a comment explaining why it is not the network request that rule exists to forbid. The
  fallback path, `fetchArtifactViaDispatcher`, goes through `build/fetch-artifact` (base64-in- JSON)
  for completeness and for whichever environment has no custom protocol registered (a plain browser
  tab during development, a non-Tauri transport). A small `Map<handle, Promise<…>>` session cache
  avoids re-fetching the same page during a zoom gesture — an ordinary frontend cache of
  already-fetched text, never a second content-addressed store.

  **Why a custom URI-scheme protocol, and not the alternatives Tauri v2 offers**: the base64-in-
  JSON path was measured against the real concern — round-tripping a multi-megabyte SVG through the
  JSON envelope as a base64 string is exactly the overhead to avoid — and Tauri v2's `register_asynchronous_uri_scheme_protocol` is the documented mechanism
  for serving raw bytes to the webview outside any IPC envelope at all, gated only by the page's
  own CSP (`connect-src`), never by the `tauri.conf.json` capabilities/command ACL (a
  `register_*_uri_scheme_protocol` handler is not a `#[tauri::command]` and is not part of that
  system — verified by reading `tauri-2.11.5`'s own source, not assumed). The synchronous variant
  (`register_uri_scheme_protocol`) was rejected in favour of the asynchronous one specifically
  because `ShellState::read_artifact_bytes` performs a blocking filesystem read, which the
  asynchronous variant's own `UriSchemeResponder` lets this application move onto
  `tauri::async_runtime::spawn_blocking` rather than running inline on whatever thread the
  webview's request dispatch uses.
- **`preview/pointclick/svgAnchors.ts`**: structural, index-based identification of a rendered
  `<a>` `textedit:` anchor — walk-up-to-nearest-ancestor for click handling, count-position-in-
  document-order for both directions of `SvgRegionDto.element-index`. The one exception to "never
  read what an href says" the NFR itself names: a bare `href.startsWith('textedit:')` prefix check
  for element identification, nothing more.
- **`preview/pages/virtualization.ts`**: the pure layout arithmetic behind the multi-page
  renderer — a **dedicated, hand-written windowing approach**, not `react-aria-components`'
  `Virtualizer`/`ListLayout` (the primitive `design-system/primitives/Tree.tsx`/`Table.tsx` already
  use): that primitive assumes a fixed or precomputable row height decided once, up front, and a
  preview page's rendered height depends on live zoom/fit-mode state the user changes continuously
  during a gesture, which is not the shape `ListLayout` is built for. Only pages within the
  viewport plus a 1200px overscan are ever mounted (`PreviewPages.tsx`), regardless of page count —
  proven at the pure-function level against a synthetic 100-page fixture
  (`virtualization.test.ts`), not only asserted.
- **`preview/pages/remapScrollPosition.ts`**: the incremental-update remap — when a page count is
  unchanged (the common case), the scroll position carries over exactly; when it changes, the user's
  proportional depth through the whole document is preserved instead
  (`(page - 1 + fraction) / pageCount`, unchanged across the remap), stated honestly as an
  approximation, not a claim about where a specific edit landed — see that module's own doc for the
  precise contract.
- **No recorded artifact dimensions, so a documented placeholder-aspect-ratio tradeoff**:
  `ArtifactHandleDto` carries no width/height (`lilybuild::artifact::Artifact` never records SVG
  page dimensions), so the placeholder — shown for a page not yet fetched, so the scrollbar's
  proportions stay correct without fetching every page eagerly — uses a fixed A4-portrait guess
  (`PLACEHOLDER_ASPECT_RATIO`, `210/297`) until the real page is fetched once and its own SVG root
  is measured (`PreviewPage.tsx`, from the root's own `viewBox`/`width`/`height` — a presentation
  measurement, the same "how big is this picture" question an `<img>`'s `naturalWidth` answers,
  never a look inside the document at a note or a `transform`). Adding a real `width`/`height` to
  `Artifact`/`ArtifactKind` in Rust was considered and set aside: it would touch
  `lilybuild::artifact::confirm`'s already-tested output shape and every DTO that projects it, for a
  placeholder-accuracy improvement visible only for the first render of each page in a session.
  Recorded here as a real, deliberate scope decision, not a gap discovered after the fact.
- **`preview/PreviewPanel.tsx`**: docked to the right of the editor by default
  (`shell/panels/PanelHost.tsx`'s `previewArea`), showing the most recent Build Manager history
  entry with SVG output — the panel has no entry-point picker of its own, so exactly one preview
  target exists per project session (persisted at `stores/layoutStore.ts`'s `previewSessions['']`
  slot; see that file's own doc for the "keyed per open entry point" contract this leaves room to
  extend without a new persistence mechanism).
- **`preview/hover/`**: rest the mouse on a grob for half a second and a small card names it —
  type, context, moment, then cause and system once `grob/inspect` answers — with its box outlined
  on the page. `dwell.ts` decides when the pointer has stopped (nothing is asked of the backend
  while it moves); `useGrobHover.ts` sends one `grob/hit-test` per pause, against the build the
  preview shows, and names only the first hit; the box drawn is the one `grob/hit-test` matched.
  A build without inspection data answers empty and shows nothing. The overlay legend's "Grob info
  on hover" switch turns it off.

**Point-and-click, end to end**: see the new developer-guide page,
[`docs/book/src/developer-guide/point-and-click.md`](../../docs/book/src/developer-guide/point-and-click.md),
for every hop named from a native SVG hit to an editor jump (and back).

## The Grob Inspector, Geometry Overlay, Property Viewer and Override Generator

`src/grob/`, `src/grob-inspector/`, `src/overlay/`, `src/property-viewer/`, `src/override-generator/`.
Backed by `lilybridge`'s new `grob`/`geometry`/`trace` domains — see
`crates/lilybridge/README.md`/`crates/lilybridge/CHANGELOG.md` for the backend account, and
`docs/BRIDGE-PROTOCOL.md` §3 for the wire protocol itself.

- **`grob/grobActions.ts`**: thin `grob/hit-test`, `grob/inspect`, `grob/query`, `grob/source`
  projections, and `openGrobAtSource` (jump-to-source, reusing `editor/sync/fileSync.ts
  ::openFileAtPosition` exactly as `preview/pointclick` already does). `grob/grobId.ts`: a
  `GrobIdDto` has no single scalar identity on the wire (five fields), so every `Map`/`Set` key or
  display label goes through `grobIdKey`/`grobIdLabel` rather than being re-derived ad hoc.
- **`grob-inspector/GrobInspectorPanel.tsx`**: docked alongside the Build Manager. Picks the most
  recent history entry with a `Manifest` artifact; offers "Rebuild with Inspection" (`build/run`
  with `instrumented: true`) when there is none, per FR's own requirement that this never present
  as a plain "no grobs found" empty state. Filters by type/interface (thin `grob/query` params, no
  client-side re-filtering); results are multi-selectable, each selection loading its own
  `detail/GrobDetailView.tsx` side by side. `x-parent`/`y-parent` are rendered as two independently
  navigable fields, never collapsed into one — `docs/GLOSSARY.md`'s `reference point` entry calls
  that collapse "lying," verbatim.
- **`overlay/GeometryOverlayLayer.tsx`**: draws `groblens`'s overlay primitives in exact alignment
  with the preview, without computing a transform of its own — see that file's own module doc for
  the full mechanism (an `<svg viewBox>` sized with the exact CSS box `PreviewPages.tsx` already
  computed for the underlying page). `overlayStore.ts` holds the four independent layer toggles;
  `legend/OverlayLegend.tsx` renders them alongside a swatch. Works on every page of a multi-page
  score: `groblens::model::GrobTree::apply_svg_pages` correlates the real, 1-based page in from
  the build's own SVG output before `PreviewPages.tsx` ever mounts this layer, closing the
  page-grouping gap `docs/BRIDGE-PROTOCOL.md` §8 originally recorded here. Every primitive draws at
  the grob's real, rendered position, not the page origin: `GrobTree::apply_svg_positions`
  (`crates/groblens/CHANGELOG.md`) correlates it in from the same `SvgIndex`, closing a second,
  real bug found live while visually verifying this feature against the running app — the probe's
  `data-grob-*` tag sits on an untransformed outer `<g>`, not the positioned element itself
  (`docs/GROBLENS-PROBE.md` §6.1).
- **`property-viewer/snapshot/PropertySnapshotTable.tsx`**: the full property snapshot, each row
  expandable into `provenance/ProvenanceChainView.tsx` — fetched only on expansion, matching the
  performance budget being for *one* chain, not every property's at once. Every one of the nine
  `ContributionDispositionDto` variants is rendered with its own distinct label (never colour
  alone); an unresolved chain (`winner: null`) renders a visible banner, never a bolded guess; a
  mis-scoped contribution (`wrong-context`/`out-of-scope`) shows its own `reason` alongside the
  badge. When a chain's own `completeness` reports `unavailable` (the ordinary case: no trace was
  collected for the build this chain came from), a **"Get trace evidence"** button offers the
  on-demand path: `trace/provenance { with-trace: true }`, a real, narrowly-filtered instrumented
  rebuild scoped to exactly this grob's type/context and this one property
  (`crate::handlers::collect_trace_for_property` in `lilybridge`) — an explicit, user-initiated
  action, never automatic, since it is a real rebuild (seconds), not the plain fetch's own <150ms
  budget. `grobtrace::trace::TraceFilter`'s own design ("narrow trace for one user query") is why
  this is scoped per-property on demand rather than collected broadly on every instrumented build.
- **`override-generator/OverrideDialog.tsx`**: intent (an explicit scope picker, never inferred from
  the click — `EditIntentDto::Range` is the one variant not offered, since it needs a moment- range
  picker that does not exist yet) → `trace/propose` → `diff/DiffView.tsx` (renders
  `OverrideProposalDto.diff` verbatim, coloured only by each line's own leading character, never a
  second diff recomputed from `edits`) → `trace/verify` → `verify/VerificationStatus.tsx` (all five
  `VerificationStateDto` cases rendered honestly; the default "Apply" is disabled unless
  verification actually `Passed`, with a separately labelled "Apply anyway (unverified)" the only
  path past a `Failed`/`Inconclusive` result). `Passed` is a real, reachable state:
  `grobtrace::override_gen::verify` runs two further real, trace-collecting rebuilds (the edited
  overlay and the original source as a baseline) to confirm the target's actual post-edit value and
  that every protected non-target was left alone, rather than stopping at "it compiled." See
  `crates/grobtrace/CHANGELOG.md` for the full account. `applyProposal.ts` applies `edits` —
  exclusively, never `diff` — through Monaco's own `pushEditOperations`, one atomic entry in that
  document's existing undo stack; no second undo mechanism was built.
- **A real pipeline bug found and fixed while building this**: a bare Rust tuple (`(f64, f64)`,
  `(f64, f64, f64)`) on the `grob`/`geometry` wire silently became `unknown` in the generated
  TypeScript (`json-schema-to-typescript` cannot resolve a tuple's JSON-Schema `prefixItems` shape)
  — confirmed directly, not a hypothetical. Every coordinate is now a named `PointDto`/
  `ExtentDto`/`BuildingDto` struct instead. No other `lilybridge` domain had put a raw tuple on the
  wire, so this was the first to hit it.

## The typographic debugger

`src/debugger/{collisions,spacing,scheme-console,explanation}/`, `src/trust/`,
`src/new-project-wizard/`, `src/snippets/`, `src/metadata-explorer/`, `src/search/`. Backed by the
remaining `lilybridge` `trace` domain methods (`docs/BRIDGE-PROTOCOL.md` §3), the `project` domain's
two new-project-wizard methods (same section, "The `project` domain grows"), its one Metadata
Explorer method (same section, "The `project` domain grows again"), its atomic multi-file replace
(same section, "The `project` domain grows a third time"), and the new `ls/workspace-search`
extension (same section, "The `ls` domain").

- **`trust/`**: the first real `TrustConfirmation` dialog — `TrustConfirmationDialog.tsx`
  (`ConfirmDialog.tsx`'s own controlled pattern, mounted once in `Shell.tsx`),
  `trustConfirmationStore.ts` (a Promise-based store, not `project/projectLifecycle.ts`'s "stash a
  fixed action" pattern: a trust gate must resume an arbitrary caller's own retried request, not one
  of two known actions), `withTrustConfirmation.ts` (attempt untrusted, catch the specific refusal
  via `isTrustRefusal.ts`, prompt, retry trusted). `BuildManagerPanel.tsx` and
  `GrobInspectorPanel.tsx` both go through `withTrustConfirmation` rather than assuming trust, the
  same flow the Scheme console reuses for `trace/eval`.
- **`debugger/collisions/CollisionsPanel.tsx`**: filters mirroring `lilyforge grob collisions`'s own
  flags (page, proximity threshold, severity, axis); jump-to-grob (populates the Grob Inspector's
  own selection) and jump-to-source per participant; `responsible: null` renders as "both
  participants, no evidence assigns responsibility," never a guess.
- **`debugger/spacing/SpacingPanel.tsx`**: one panel, three modes (horizontal spacing / line breaks
  / page breaks) mirroring `lilyforge grob spacing`'s own `--breaks`/`--pages` flags on a single
  command; `ideal-distance`/`minimum-distance`/page-break `selected` render as "not observed" rather
  than a guess. A before/after comparison section (`trace/diff`) reports added/removed/moved counts
  and the policy pass/fail — never a claim about *why* one global solution beat another
  (`grobtrace::spacing::breaking`'s own rule).
- **`debugger/scheme-console/SchemeConsolePanel.tsx`**: the isolation matrix
  (`docs/SCHEME-DEBUGGER.md` §6) fetched fresh every session from `trace/platform-capability`,
  never hand-copied frontend prose; a `TextArea` primitive (new — `design-system/primitives/`,
  `Input.tsx`'s own pattern, first needed here) for the expression; evaluation is trust-gated
  through the shared `TrustConfirmation` flow, with a real, visible **cancel** action —
  `packages/lilybridge-client/src/client.ts` gained `requestCancellable` for this (`request()` is
  now defined in terms of it), since no frontend code had ever needed to cancel one specific
  in-flight bridge request before. `schemeValueDisplay.ts` renders every `SchemeValueDto` variant;
  `List`/`ImproperList` show their elements one level deep as `SchemeLeafDto` — seeing that type's
  own doc comment in `crates/lilybridge/src/dto/trace.rs` for why a second recursive level is not
  safe to generate. The breakpoint filter builder is explicitly labelled a filter over an
  already-collected dedicated debug rebuild, never presented as live-stepping the build.
- **`debugger/explanation/ExplanationPanel.tsx`**: renders `ExplanationDto`'s claim/remedy graph;
  each claim's `rule_id` links to `docs/EXPLANATIONS.md`'s catalogue, each remedy's own
  version-resolved `DocLink` (when one was found) links to the official LilyPond documentation.
  "Copy report" renders the exact same typed model as Markdown (`explanationReport.ts`) to the
  clipboard (`navigator.clipboard.writeText`, `notifications/NotificationsHost.tsx`'s own existing
  precedent) — never a second, hand-written summary.
- **`new-project-wizard/NewProjectWizardDialog.tsx`**: `Project: New From Template…` in the
  Command Palette drives `lilyproject`'s real six templates through `project/templates`/
  `project/create-from-template`; the form is exactly `TemplateVarsDto`'s three fields (title,
  composer, instrument — the last only shown for `solo`), never more. Target directory: an
  existing `bridge/dialog.ts::pickProjectFolder` pick plus a project-name field, composed
  client-side into the `into` path `instantiate` refuses if it already exists non-empty.
  Its **Custom instrumentation** tab (`AdvancedWizard.tsx`, also opened by `Project: New From
  Instrumentation…`) edits an instrumentation specification (`ensembleEditing.ts`, pure) and shows
  only what the `project/generate-*` bridge methods answer: problems, files, exact source,
  validation builds; nothing about the generated LilyPond is decided in TypeScript.
- **`snippets/`**: Snippet Manager and Quick Insert over `lilyproject::snippet`'s versioned,
  four-scope registry. Completion and explicit insertion both call Monaco's native
  `editor.action.insertSnippet`, so tabstops and the single undo operation remain Monaco's own.
  Groups and Catalogue/Override Generator follow-ups come from Rust-owned definition data; the
  frontend does not maintain a parallel hard-coded snippet list.
- **`metadata-explorer/MetadataExplorerPanel.tsx`**: `\header`/`\paper`/`\layout` fields at every
  level (file, `\book`, `\bookpart`, `\score`) and the `\book`/`\bookpart`/`\score` structure
  itself, rendered with the `Tree` primitive from `project/metadata`'s own `ProjectMetadataDto`
  (`metadataTree.ts::buildStructureTree`) — raw, unparsed field values side by side, never a
  computed "effective" merge across levels (`crates/lilybridge/src/dto/metadata.rs`'s own module doc
  explains why that resolution is deliberately not built). A second tree (`buildContextTree`)
  rebuilds the statically inferred context hierarchy from `ContextTreeDto.nodes`'s own flat,
  parent-indexed list; absent — not an empty tree — when the file's own `\version` names no line
  this app has builtin data for. The source file is always whichever tab is focused
  (`editor/sync/activeSourceUri.ts`, no picker of its own). Artifacts are read straight from
  `useBuildStore`'s already-tracked history — no new fetch. Headless equivalent:
  `lilyforge project metadata <FILE>` (`apps/lilyforge-cli/src/cmd/project.rs`), independently
  re-implementing the same parse → `ContextTree::build` walk per this codebase's established
  CLI/bridge duplication convention.
- **`search/SearchPanel.tsx`**: regex or literal search across every file the open project's own
  index lists (`ls/workspace-search`, genuinely new logic in `crates/lilyls/src/search.rs` — no
  existing lower-layer crate had ever needed to search file *content*), results grouped by file in
  the virtualised `Tree` primitive (`searchResultsTree.ts`). Replace is applied as one atomic
  `project/replace-in-files` call across every matched file at once — all-or-nothing, never a
  partial apply — with a single visible **Undo** action (`project/undo-replace`) restoring the
  exact pre-replace bytes of every file that call touched; neither goes through Monaco's own
  per-model undo, since a file a workspace-wide replace touches need not be open as a tab at all.
  Headless equivalent: `lilyforge search PATTERN [PATH] [--regex][--replace <TEXT>][--apply]` /
  `lilyforge search --undo`, which persists its own undo state as a per-file `<file>~` backup
  rather than in-session memory, since the CLI has no session to hold that in between invocations.

## Performance

The complete debug `.app` is measured on Apple M3 Max / macOS 14.8.7. The authoritative sample sets,
cold/warm definitions, profiler method and honest unmeasured rows are in
[`docs/PERFORMANCE.md`](../../docs/PERFORMANCE.md); reliability ownership and fault results are in
[`docs/RELIABILITY.md`](../../docs/RELIABILITY.md).

| Operation | Target | Measured |
|---|---|---|
| Warm application start to first paint | < 1 s | **262 ms median / 281 ms p95** in the real Tauri webview. |
| Warm application start to shell fully interactive | < 2 s | **310 ms / 324 ms**; session restore **35 ms / 36 ms**. |
| 100-page preview scrolling | p95 frame < 20 ms | **18 ms p95**, three pages mounted and 653 DOM nodes at page 100. |
| 5,000-file project open/index | < 500 ms | **501 ms / 508 ms**; reported as 1 ms over target, with no semantic shortcut. |
| Instrumented build admission / total | overhead < 5% when LilyPond dominates | **7 ms / 538 ms (1.3%)** on the small real project. |
| Grob query / detail | < 100 ms | **10 ms / 18 ms** observed through real Tauri IPC. |
| Production bundle | per-chunk and total CI ceilings | **2,090,374 B** largest chunk; **4,653,000 B** all assets. |
| Theme switch | < 100 ms, no FOUC | Verified manually: light → dark → high-contrast in the running dev build, each applying instantly via a single `data-theme` attribute write, no flash (the same custom properties are already defined for every theme in one stylesheet — see `src/design-system/themes/`). |
| Virtualised `Tree`/`Table`, 50,000 rows | Sustained scroll, bounded DOM | **Measured directly**: a standalone harness rendered `Tree`/`Table` with 50,000 synthetic rows in a real Chromium browser. At rest, 36 rows and 235–238 total DOM nodes were mounted; after jumping `scrollTop` to roughly half the content's total height, the same 36 rows remained mounted, now showing the scrolled-to items. See `src/design-system/primitives/Tree.test.tsx`/`Table.test.tsx`'s own module doc for the exact numbers and why no jsdom-based automated equivalent exists. |

Measurements of the IDE taken before that desktop baseline — what could be proven without a real
Tauri webview, and what could not — are kept as a record in
[`docs/PERFORMANCE.md`](../../docs/PERFORMANCE.md)'s appendix.

## Accessibility

Automated where jsdom's absence of a layout engine allows it:

- **Contrast**: `src/design-system/tokens/contrast.test.ts` computes the real WCAG 2.1 contrast
  ratio (not a heuristic) for every text/background and UI/background pair this design system
  renders, in all three themes, parsed directly from the theme `.css` files.
- **ARIA roles, labelling, keyboard operation**: every primitive has its own test exercising
  keyboard activation, focus management and ARIA attributes (`Button`, `Input`, `Select`, `Tabs`,
  `Tooltip`, `Menu`, `Dialog` — including focus actually returning to the trigger on close);
  `Shell.axe.test.tsx` runs `axe-core` against the assembled shell, and
  `shell/panels/debuggerPanels.axe.test.tsx` and `authoringPanels.axe.test.tsx` cover every panel
  and dialog that `dockview`'s lazy tab-mounting means the shell-level check alone never renders.
- **Reduced motion**: `design-system/tokens/tokens.css` has a real
  `@media (prefers-reduced-motion: reduce)` rule.
- **`it`/`en` locale parity**: a full, human-translated `it` locale, 100% coverage verified by
  `npm run i18n:status`, with a `LocaleSwitcher` in the status bar.
- **Full account, including what remains genuinely unverified** (no physical screen-reader
  hardware in this environment — see [`docs/ACCESSIBILITY.md`](../../docs/ACCESSIBILITY.md) for
  exactly what that limits and what a real VoiceOver/NVDA/JAWS/Orca pass should focus on).

## Known follow-ups, recorded rather than hidden

- **The end-to-end suite uses WebdriverIO's embedded Tauri provider**, not a direct `tauri-driver`
  scaffold. Its automation endpoint is compiled only with Cargo feature `e2e`. See `e2e/README.md`,
  and [`docs/DESKTOP-SUPPORT.md`](../../docs/DESKTOP-SUPPORT.md) for where it has run and with which result.
- **No physical screen-reader hardware is available in this environment**. `axe-core`'s static
  analysis and the automated keyboard/focus tests are real coverage, but a genuine VoiceOver/
  NVDA/JAWS/Orca pass — how something actually gets *announced*, not only whether its markup is
  structurally correct — has not been performed and cannot be performed here. See
  `docs/ACCESSIBILITY.md` §4 for exactly what this leaves unverified and where a real pass should
  focus first.
- **Cancellation is wired for superseded interactive request classes.** `LspClient` forwards
  Monaco's cancellation token for code actions and inlay hints; `LilyBridgeMessageTransport`
  retains the corresponding `BridgeClient.requestCancellable()` closure and forwards
  `$/cancelRequest` to that exact bridge request. Project lifecycle and workspace search also own
  cancellation plus stale-generation suppression. The complete stress/fault matrix is in
  [`docs/RELIABILITY.md`](../../docs/RELIABILITY.md).
- **The Project Explorer has no right-click context menu**, only the always-visible per-row
  actions button (`src/explorer/operations/RowActions.tsx`) — a complete substitute for the same
  actions, not a placeholder, but real right-click support (and drag-to-move, `project/move-file`
  already exists as a bridge method with no UI wired to it yet) is left for later.
- **`workspace/symbol` has no Monaco provider to attach to** — `registerWorkspaceSymbolProvider`
  is a VS Code workbench command, outside the standalone editor's own API surface.
  `LspClient.workspaceSymbols` exists for a future symbol-search command palette.
- No new automated tests exercise `Editor`/`EditorGroup`/`SplitPane`/`ProjectExplorer` as mounted
  components (real Monaco + jsdom interaction is more involved than it has been worth so far) —
  their pure logic (`tabsStore`, `buildFileTree`, LSP position math) is unit-tested, and the three
  acceptance-criteria scenarios were driven end to end through a real browser instead (see this
  README's own performance section for what that run measured).
- **The Build Manager's "cancel" palette command cancels every queued/running build**, not one
  specific entry — the per-entry cancel button in the panel itself targets a specific id; the
  palette command (which has no entry to point at) cancels the whole queue instead of not existing
  at all. A more targeted "cancel the most recent" heuristic was considered and rejected as more
  surprising than useful.
- **Notification history is in-memory and per-session**: closing the application clears it,
  including a still-unresolved failure's own entry. Only keybinding overrides and command-palette
  recent history survive a restart.
- **The Output panel's "level" filter (Errors/Warnings) is a text heuristic** over the raw log
  line, not a structured field — `LogLineDto` carries only `seq`/`stream`/`text`; real severity
  structure lives in diagnostics (the Problems panel's domain), stated explicitly in
  `OutputPanel.tsx`'s own code rather than left implicit.
- **End-to-end build verification now includes the real debug `.app`.** LilyPond 2.26.0 builds,
  the Tauri bridge, custom artifact protocol, SVG preview and instrumented Grob Inspector were
  driven together on macOS. Signing/packaging qualification remains packaging's; it is not needed
  to make a local debug application a real Tauri/WebKit path.
- `PanelHost`'s own dockview-level tests are lighter than originally planned: jsdom's lack of a
  real layout/`ResizeObserver` pipeline made asserting on which *group's* content had mounted
  unreliable across runs, so the automated coverage asserts on the docking geometry (`.dv-view`
  region count) and the store-level corrupt-layout flag instead of on every panel's rendered text.
  The full docked shell — all three panels' placeholder text, live — was verified manually in the
  running dev build (see this file's screenshots history in the implementing session).
- **The `lilyforge-artifact://` protocol is exercised live**, with the exact CSP/CORS contract
  WKWebView/Tauri require, against real preview and instrumented SVGs, and unit tests for
  trusted/untrusted origins. Its cross-platform qualification is recorded in
  [`docs/DESKTOP-SUPPORT.md`](../../docs/DESKTOP-SUPPORT.md).
- **The preview panel has no entry-point picker of its own.** It always shows the most recent Build
  Manager history entry with SVG output, regardless of which entry point produced it — a project
  building two independent scores would see the preview jump between them as each finishes.
  `stores/layoutStore.ts`'s `previewSessions` persistence is already keyed per entry point (`''` for
  "the default" today) so a picker can be added without a new persistence mechanism; the picker
  itself does not exist yet.
- **The incremental-update remap is a stated approximation, not a real diff.** When a rebuild
  changes the page count, `remapScrollPosition` preserves the user's proportional depth through the
  document, not a claim about which page still shows the same music — `remapScrollPosition.ts`
  states precisely what "preserving position" means when the page count itself changes.
- **Scroll-position restoration after a rebuild or an app relaunch is best-effort against
  placeholder-based layout** until every page in view has been measured once — `PreviewPages.tsx`
  restores against whatever layout (placeholder or measured) exists at the moment a new build
  becomes current, and does not re-restore as later measurements refine it, to avoid fighting a
  user who has since scrolled on their own.
- **`lilyforge` (the CLI) still has no command that produces a trace file.** `trace/provenance`'s
  `with-trace: true` on-demand rebuild (see the Property Viewer's own account above) calls
  `grobtrace::trace::collect::prepare` directly, but no `lilyforge-cli` command wraps that same
  function — `lilyforge grob why --trace <PATH>` still needs a trace file nothing in this workspace
  produces. A gap independent of the IDE side; `docs/BRIDGE-PROTOCOL.md` §8 has the full account.
- **`EditIntentDto::Range` has no CLI equivalent and no UI moment-picker** — the underlying
  `grobtrace::override_gen::intent` API supports it, and `lilyforge grob override` itself has no
  `--range-start`/`--range-end` flags to reach it from the CLI either
  (`apps/lilyforge-cli/CHANGELOG.md` records the same gap on that side). `OverrideIntentForm.tsx`
  offers the other four `EditIntentDto` variants only; building a moment-range picker is left for a
  later pass rather than shipped half-finished.
