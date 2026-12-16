# Reliability

> **Measured 21 August 2026.** Figures and findings are those of that date. Commit
> identifiers name revisions older than this repository's first commit.

> **Purpose**: ownership, cancellation, soak and fault evidence for the performance budget.
> **Baseline commit**: `7cf597628d65906e70c6252751f09dc0461d97b5`.
> **Rule**: cancelled, stale, malformed or unavailable work is failure data, never partial success.

## Ownership contracts

| Boundary | Final contract |
|---|---|
| Bridge / LSP | Requests have correlation ids, timeout/disconnect errors reject all pending work, and `$/cancelRequest` reaches the exact bridge cancellation closure. Monaco providers cancel the superseded request and document-version guards prevent late publication. |
| Project / search | A new open/restore/close or search increments an identity generation, cancels the previous bridge/LSP work and ignores any late result. Project close clears search state and old watchers/analysis. |
| Rust dispatch | `Dispatcher` owns per-request tokens, removes completed ids and cancels all in-flight work during shutdown. No cancelled request is reported as operational success. |
| Watcher / VFS | Atomic saves suppress their own echo; write/rename bursts settle to the final external state; normalized identities avoid duplicate files; project teardown owns watchers. |
| Build | One target identity owns one queued task, cancellation token, process tree and history transition. Ordinary duplicates join scheduler work and may promote priority; instrumented duplicates no longer spawn parallel LilyPond processes. Logs, diagnostics, queue and history are bounded. |
| Preview / artifact | Custom-protocol failures reject the fetch. Build identity keys artifact promises; the session cache is a 256-entry LRU. Preview virtualisation keeps a bounded page window and stale build responses cannot replace the current build. |
| UI resources | Closed Monaco models are disposed, recent-closed tabs are bounded to 20, Dockview/preview component cleanup owns listeners/observers, and subscriptions have explicit teardown. |

## Deterministic soak matrix

`cargo xtask reliability soak` runs production modules through their existing test surfaces; it does
not implement a benchmark-only scheduler or cache.

| Scenario | Stabilisation / cleanup assertion | Status |
|---|---|---|
| 1,000 rapid bridge requests/edits | superseded requests cancel; pending map returns to zero | **automated** |
| 1,000 open/close tab/model cycles | zero open documents/models; every model disposed; closed-tab list ≤ 20 | **automated** |
| 300 build/artifact cycles | newest artifact is reused; oldest is evicted/refetched; promises ≤ 256 | **automated** |
| Preview scroll/mode/rebuild repetitions | mounted window and page slots stay bounded; observers/listeners clean up | **automated** |
| Repeated project switches/searches | stale generation never publishes; project/search state resets | **automated** |
| Repeated build/cache/history cycles | duplicate work joins; history/log/diagnostic collections remain bounded | **automated Rust** |
| Repeated instrumented request/cancel | one process for one queue id; cancellation completes and active map empties | **automated real-process test and verified in `.app`** |
| 100 save/build/preview cycles | domain build/cache and 300 artifact cycles cover ownership; 100 external LilyPond executions were **not measured** because they would mostly benchmark the external tool |
| 30 minutes idle, project open | 31 one-minute samples; RSS ended 138,224 / 325,376 KiB, CPU 0.0% / 0.0%, threads 26 / 4 | **measured; stable plateau** |

The soak uses explicit cleanup assertions rather than a periodic global reset. A retained resource
therefore identifies the owner that failed to release it.

## Fault matrix

`cargo xtask reliability fault` exercises deterministic failure paths. Platform-only cases that
cannot be simulated safely are labelled rather than silently passing.

| Fault | Recovery contract | Evidence |
|---|---|---|
| Bridge timeout | typed timeout names the operation; pending request removed; later response ignored | frontend fault tests |
| Request cancellation | cancel frame uses the same id; promise rejects; pending request removed | frontend + dispatcher tests |
| Transport disconnect | all pending operations reject and the client accepts no fabricated response | frontend fault tests |
| Malformed/truncated artifact, manifest or trace | typed parse/fetch failure; preview/inspector never report loaded partial data | frontend artifact + `grobtrace` tests |
| Corrupt cache entry | rejected as miss/failure; incompatible bytes never reused | `lilybuild` cache tests |
| LilyPond missing | tool discovery/build returns an exact unavailable-tool failure | `lilybuild`/bridge tests |
| LilyPond hanging | bounded timeout/cancellation terminates the process tree | Scheme/build real-process tests |
| LilyPond crash/invalid output | non-success outcome retains diagnostics/log evidence; no successful artifact | build/process tests |
| LilyPond replaced during a session | toolchain/profile identity changes invalidate build/cache identity | cache/toolchain tests; live replacement **not measured** |
| Permission or readonly output | typed I/O/build failure preserves open editor state | Rust filesystem tests; disk-full simulation **not run** because it is unsafe on the workstation |
| External delete/rename/write burst | final identity/content wins, watcher echo is coalesced, old project cannot publish | `lilyproject` watcher tests |
| Webview artifact fetch/CORS failure | promise rejects and cache entry is removed so retry can recover | frontend artifact tests + real custom-protocol validation |
| Shutdown with tasks running | root/active-build tokens cancel dispatcher and process work before teardown | dispatcher/build-session tests |

## Verified defect and correction

During the real instrumented-grob workflow, three rapid rebuild requests returned one visible queue
identity but launched three independent LilyPond processes. The instrumented path bypassed the
scheduler and each request spawned a new task with a never-cancelled token. Cancelling the visible
row killed only the newest process; the other two continued consuming CPU. The exact two orphaned
test PIDs were terminated during diagnosis.

The final implementation gives `ActiveBuild` an owned cancellation token, creates a task only when
the queue identity is new, joins duplicate instrumented requests without spawning, preserves
ordinary scheduler priority promotion, and cancels both the token and scheduler target. A
deterministic hanging LilyPond fixture proves that two requests return the same id, cancellation
completes within the bound, the outcome is `NotRun(cancelled)` and the active map becomes empty.
The rebuilt desktop app then completed one small instrumented build in 538 ms with no residual
LilyPond process.

## Long-idle interpretation

RSS is not expected to fall monotonically because WebKit and allocators retain reusable pages. The
31 samples ran from 09:41:23 to 10:11:23 with a real project open. Main RSS moved from 136,624 to
138,224 KiB (range 136,624–138,320); WebView RSS moved from 325,264 to 325,376 KiB (range
325,264–325,552). The final four samples were flat at 138,224 / 325,376 KiB. CPU was 0.0% in the
settled samples; one concurrent-validation sample reached 0.2%, still below the 1% investigation
threshold. Threads returned from the same transient 28 / 9 sample to their 26 / 4 baseline. The
settled tail is therefore a plateau, not monotonic retained growth. Raw minute samples remain
local under `target/perf/`.

## Commands and CI

```bash
cargo xtask reliability soak
cargo xtask reliability fault
cargo xtask perf generate --force
```

The manual-dispatch `performance-reliability` CI job generates the corpus, runs both reliability
suites, executes every parser/LSP Criterion target in one-iteration smoke mode, and enforces the
production bundle budget. Existing
workspace Rust, frontend, visual, accessibility, security, i18n and documentation jobs remain the
authoritative full-project gates.

Cross-platform release/process qualification, destructive disk-full testing and crash/session
recovery UX remain separate work; none is claimed complete here.
