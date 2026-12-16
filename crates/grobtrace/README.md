# `grobtrace`

> **Services layer** of the [LilyForge](../../README.md) ecosystem · **Status**: the full
> typographic debugger — property provenance and the Override Generator, collision, spacing/breaking
> analysis, Scheme evaluation, explanation, and geometric diff — is implemented.

Owns explanation: trace event collection with filtering, property provenance joining runtime trace
with `lilyparse`'s static semantic model, the Override Generator, collision analysis over skylines,
spacing and breaking analysis, Scheme evaluation via a dedicated LilyPond process, the explanation
engine, and geometric diff between two builds. It does not own measurement, which comes from
`groblens`. Its hard rule: the explanation engine states no cause that is not supported by
collected data.

The dependency rules that constrain this crate are defined in
[docs/ARCHITECTURE.md](../../docs/ARCHITECTURE.md) §2.1 and enforced in CI by
`cargo xtask check-layers`.

## What's here

- **`trace`** — the trace wire format (`format`), a streaming forward-compatible reader (`parse`),
  and instrumented-build collection layered on `groblens::inject` (`collect`). The Scheme half of
  the extension lives in `xtask/src/command/gen_probe_core.scm` and the committed
  `crates/groblens/probe/lilyforge-*.ly` files — see [`../../docs/GROBTRACE.md`](../../docs/GROBTRACE.md)
  for the full empirical basis and the hook matrix by LilyPond version.
- **`provenance`** — the checked `ProbeMoment`↔`lilyparse::Moment` adapter and per-property-path
  override-stack replay (`correlate`), `ProvenanceChain` construction (`chain`), and evidence-bound
  sentence rendering (`explain`).
- **`override_gen`** — `OverrideRequest`/`EditIntent` (`intent`), minimal-form selection
  (`select`), lossless `TextEdit` generation and diffing (`edit`), and temporary-overlay
  verification through `lilybuild` (`verify`).
- **`analysis`** — `AnalysisInput`/`AnalysisCompleteness`, shared by every analysis below.
- **`collision`** — skyline-based collision/contact/proximity detection: a spatial broad phase
  (`candidate`), exact penetration over broken-spanner-aware profiles (`skyline`), and data-driven
  classification/severity (`classify`).
- **`spacing`** — horizontal column spacing (`horizontal`) and line/page-break candidacy
  (`breaking`), built on the *existing* trace/manifest mechanism with no probe change (`collect`).
- **`scheme`** — Scheme evaluation in a dedicated, fresh LilyPond process (`process`), a bounded
  typed result (`value`), and dedicated-debug-run breakpoint filtering (`breakpoint`). See
  [`../../docs/SCHEME-DEBUGGER.md`](../../docs/SCHEME-DEBUGGER.md).
- **`explain`** — the evidence-required claim graph (`claim`), the deterministic rule catalogue
  (`rules`, cross-referenced in [`../../docs/EXPLANATIONS.md`](../../docs/EXPLANATIONS.md)), and
  human/JSON rendering plus documentation-link resolution (`render`).
- **`diff`** — tiered grob matching (`matching`), geometric change detection (`geometry`), and
  caller-supplied regression policy (`policy`).

Exposed headlessly through `lilyforge grob why|override|collisions|spacing|explain|eval|diff` — see
`docs/CLI.md` §4.11–§4.12.

## API reference

The crate is not published yet — publication comes with the first public release. Build the
rustdoc locally:

```bash
cargo doc --package grobtrace --no-deps --open
```
