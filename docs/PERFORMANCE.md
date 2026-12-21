# Performance

> **Measured 21 August – 14 September 2026.** Figures and findings are those of that date. Commit
> identifiers name revisions older than this repository's first commit.

> **Purpose**: reproducible performance evidence for the performance budget; no telemetry is collected.
> **Baseline commit**: `7cf597628d65906e70c6252751f09dc0461d97b5` (2026-08-21).
> **Result discipline**: measured values, unavailable measurements and non-comparable observations
> are labelled explicitly. Raw JSON and profiler output remain in ignored `target/perf/`.

## Environment and method

| Field | Value |
|---|---|
| Application | debug macOS `.app` for end-to-end work; Vite production output for bundle/build measurements |
| OS | macOS 14.8.7 (23J520) |
| CPU / memory | Apple M3 Max / 64 GiB |
| Storage | APFS, 196 GiB free at final measurement |
| Display | built-in Liquid Retina XDR, 3456 × 2234 Retina |
| Rust | `rustc 1.94.0 (4a4ef493e 2026-03-02)` |
| Node / npm | Node `v25.8.1` / npm `11.11.0` |
| LilyPond | GNU LilyPond 2.26.0 / Guile 3.0 |
| Profilers | WebKit Performance API/Inspector, `ps`, `/usr/bin/sample`, Vite asset report, Node gzip level 9 |

**Cold** means no LilyForge process exists and the application has not populated its session or
artifact cache in that run. The OS filesystem/WebKit caches are not purged. **Warm** means one
preceding run populated the relevant cache; timed tables use five subsequent samples unless stated
otherwise. Median is the middle sample and p95 is nearest-rank. WebKit marks use `performance.now()`
and contain operation names and durations only; project paths and source text are never recorded.

`cargo xtask perf run` performs warm-ups, samples a real command, computes median/p95 and appends a
versioned JSON result to `target/perf/results/`. `cargo xtask perf compare` enforces an optional
relative limit plus absolute ceiling. Results include commit/environment metadata and a redacted
command description.

## Deterministic workload corpus

`cargo xtask perf list` describes the corpus. `cargo xtask perf generate --force` recreates it below
`target/perf/workloads/` from original, repository-authored material and writes a versioned
`manifest.json`; no third-party score or generated bulk output is committed.

| Id | Contract |
|---|---|
| `single-file` | Small editor/LSP/build workflow. |
| `chamber-includes` | Typical multi-file chamber score and cross-include navigation. |
| `workspace-5000` | Exactly 5,000 `.ly` files for indexing and search. |
| `preview-100-pages` | LilyPond source producing exactly 100 numbered SVG pages. |
| `orchestra-200-pages` | Twelve-staff source representative of the 200-page design target. |
| `instrumented-grobs` | Grob, overlay, collision and provenance stress source. |
| `multi-entry-rebuild` | Three entry points for queued, repeated and cache-sensitive builds. |
| `unicode-deep-includes` | Spaces, Unicode names and an eight-level include graph. |

## Baseline and final results

All desktop values below came from the packaged debug Tauri application and real bridge/custom
artifact protocol, not the browser presentation harness.

### Startup and bundle

| Scenario | Samples (ms unless noted) | Median / p95 | State |
|---|---:|---:|---|
| Cold launch, cache-unpopulated project restore → first paint | 314 | n/a | **observed**, one cold sample |
| Cold launch, same run → interactive | 3,372 | n/a | **observed**, first restoration populated caches |
| Optimised launch → first paint | 281, 261, 262, 274, 260 | 262 / 281 | **measured** |
| Optimised launch → interactive | 311, 307, 310, 324, 309 | 310 / 324 | **measured** |
| Warm session restoration | 32, 33, 35, 36, 36 | 35 / 36 | **measured** |
| First Monaco model | 3, 2, 2, 2, 3 | 2 / 3 | **measured** |
| Production frontend build, before | 2,030, 1,470, 1,480, 1,470, 1,480 | 1,480 / 2,030 | **measured** |
| Production frontend build, final | five `cargo xtask perf run` samples | 725.130 / 736.141 | **measured** |

