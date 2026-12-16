# `groblens`

> **Services layer** of the [LilyForge](../../README.md) ecosystem · **Status**: the probe, the Rust
> injector, the streaming manifest parser and SVG indexing; the geometry engine, grob model,
> spatial/temporal query, overlay model and bidirectional source map are all implemented.

Owns making grobs observable: the Scheme probe and its injection into builds, the streaming
manifest parser, SVG parsing and indexing with nested transforms, correlation of SVG elements to
grobs via `output-attributes`; the coordinate-space engine (`geometry`) with its measured
staff-space→point→SVG-unit chain, extents and skylines; the grob model (`model`) with genuinely
separate X and Y reference-point parentage and broken-spanner-aware `pieces()`, plus property
snapshots classified against this crate's own generated defaults table; spatial hit-testing and
temporal query (`query`) over an R-tree; the renderer-independent overlay model (`overlay`); and
the bidirectional grob↔source map (`sourcemap`). It does not own explaining *why* a property has
its value, provenance, collision/spacing analysis, or drawing anything — all of that is
`grobtrace`, built on this crate's model.

The dependency rules that constrain this crate are defined in
[docs/ARCHITECTURE.md](../../docs/ARCHITECTURE.md) §2.1 and §3.8 and enforced in CI by
`cargo xtask check-layers`. **`docs/GROBLENS-PROBE.md`** is the full empirical record behind every
non-obvious decision in this crate — read it before changing anything under `probe/` or `src/`.

## Licensing

This crate has **mixed licensing internally**. Its Rust source (`src/`) is `MIT OR Apache-2.0`; the
Scheme probe under `probe/` runs inside LilyPond's own Guile interpreter and is
`GPL-3.0-or-later` — see [`probe/README.md`](probe/README.md) and
[docs/LICENSING.md](../../docs/LICENSING.md).

## The probe

`probe/lilyforge-2.24.ly` and `probe/lilyforge-2.26.ly` are **generated, never hand-edited**:

```bash
cargo xtask gen-probe --lilypond /path/to/lilypond
```

discovers every real grob type from the given installation (never a hand-transcribed table), appends
one `\override <Type>.after-line-breaking = #lilyforge-probe` per type (skipping the two named in
`NEVER_INSTRUMENT` — see `docs/GROBLENS-PROBE.md` §4.4) to the version-independent core in
`xtask/src/command/gen_probe_core.scm`, runs a sanity-check compile, and writes the result to
`crates/groblens/probe/lilyforge-<major>.<minor>.ly` plus `probe/PROVENANCE.md`. The same command
also extracts `groblens`'s own generated `DefaultGrobProperties` table (`model::properties`) from
`all-grob-descriptions`, writing `crates/groblens/generated/default-properties-<major>.<minor>.txt`
plus `generated/PROVENANCE.md` — an extension of this generator, never a second pipeline.

## The CLI

```bash
lilyforge build <path> --instrumented          # writes a grob manifest alongside the score
lilyforge grob query --manifest <PATH> --type NoteHead
lilyforge grob inspect --manifest <PATH> --id 'NoteHead|Voice=one/Staff/Score|0/1;0/1|0|-'
```

See `docs/CLI.md` §4.6/§4.10.

## Non-negotiable invariant

An instrumented build's non-SVG output is byte-identical to an uninstrumented one
([ADR-0006](../../docs/adr/0006-scheme-probe.md)). Verified for every fixture in
`fixtures/manifest.toml` that compiles cleanly, on both committed LilyPond versions —
`docs/GROBLENS-PROBE.md` §1 and §4 record the measurement and the three collection points that had
to be dropped, because reading them perturbed layout, to get there.

## Performance

`cargo bench -p groblens --bench model`, measured on Apple M3 Max, macOS 14.8.7 (arm64), against a
deterministically generated 100-page-scale synthetic manifest (`benches/model.rs`, 8,000 grobs —
20 `PaperColumn -> NoteColumn -> {NoteHead, Stem}` chains per page):

| Operation | Target | Measured |
|---|---|---|
| `GrobTree::from_manifest`, 100-page score | < 200 ms | **9.29 ms** |
| `SpatialIndex::build`, per page | < 10 ms | **125 ns** |
| `hit_test` | < 1 ms | **18.0 ns** |
| `absolute_position`, depth 1 | — | 323 ns |
| `absolute_position`, depth 5 | — | 1.90 µs |
| `absolute_position`, depth 10 (the target's own "10+ levels" case) | < 1 µs | **4.48 µs — over target** |
| `absolute_position`, depth 20 | — | 8.82 µs |
| `absolute_position`, depth 50 | — | 24.0 µs |

Every target except one is met with a wide margin. **`absolute_position`'s own "< 1 µs at 10+
levels" target is not met** — measured at roughly 450 ns per parent-chain level (both axes summed,
`crate::model::tree`'s `sum_offsets_along_axis`), which is linear in depth and crosses 1 µs between
2 and 3 levels, not staying under it through 10+. Recorded here rather than adjusted to match: the
walk itself is `O(depth)` by construction (each level is one `BTreeMap` lookup plus a clone of the
next `GrobId`), and the target was not independently measured before being stated. Tightening this
either accepts `O(depth)` at this cost, or memoizes the walk (the same fix `docs/GROBLENS-PROBE.md`
§9.2 applied to the probe's own analogous problem) — not attempted here since every real chain in
the current probe generation resolves through a `RawGeometry` offset that is always `0.0` (§4.2),
making the walk's *result* uninformative regardless of its speed until a future probe generation
supplies real offsets.

## API reference

```bash
cargo doc --package groblens --no-deps --open
```
