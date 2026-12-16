# `lilybuild`

> **Domain layer** of the [LilyForge](../../README.md) ecosystem · **Status**: the core and the
> pipeline around it are both implemented

Owns invoking LilyPond as an external process and everything that follows from it: command-line
construction validated against `lilytool` capabilities, asynchronous process management with
streaming capture, timeouts and process-tree termination, parsing LilyPond output into
`Diagnostic` values with correct positions and correct file identity, the content-addressed
artifact cache, the scheduler (debounce, coalescing, cancellation of superseded builds, bounded
priority-aware concurrency), watch mode, the preview/full tier choice, point-and-click source
mapping, the trust policy and resource limits for executing untrusted Scheme, and `convert-ly`
integration. It does not own understanding the source it compiles; that is `lilyparse`.

The full reference is [`docs/BUILDS.md`](../../docs/BUILDS.md); the dependency rules that constrain
this crate are in [docs/ARCHITECTURE.md](../../docs/ARCHITECTURE.md) §2.1 and §3.5, enforced in CI
by `cargo xtask check-layers`.

## Performance

Measured on an Apple Silicon machine (macOS 14.8/15, LilyPond 2.26.0), via
`cargo bench -p lilybuild --bench parse`:

| Operation | Measured |
|---|---|
| `parse_output`, a ~30-line synthetic log (10 warnings) | 9.3 µs |
| `parse_output`, a ~3,000-line synthetic log (1,000 warnings) | 0.82 ms |
| `parse_output`, a ~30,000-line synthetic log (10,000 warnings) | 8.3 ms |
| `lilyforge build --dry-run` end to end, a one-line score | 13 ms |

The middle two figures are the ones worth reading twice: an earlier version of this benchmark
measured 10.8 ms and 989 ms respectively for the same inputs, because the benchmark itself (not
`parse_output`) called `Vfs::contents` without an overlay, which is documented to never cache disk
content — every diagnostic in the log rebuilt its file's `LineIndex` from scratch, turning a linear
scan into a quadratic one. Fixed on both sides: `parse_output` now caches each file's `Text` for the
duration of one call (see the comment at `parse_output`'s `text_cache` variable), and the benchmark
sets an overlay before timing anything, matching how `crate::process::Builder` actually drives it —
once per build, not once per diagnostic.

No `criterion` figure is recorded for the process manager's overhead (`Builder::run` beyond
LilyPond's own runtime); `crates/lilybuild/benches/parse.rs` benchmarks only the pure,
CPU-bound `parse_output`, per the rule that spawning and compiling are dominated by LilyPond and the
operating system and would measure the machine rather than this crate's code.

### The pipeline's own overhead

Measured on the same machine, via `cargo bench -p lilybuild --bench pipeline`:

| Operation | Measured | Target |
|---|---|---|
| `BuildCacheKey::compute`, 1 file | 8.8 µs | — |
| `BuildCacheKey::compute`, 5 files | 39.4 µs | — |
| `BuildCacheKey::compute`, 20 files | 159 µs | < 5 ms |
| `TexteditUri::parse` + `to_span` | 1.4 µs | < 10 µs |
| Scheduler admission, no contention | 5.6 ms | < 2 ms — **not met**, see `docs/BUILDS.md` §8.5 |
| `lilyforge build`, full, cache miss (small score) | ≈ 640 ms wall | < 1 s |
| `lilyforge build`, full, cache hit (small score) | ≈ 310 ms wall, dominated by CLI toolchain rediscovery |

Full account, including what the scheduler-admission figure's 5.6 ms actually includes (a real
disk write via `ArtifactStore::put`, not an isolated queue-push measurement) and why it is reported
as-measured rather than adjusted to meet its target: `docs/BUILDS.md` §8.5.

## Testing

`cargo test -p lilybuild --all-features` runs entirely offline. Two test files additionally
exercise a real, locally installed LilyPond — gated by `lilyfixtures::require_lilypond`, printing a
visible skip message rather than passing silently when none is found, per `docs/CONVENTIONS.md` §6:

- `tests/real_build.rs` — the process manager end to end: a clean compile, a failure, a timeout, a
  cancellation.
- `tests/pipeline.rs` — the cache's byte-identical guarantee with zero processes spawned on a hit,
  point-and-click through an `\include`, `resolve_version`, and `convert-ly` against the real
  binary.

## API reference

The crate is not published yet — publication comes with the first public release. Build the
rustdoc locally:

```bash
cargo doc --package lilybuild --no-deps --open
```
