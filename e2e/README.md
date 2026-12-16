# Real desktop end-to-end tests

This suite drives a built LilyForge Tauri application through WebdriverIO. It uses
`@wdio/tauri-service` 1.3.0 with the embedded `tauri-plugin-wdio-webdriver` 1.3.0 provider on
macOS, Windows, and Linux. Direct `tauri-driver` is no longer the canonical route.

The automation HTTP server is feature-gated. A normal build contains neither the dependency nor
the server; only a build with `--features e2e` enables it. The
`e2e` feature also enables Tauri's `custom-protocol`, so the built binary embeds the real Vite
assets rather than expecting the development server.

## Build and run

```bash
npm --prefix apps/lilyforge ci
npm --prefix apps/lilyforge run build -- --mode e2e
cargo build --manifest-path apps/lilyforge/src-tauri/Cargo.toml --features e2e
npm --prefix e2e ci
npm --prefix e2e run test:smoke
```

From `e2e/`, the independently selectable suites are `npm run test:smoke`,
`npm run test:recovery`, `npm run test:project`, `npm run test:safe-mode`, `npm run test:authoring`,
and `npm run test:full` (all five, in that order). For individual suites, override the binary with
`LILYFORGE_E2E_BINARY`; set
`LILYFORGE_E2E_RESULTS` to relocate reports. Each run uses isolated config/cache/data directories
below `results/state/<suite>` and removes that generated suite state unless
`LILYFORGE_E2E_KEEP_STATE=1` is set. It never reads or changes the user's LilyForge state.

### Qualifying one source candidate

`npm run test:full` first builds the frontend and the real E2E desktop binary, then runs smoke,
recovery, project, safe-mode and authoring in separate result directories. A failure stops later
suites and cannot be overwritten by a passing final suite. The top-level
`candidate-qualification-report.json` records the base Git revision, whether runtime inputs are
dirty, their canonical source SHA-256, the actual application SHA-256, environment, and each
suite's result. Source or binary changes during qualification invalidate the run.
Full qualification uses the executable from its own Cargo build, including a configured target
directory, and refuses an unrelated prebuilt binary. Recovery keeps the dirty and restore launch
reports separately while sharing the same isolated recovery state.

The source identity covers Cargo/toolchain/layer inputs, crates, applications, packages, fixtures,
E2E code and workflow, the embedded manual and the inspection example. Git clean filters normalize checkout
line endings. Tauri's generated editor schemas and generated result directories
are excluded. No source text or private application state enters the report.

After running the full suite independently on all three systems, compare the reports:

```bash
npm run qualification:compare -- /path/mac/candidate-qualification-report.json \
  /path/windows/candidate-qualification-report.json /path/linux/candidate-qualification-report.json
```

The comparison requires one complete passing report per platform for the same source SHA-256,
with binary identity on each. Different architectures have different binary hashes. Historical
passes at another source revision do not close this gate. `npm run test:qualification` tests the
report's failure and identity rules without pretending to execute another operating system.

`test:project` and `test:safe-mode` target the real platform-boundary gaps `smoke`/`recovery` don't
cover: a real project at a Unicode/spaced path (`e2e/specs/project/build-preview.spec.ts`) that runs
a real LilyPond build, loads the preview through the actual `lilyforge-artifact://` custom protocol,
does real score→source point-and-click, and cancels an in-flight build with a real OS-process check
that nothing survives (`e2e/specs/project/external-change.spec.ts` then exercises the real native
filesystem watcher — FSEvents/ReadDirectoryChanges/inotify — round-tripping an externally-written
file into the conflict dialog); and a real seeded unclean-exit marker exercising the Recovery Centre
and Start-in-Safe-Mode banner (`e2e/specs/safe-mode/safe-mode.spec.ts`). These are deliberately
*not* one WDIO spec per IDE feature — application-level logic that isn't materially
platform-specific already has Rust/Vitest coverage; these three files exist for the parts that
genuinely differ per OS (real process spawn/kill, the custom protocol under each real webview
engine, native path/watcher behavior). `smoke` holds one more file for the same reason those three
exist. The documentation browser renders the LilyPond manuals through a **second** custom scheme,
`lilyforge-docs://`, and whether a real webview engine will *frame* a custom scheme at all is an
engine question with a possibly different answer per platform — hosted qualification has already
found one defect in exactly this area, the platform-mapped custom-protocol origin on Windows.
`e2e/specs/documentation-protocol.spec.ts` got that answer before a documentation panel was built on
the assumption, and it needs neither a project nor a build: it writes its own small documentation
tree, points `documentation.root` at it, and frames a page. **Desktop qualification answered yes on both
engines** — WebKitGTK 605.1.15 and WebView2 (msedge 152) each framed the scheme and fired `load`.