Before optimisation the entry chunk was 5,223,480 B raw / 1,367,610 B in Vite's gzip report and
all emitted assets occupied about 15.36 MB. Importing Monaco's public editor API, instantiating the
actual editor worker and sequencing the required standalone services reduced the largest final
chunk to 2,090,374 B raw / 531,812 B at the gate's gzip level and all assets to 4,653,000 B:
−60.0% for the largest chunk and −69.7% total assets. The application bootstrap loads those core
chunks before rendering, so the split does not defer a core authoring stall. Warm first paint
improved from 313 ms median / 318 ms p95 to 262 / 281 ms (−16.3% / −11.6%); interactive improved
from 341 / 348 ms to 310 / 324 ms (−9.1% / −6.9%). Semantic tokens, accessibility, offline loading
and the real worker were exercised in the rebuilt `.app`. A post-soak rebuild recheck recorded
286 ms first-contentful paint, 317 ms interactive, 20 ms restore, 2 ms model creation and 9 ms
source open, with no Web Inspector warning or error. The complete production frontend build
improved from 1,480 / 2,030 ms to 725 / 736 ms (−51.0% / −63.7%).

### Project, editor and LSP

| Scenario | Result | State / semantics |
|---|---:|---|
| Open/index `workspace-5000` | 508, 501, 498, 500, 501 ms; median 501, p95 508 | **measured**; tree identity and file count unchanged; 1 ms above the reference target |
| Search unique final-file text | 110, 112, 114, 112, 111 ms; median 112, p95 114 | **measured**; one match in `score-4999.ly` |
| Open typical source / Monaco model | 4 ms / 3 ms in the inspection trace | **observed**, one end-to-end trace; target met |
| Diagnostics after keystroke | — | **not measured** wall-clock; rapid-version stale/cancel contracts are automated |
| Completion / hover / signature help | — | **not measured** wall-clock; provider cancellation is automated |
| Document/range/on-type formatting | — | **not measured** wall-clock |
| Code actions / inlay hints | — | **not measured** wall-clock |
| Definition/references/rename across includes | — | **not measured** wall-clock |
| Split, close and reload files | — | **not measured** wall-clock; 1,000 model open/close cleanup cycles are gated |

The 5,000-file result is reported rather than hidden or given a relaxed target: a real open is
501 ms median against the 500 ms reference ceiling. No semantic shortcut or skipped file was
introduced to erase that 1 ms difference.

### Build and external process

| Scenario | Result | State / separation |
|---|---:|---|
| Small ordinary build | 322 ms final observed run | **observed**, user-visible history |
| Small instrumented build | 538 ms | **observed**, real LilyPond and manifest/SVG generation |
| Instrumented build admission | 7 ms | **measured trace component**; frontend → bridge → Rust enqueue |
| LilyForge share of small instrumented build | 7 / 538 = 1.3% | **derived from measured components**; external work dominates |
| 100-page SVG build | 3.2 s, 100 numbered pages, two diagnostics | **observed**, real output |
| Large instrumented-grob build | — | **not comparable**: repeated UI requests exposed three concurrent LilyPond processes; the run was cancelled and the defect fixed instead of publishing a distorted duration |
| Cold/warm-cache/queued build timing matrix | — | **not measured** end-to-end; scheduler/cache correctness is gated structurally |

The process call-tree observation for the selected build bottleneck was: UI rebuild action →
`build/start` → `enqueue_build` → one spawned `run_tracked_build` → instrumented `LilyBuilder::run`
→ LilyPond process tree. Before the fix, every duplicate request spawned another
`run_tracked_build` although it returned the same queue id; `ps` showed three simultaneous
LilyPond processes. The final path owns one cancellation token and one process/history transition.
The focused real-process test proves duplicate requests join and cancellation terminates the shared
hanging process.

### Preview and inspection

