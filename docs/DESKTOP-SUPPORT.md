# Desktop support

> **Purpose**: state desktop qualification without turning readiness into evidence. **Audience**:
> users, release engineers and qualification operators.

Two qualifications are recorded below. Each covers one source revision, and both revisions are older
than this repository's first commit, so neither is evidence for the current source. The full desktop
suite records the SHA-256 of the source it ran on and of each platform's binary, and the report
comparison accepts a set of reports only when all of them name the same source.

## First qualification, 1 September 2026

One clean run of the full suite on each platform, without retries, on the same revision.

| Platform | State | Evidence |
|---|---|---|
| macOS 14.8.7 arm64 | QUALIFIED | Build, edit, preview, instrumented inspection, recovery, Safe Mode, native menus, native dialogs and quit exercised against a freshly built `.app`. 646 frontend tests and 9 desktop spec files passed. `cargo test --workspace --all-features` passed 58 suites and 1,377 tests, then stopped at a `lilybridge` documentation test whose linking hung. Two items were left open: VoiceOver's spoken output was not verified (`docs/ACCESSIBILITY.md` §4.2 has the procedure), and `Cmd+Q` skipped the final flush, though the process ended with no orphan. The second has been fixed since ([ADR-0014](adr/0014-native-termination-barrier.md)) |
| Windows x86_64 | QUALIFIED | 9 spec files, 18 scenarios: smoke (with LilyPond 2.26.0 and a real Tauri IPC round trip), recovery, the project suite (build, cancellation checked against the system's process list, preview over the custom protocol, score-to-source click, external-change watcher) and Safe Mode |
| Linux x86_64 | QUALIFIED | The same 9 spec files and 18 scenarios on WebKitGTK 605.1.15. The host was Ubuntu 22.04 on a virtualised kernel (Windows Subsystem for Linux), not a native installation |

Defects found during that qualification and fixed before the runs above: no quit path ended the
process on macOS; jumping to a file opened a duplicate tab on Windows; the preview's custom protocol
was never used on Windows; and on Linux a click on the score let the web view follow the link,
which replaced the running application.

## Later full-suite run on Linux

The five-group suite passed on Linux on 2 December 2026. It covers the revision it ran on, not
anything after it.

| Field | Measured |
|---|---|
| Host | Ubuntu 22.04 on Windows Subsystem for Linux, x86_64, headless under Xvfb |
| Engine | WebKitGTK (package `2.50.4-0ubuntu0.22.04.1`; the driver reports 605.1.15) |
| Toolchain | LilyPond 2.26.0, Rust 1.94.0, Node 24.6.0 |
| Result | 29 tests passed, 2 skipped, none failed, across 13 spec runs |

| Group | Passed | What ran |
|---|---|---|
| smoke | 10 | launch, a real IPC round trip, command palette, search panel, theme and locale, the documentation protocol |
| recovery | 2 | the latest unsaved text journalled before a forced kill, then offered on relaunch with the source file unchanged |
| project | 12 | real LilyPond build and cancellation, preview over the custom protocol, score-to-source click, artifact actions, external-change dialog |
| safe-mode | 2 | Recovery Centre from an unclean marker, and the Safe Mode offer |
| authoring | 3 | snippet insertion, and the MIDI and performance-trace builds |

The two skipped tests open a playback session and close it: the runner has no usable audio output,
so **playback and score following are not qualified on Linux**. A native quit with relaunch, the
native menus and dialogs, and screen-reader speech were not checked there either. The run's uploaded
reports have expired, so the source and executable hashes are not recorded here.

## Capability grants added after qualification

The artifact actions widened the shipped application's native capability set, which the matrix above
was qualified without. Recorded here rather than only in the manifest, because packaging signs,
notarises and declares whatever is granted:

| Grant | Why | Exercised by |
|---|---|---|
| `allow-reveal-path` (application command) | Reveal an artifact or the output directory in the platform's file manager | `e2e/specs/project/artifact-platform-actions.spec.ts` — the ACL rejects a missing grant, which is what the design asserts against |
| `allow-open-external` (application command) | Hand an artifact to the system's default application, which is also the documented print route | the same spec, through `platform_capabilities`; the invoke itself is deliberately not made on a CI host, since it would start a foreign application the suite would have to hunt down |
| `allow-platform-capabilities` (application command) | Let a client ask what this build granted itself, so an ungranted action is dropped rather than shown and inert | the same spec, on all three platforms |
| `allow-choose-save-path` (application command) | The native save dialog behind Export and Save As. The application opens it and records the answer as a place this session may write to, so `dialog:allow-save` is not granted: a path the webview obtained by itself would be refused | `crates/lilybridge/tests/containment.rs`, and the same spec's export case, which is refused outside the project; the dialog itself is user-driven |
| `allow-check-for-update`, `allow-install-update`, `allow-cancel-update` (application commands) | The opt-in updater: ask the chosen channel for a newer version, install the one shown after verifying its signature, abandon a download | `apps/lilyforge/src-tauri/src/updater.rs` unit tests and `src/updates/updateStore.test.ts`; an install against a staged update is part of packaged qualification |
| `allow-system-info`, `allow-save-diagnostic-report` (application commands) | The diagnostic report: this build's identity and platform, and saving the report where the user chooses in a native dialog; the path never comes from the webview | `apps/lilyforge/src-tauri/src/system.rs` unit test and `src/diagnostics/report.test.ts` |

The frontend still never names an absolute path to a native action: each takes a
`PlatformTargetDto` — an artifact handle, a project-relative path, the output directory or the
project root — that `lilybridge::domain::platform::resolve` validates against state it already
owns. That is what keeps these grants as narrow as they are, and it is the property the
`platform/resolve` case checks directly.
