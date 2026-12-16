# Performance and reliability

The authoritative measured records are [`docs/PERFORMANCE.md`](../../../PERFORMANCE.md) and
[`docs/RELIABILITY.md`](../../../RELIABILITY.md). They distinguish wall-clock evidence, structural
mechanism tests, derived values and unavailable measurements.

## Generate deterministic workloads

```bash
cargo xtask perf list
cargo xtask perf generate --force
```

The generator writes original test projects below ignored `target/perf/workloads/`: small and
multi-include scores, a 5,000-file workspace, 100/200-page sources, instrumented grobs, repeated
entry points, Unicode paths and deep includes.

## Record and compare commands

```bash
cargo xtask perf run --scenario frontend-production-build --program npm \
  --arg --prefix --arg apps/lilyforge --arg run --arg build --warmups 1 --samples 5

cargo xtask perf compare --baseline target/perf/results/BASELINE.json \
  --candidate target/perf/results/CANDIDATE.json --max-regression-percent 10 --max-median-ms 1200
```

Each run appends a versioned, path-redacted JSON result with commit and environment metadata,
samples, median, p95 and unit. Invalid scenarios, command failures and budget regressions are
reported separately.

## Stable gates

```bash
npm --prefix apps/lilyforge run perf:bundle
cargo xtask reliability soak
cargo xtask reliability fault
```

The bundle gate enforces per-entry raw/gzip and all-assets ceilings. Reliability gates cover
cancellation, stale generations, project/watcher teardown, bounded models/artifact promises/preview
mounts/history/logs, scheduler joining, cache faults and real process-tree cancellation.

Real WKWebView frame timing and 30-minute idle RSS/CPU are documented manual measurements. Do not
turn them into mandatory CI thresholds: desktop scheduling and allocator/WebKit retention make them
too noisy across shared runners. When profiling locally, keep source contents and private paths out
of shareable traces and report any unmeasured row instead of substituting a mocked duration.