| Scenario | Result | State |
|---|---:|---|
| First visible page fetch after artifact | 15 ms in final inspection trace; 6–7 ms in prior preview trace | **observed**, custom protocol |
| 100-page continuous scroll | 422 frames; median 17 ms, p95 18 ms, max 35 ms | **measured**, seven-second real-webview trace |
| Mounted pages / slots / DOM nodes during page-100 scroll | 3 / 3 / 653 | **measured**, bounded virtualisation |
| Fit width, fit page, free zoom, single/continuous modes | interaction completed | **verified**, no separate latency samples |
| Grob query | 10 ms | **observed**, real instrumented manifest |
| Grob detail | 18 ms | **observed**, target met |
| Inspection trace DOM / SVG nodes | 957 / 44 | **measured counter**, overlays retained |
| Score/source sync, hit test, geometry toggles | interaction/tests pass | **not measured** wall-clock |
| Provenance, collisions, spacing/break, diff, override verification | — | **not measured** wall-clock; evidence semantics remain unchanged |
| Scheme evaluation startup | — | **not measured** wall-clock; timeout/cancellation faults are gated |

The representative `/usr/bin/sample` call tree is retained locally as
`target/perf/traces/lilyforge-preview-scroll.sample.txt`; large binary captures are intentionally
not committed.

### Idle and memory

| Sample window | Main process RSS | WebView RSS | CPU | Threads | State |
|---|---:|---:|---:|---:|---|
| minute 0 | 136,624 KiB | 325,264 KiB | 0.0% / 0.0% | 26 / 4 | **measured** |
| minute 30 | 138,224 KiB | 325,376 KiB | 0.0% / 0.0% | 26 / 4 | **measured** |
| 31-sample range | 136,624–138,320 KiB | 325,264–325,552 KiB | 0.0–0.2% | 26–28 / 4–9 | **measured** |

The app remained idle with a real project open from 09:41:23 to 10:11:23. The final four samples
were flat at 138,224 KiB main RSS and 325,376 KiB WebView RSS, CPU returned to 0.0%, and thread
counts returned to 26 / 4 after one transient sample while the repository validation ran. This is
a stable plateau rather than monotonic retained growth. The deterministic soak gate separately
asserts bounded Monaco models, artifact promises, preview mounts, build history, subscriptions and
stale request ownership; see `docs/RELIABILITY.md`.

## Optimisations and regression gates

1. **Monaco import graph/worker.** The production bundle showed unused language/worker modules as
   the major parse/startup cost. The editor-only API plus explicit worker produced the measured
   bundle and startup reductions above. No lazy core-authoring stall was introduced.
2. **Instrumented build ownership.** A real process listing, not a synthetic benchmark, found
   duplicate LilyPond process creation. One queue identity now owns one task and cancellation token.
3. **Artifact response/cache.** The custom protocol now satisfies its CSP/CORS trust boundary and
   the frontend promise cache is a 256-entry LRU, preserving reuse without unbounded retention.

Stable mandatory gates are:

- every JavaScript chunk ≤ 4,200,000 B raw and ≤ 1,150,000 B gzip; all assets ≤ 6,300,000 B
  (see *The total-asset budget, revisited* below);
- generated 5,000-file project/index/search contract tests;
- every parser/LSP Criterion target executes in one-iteration smoke mode in CI and its
  correctness/stale-generation suites run;
- build scheduler overhead, duplicate-join, bounded logs/history, cache and process cancellation;
- preview mounted-window/node invariants and 300-cycle artifact-cache eviction;
- 1,000-cycle model cleanup and bridge/project/search cancellation stress.

Noisy WKWebView frame timing and idle RSS remain documented manual evidence, not flaky CI gates.

### The total-asset budget, revisited

The all-assets limit was set at 5,000,000 B over the 4,653,000 B first measured. It was
exceeded on `main` at `00e7508`, and the pushes that followed never reported it because their CI
runs were cancelled. Measured with `npx vite build` and `scripts/check-bundle-budget.mjs` at each
commit, on the macOS development machine, on 2026-09-13:

| Commit | All assets (B) | Largest chunk raw / gzip (B) |
|---|---:|---:|
| `5694b4e` — the first measurement | 4,653,000 | 2,090,374 / 531,812 |
| `1a407a4` — contextual help | 4,966,364 | 2,090,374 / 531,812 |
| `cc32036` — snippets | 4,982,689 | 2,090,374 / 531,811 |
| `00e7508` — Monaco completion restored | **5,284,371** | 2,098,873 / 534,698 |
| `adb03ff` — documentation browser | 5,297,960 | 2,098,873 / 534,698 |