That spec deliberately checks nothing *inside* the frame, and the reason is worth knowing before
writing a similar one. A page is served under `default-src 'none'`, so that document runs no
script — and WebDriver's script execution is script. WebKitGTK refused it outright with an
`EvalError`; WebView2 hung until the 60-second script timeout. Element location and text retrieval
would fare no better, since both drivers implement them with injected script. The lock that makes
framing a user-chosen directory safe is the same lock that stops a test from looking inside, so the
in-frame claims are proved in Rust instead, on every platform the `test` job covers; the
header says which test holds which claim.

`test:authoring` follows the same rule. It seeds a project at a Unicode, spaced path holding
`crates/lilyplay/tests/fixtures/following.ly`, and runs two files in order:

- `specs/authoring/playback.spec.ts` — build, **Rebuild with following**, **Open** from the Playback
  panel: the audio output opened inside the Tauri process, a performance trace written by a real
  LilyPond through the real scheduler and read back (on Windows, where CRLF traces and `.mid` files
  were found), following that is not `unavailable`, and its decorations in the real editor. Nothing
  is played aloud.
- `specs/authoring/snippets.spec.ts` — Quick Insert through Monaco's own snippet controller, on
  whichever input surface this engine gives Monaco.

Two authoring workflows are deliberately not here. The advanced wizard chooses its destination only
through the native folder picker, which WebDriver cannot drive, so a spec would have to bypass the
interface for the one step that differs by platform; generation, staging, atomic creation and the
validation build are proved against the real filesystem and LilyPond by
`lilybridge::domain::generate::tests` on all three CI platforms. Transformation writes — a set of
files staged, verified, committed and rolled back — are proved the same way by
`lilybridge::domain::transform::tests`, and applying a plan to a model is Monaco's
`pushEditOperations`, which does not touch the engine's input surface.

The reasoning, and the per-area evidence behind it, is written up as the coverage and evidence
matrix in `docs/DESKTOP-SUPPORT.md`. All three real product defects hosted qualification found
(two Windows-only, one Linux-only) were caught by these specs. **Verified on real hosted Windows and
Linux**: the complete suite passes on both, in a single run with no retry, on the same commit —
see `docs/DESKTOP-SUPPORT.md`.

### Two harness facts worth knowing before writing a spec

Both were established the expensive way, by real hosted Windows runs:

- **Monaco's input surface is not the same element on every engine.** WebKit/WebKitGTK
  (macOS/Linux) use the classic hidden `textarea.inputarea`; Chromium/WebView2 (Windows) render a
  `div.native-edit-context` backed by the `EditContext` API, with no `textarea` in the DOM at all.
  Use `specs/support/editorInput.ts` rather than either selector directly — it also reads text back
  from the rendered `.view-lines` (mapping Monaco's U+00A0 rendering back to real spaces), because
  `getValue()` reads a `.value` property the div does not have.
- **Deliver text by paste, not by `browser.keys()`.** No typed character has ever been observed
  reaching the Monaco document under WebView2. `pasteText()` dispatches a synthetic `paste`
  `ClipboardEvent`, which Monaco handles explicitly, and is the only mechanism with real Windows
  evidence behind it. A spec that needs an editable buffer should also start from a seeded session
  that restores the file already open and focused (see `wdio.conf.ts`'s `onPrepare`): a WebDriver
  click does not reliably move focus into that div on Chromium, and depending on it cost four
  hosted runs to a failure that looked like a broken filesystem watcher.

Failures write screenshots below `results/screenshots/`; provider logs live under `results/logs/`;
`results/desktop-validation-report.json` conforms to
`schema/desktop-validation-report.schema.json`. Source buffers are not included in reports.

## Platform prerequisites

- macOS: no external driver; the embedded provider drives WKWebView.
- Windows: WebView2 and the normal Rust/MSVC Tauri prerequisites.
- Linux: the workflow installs WebKitGTK runtime/development packages and a virtual display. The
  embedded provider remains canonical; the external driver is only a documented fallback.

The workflow is `.github/workflows/desktop-qualification.yml`. It runs the full suite on every push
to `main` and every pull request; started by hand, its inputs select `windows|linux|all` and
`smoke|recovery|authoring|full`. Both jobs run on GitHub-hosted
runners. `docs/DESKTOP-SUPPORT.md` states what has been qualified on each platform.

## macOS evidence

On 2026-08-21 the embedded provider launched the arm64 debug E2E binary on macOS 14.8.7 and created
a real WebKit 605.1.15 session. App title, Tauri asset loading, status bar, Command Palette, and
Search scenarios ran through the real window. The first execution exposed two stale link-text
selectors and a missing `custom-protocol` feature; both were corrected. The authoritative scenario
status, including any remaining blocks, is in `docs/DESKTOP-SUPPORT.md`.
