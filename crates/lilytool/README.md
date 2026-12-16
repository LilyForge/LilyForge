# `lilytool`

> **Foundations layer** of the [LilyForge](../../README.md) ecosystem · **Status**: implemented

Owns finding LilyPond installations and establishing facts about them — binary path, version, Guile
version, resolved data tree, capability probing of supported backends and `-d` options, discovery of
`convert-ly`, a registry of several versions, and caching of these results. It does not own running
builds: it may execute `lilypond` to **ask it questions**, but it never compiles a score.

The dependency rules that constrain this crate are defined in
[docs/ARCHITECTURE.md](../../docs/ARCHITECTURE.md) §2.1 and enforced in CI by
`cargo xtask check-layers`. [docs/TOOLCHAIN.md](../../docs/TOOLCHAIN.md) is the user-facing account
of what this crate does and why.

## Why it is a crate of its own

`lilybuild` needs to know where LilyPond is in order to invoke it. `lilyparse` needs its data tree
in order to extract the builtin database. `groblens` needs its Scheme modules in order to write a
probe against them. Putting that knowledge in `lilybuild` would force `lilyparse` to depend on a
process manager to read a Scheme file, which [ARCHITECTURE.md](../../docs/ARCHITECTURE.md) §2.1(3)
forbids and the layer check refuses.

## Modules

| Module | Owns |
|---|---|
| `error` | `ToolError`, and the distinction between a rejected candidate and a failure |
| `exec` | `ProbeOptions` and the probe-invocation helper: `LC_ALL=C`, timeout, cancellation, kill |
| `capability` | `Capabilities`, `Backend`, `OptionInfo`, and the `-dhelp` and `--help` parsers |
| `cache` | `CapabilityCache`, `BinaryFingerprint` |
| `identify` | `Toolchain`, `LilyPondVersion`, `Companions`, `IdentificationChannel`, `ProbedFacts` |
| `discovery` | `ToolchainDiscovery`, `DiscoverySource`, `Platform`, `Environment` |
| `registry` | `ToolchainRegistry`, `VersionRequirement` |

`error` has a module of its own, following `lilycore`'s precedent that a crate's error type gets its
own module. `identify` and `cache` are mutually recursive on purpose: a cache entry *is* an
identification, and an identification consults the cache.

## Three properties worth knowing before reading the API

**Capabilities are probed, never tabulated.** There is no version-number lookup table anywhere in
this crate and there must never be one. A table is a claim about a program we have not seen; a probe
is a measurement of the one in front of us. `tests/capability.rs` asserts the observable
consequence: captured `-dhelp` output from 2.24 and from 2.26 produces two different `Capabilities`,
and nothing in the code path that produced them compared a version to anything.

**The Scheme channel is preferred over the human one.** `lilypond -e '(display (ly:version))'`
prints a Scheme datum that is not translated and not reformatted between releases; `lilypond
--version` prints prose that is. Which channel answered is recorded on every `Toolchain`, so a
support report can say how its data was obtained.

**`exec` is not the process manager and must not become one.** It buffers output whole rather than
streaming it, and it kills the direct child rather than the tree. Both are correct for a probe and
wrong for a build, which is why the real process manager belongs to `lilybuild`.

## Features

| Feature | Default | Enables |
|---|---|---|
| `serde` | off | derives on the types carrying a `VfsPath`: `Toolchain`, `Companions`, `RejectedCandidate`, `DiscoveryReport`. Implies `lilycore/serde` |

Everything else — `Capabilities`, `LilyPondVersion`, `ProbedFacts` and the rest — derives `serde`
**unconditionally**, because the capability cache is a serialised file and those are what it stores.
The `serde` *crate* is therefore a mandatory dependency and the *feature* gates only the derives
that need `lilycore`'s own. This is `lilycore`'s arrangement, for `lilycore`'s reason.

## Measured performance

**Machine**: Apple M3 Max, 16 cores, 64 GB, macOS 14.8.7, `cargo 1.94.0`, release profile.
**LilyPond**: 2.26.0 (Homebrew), warm page cache.

Wall-clock figures are the **whole process**, measured as the mean of repeated invocations of the
release binary, so each includes about 2.2 ms of process start. That makes them conservative against
their budgets rather than flattering.

| Operation | Target | Measured |
|---|---|---|
| `lilyforge --help` | < 50 ms | **18.4 ms** |
| Discovery, warm cache, one installation on `PATH` | < 50 ms | **3.0 ms** |
| Discovery, cold, full platform scan | < 500 ms | **154 ms** |
| Single toolchain identification (two process spawns) | < 300 ms | **≈ 152 ms** |
| `Corpus::load` (`lilyfixtures`, 116 fixtures) | < 20 ms | **≈ 1.1 ms** |

Identification is derived: cold discovery less the 2.2 ms of process start, on a machine with one
installation, which is what a cold discovery consists of.

`criterion` benchmarks for the two pure-CPU operations, `cargo bench -p lilytool`:

| Benchmark | Measured |
|---|---|
| `-dhelp` parse, 2.24.4 (51 options) | **24.0 µs** |
| `-dhelp` parse, 2.26.0 (54 options) | **25.3 µs** |
| `-dhelp` + `--help` parse, 2.26.0 | **26.1 µs** |
| Capability cache load | **21.7 µs** |
| Capability cache store | **8.32 ms** |

The store figure is almost entirely `fsync`. `lilycore::config::write_atomic` writes a temporary
file, flushes it to durable storage, renames it over the target and flushes the directory — four
synchronous operations, so that a crash cannot leave a truncated cache entry. It happens once per
binary per reinstall and is not on any interactive path.

**Process spawning is deliberately not benchmarked.** Its cost is the operating system loading a
twenty-megabyte binary and Guile initialising itself, neither of which this crate can change and
both of which vary by an order of magnitude with the state of the page cache.
[CONVENTIONS.md](../../docs/CONVENTIONS.md) §8 forbids claiming a performance property that has not
been measured, and that includes measuring the wrong thing and reporting it as if it meant
something.

## Two findings that bind everything that runs LilyPond

Both verified on real installations; both recorded in full in
[TOOLCHAIN.md](../../docs/TOOLCHAIN.md) §8 and
[POSITION-ENCODING.md](../../docs/POSITION-ENCODING.md) §6.

1. **`LC_ALL=C` stops LilyPond opening a file whose name contains a non-ASCII character.** Anything
   that compiles a score must use `C.UTF-8`. This crate's probe helper keeps plain `C` and is right
   to: a probe passes no file names.
2. **LilyPond's diagnostic columns are 1-based Unicode code points, not byte offsets.** The obvious
   assumption is the opposite; measurement says otherwise, and the measurement is shown.

## API reference

The crate is not published yet — publication comes with the first public release. Build the
rustdoc locally:

```bash
cargo doc --package lilytool --no-deps --open
```