The 301,682 B at `00e7508` were attributed through the production source maps, not guessed. They
come from importing `suggestController`, which is what makes completion appear at all:

- 140,956 B — Monaco's codicon font. `suggestWidget` imports `codicon.css`, and no earlier import
  had, so the icon font was absent from the bundle before;
- 80,491 B — the suggest controller and widget;
- 36,841 B — the snippet controller the suggest controller depends on;
- about 25,000 B of smaller editor pieces, and 17,944 B of CSS.

None of it is removable without removing completion. The limit is therefore raised to 5,600,000 B,
which leaves 5.7% over the measured total against the 7.5% the original limit left, and the
per-chunk limits, which bound parse cost, are unchanged. Growth past that needs measuring first, as
this did.

It was raised again, to 6,200,000 B, when the rest of Monaco's editor contributions went the same
way completion had. `editor.api` stores language providers but registers none of the contributions
that call them, so since `5694b4e` a Cmd/Ctrl-click on a variable or an `\include` path, F12,
hover, folding, rename, formatting, code actions, signature help, semantic tokens, inlay hints,
find (Cmd/Ctrl+F) and next-occurrence selection (Cmd/Ctrl+D) all did nothing in the desktop editor.
`src/editor/monaco/registerServices.ts` now imports those contributions. Measured the same way, on
2026-09-14:

| Build | All assets (B) | Largest chunk raw / gzip (B) |
|---|---:|---:|
| `847ebca`, before | 5,363,189 | 2,098,873 / 534,698 |
| the contributions LilyForge uses | **5,880,637** | 2,185,400 / 558,224 |
| `features/register.all.js`, for comparison | 6,350,035 | 2,338,252 / 595,397 |

What single imports cost on their own, over `847ebca` (they share dependencies, so these do not
sum to the total): hover 205,491 B; multicursor, which pulls in the find controller, 101,044 B over
navigation; find 81,272 B; folding 45,065 B; code actions 41,121 B; rename 28,213 B; go-to-definition,
its Cmd/Ctrl-click and document links together 14,967 B.

`register.all.js` was rejected for the further ~470,000 B of features LilyForge has no use for (diff
editor, colour picker, GPU rendering, sticky scroll and more). The new limit leaves 5.4% over the
measured total; the per-chunk limits are unchanged.

It was raised a third time, to 6,300,000 B, for the redesigned new-project wizard, the first part
of the application to use React Aria's `ComboBox` and `RadioGroup`. Measured the same way, with
`npm run perf:bundle`, on 2026-12-21:

| Build | All assets (B) | Largest chunk raw / gzip (B) |
|---|---:|---:|
| `10a6653`, before | 6,140,954 | 2,185,179 / 558,954 |
| the redesigned wizard | **6,214,007** | 2,185,179 / 558,956 |
| the same, without the instrument search | 6,177,202 | 2,185,179 / 558,956 |
| the same, without the search and the radio cards | 6,167,315 | 2,185,179 / 558,956 |

Of the 73,053 B, the `ComboBox` that finds an instrument by typing its name costs 36,805 B and the
radio cards of the starting point 9,887 B; the wizard's own stylesheet adds 21,396 B. A menu, which
the application already bundles, would have kept the total under the old limit, at the price of the
search. The new limit leaves 1.4% over the measured total; the per-chunk limits are unchanged.

## Reproduction

```bash
cargo xtask perf list
cargo xtask perf generate --force
cargo xtask perf run --scenario frontend-production-build --program npm \
  --arg --prefix --arg apps/lilyforge --arg run --arg build --warmups 1 --samples 5
cargo xtask perf compare --baseline target/perf/results/BASELINE.json \
  --candidate target/perf/results/CANDIDATE.json --max-regression-percent 10 --max-median-ms 1200
cargo xtask reliability soak
cargo xtask reliability fault
npm --prefix apps/lilyforge run perf:bundle
```

macOS cannot use the repository's `tauri-driver`; the real `.app`, WebKit Inspector and platform
process tools supplied the desktop evidence. Windows/Linux profiler and process-tree qualification
remain explicitly outside the performance budget and belong to crash recovery.
