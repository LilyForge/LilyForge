# `grobtrace`: the trace, the join, and the evidence rule

Trace collection, property provenance and the Override Generator; collision analysis, spacing and
breaking, the Scheme evaluator, the explanation engine and geometric diff. It is the crate the whole
ecosystem exists to make possible: the one that answers *why*.

**Owns**: explanation. **Does not own**: measurement — geometry comes from
[`groblens`](groblens.md); `grobtrace` interprets it. It depends on `lilycore`, `lilybuild`,
`lilyparse` and `groblens`, which is the largest legitimate dependency set in the workspace and the
reason this crate has the largest integration surface of any single step in the project.

## The hard rule, and where it is enforced in types

> The explanation engine states no cause that is not supported by collected data.

That sentence is `docs/ARCHITECTURE.md` §3.9, and it is not a review obligation. `explain::claim::
Claim::new` makes an evidence-less **causal** claim impossible to construct: a rule that cannot
supply evidence can only produce an observation or an explicit *unknown*. Everything below is
shaped by that rule, including — especially — the places where the honest answer today is "not
established".

## The nine modules

```text
trace/        collecting events from an instrumented build, and filtering them
provenance/   runtime events x lilyparse's static model -> an ordered ProvenanceChain
override_gen/ an intent -> the minimal correct edit -> verification by recompiling
collision/    broad phase -> exact skyline proof -> classification
spacing/      column spacing, line and page break candidacy and selection
scheme/       evaluation in a dedicated process; breakpoints over a collected trace
explain/      the typed claim/remedy graph and its deterministic rule catalogue
diff/         tiered grob matching between two builds, judged against a policy
analysis.rs   AnalysisInput and AnalysisCompleteness, shared by all of the above
```

## `trace`: what an instrumented build reports

`trace::collect::prepare` layers on top of `groblens::inject` to turn an ordinary
`lilybuild::request::BuildRequest` into one that also writes a trace artifact. The event stream is
read forward-compatibly by `trace::parse`, so a trace written by a newer probe generation is read
by an older reader without failing on fields it does not know.

Two properties are worth internalising before touching this module:

- **The observational invariant.** An instrumented build must produce byte-identical output to an
  uninstrumented one. This is checked against the whole fixture corpus, and it is why the probe
  reads raw property slots (`ly:grob-property-data`) rather than forcing evaluation
  (`ly:grob-property`) — `docs/GROBTRACE.md` §3 has the measurement, and
  [`groblens`](groblens.md) has the mechanism.
- **Filtering is a collection-time concern.** `trace::TraceFilter` narrows to a grob type, a
  context, a property. The IDE's *Get trace evidence* action and the CLI's `--trace` both rely on
  this: collecting everything for a large score is not a thing anybody wants to do twice.

`docs/GROBTRACE.md` is the reference for the wire shape, the empirical hook matrix by LilyPond
version, and every measured basis for a non-obvious decision here — including why `\once`
eligibility is *not* a containment test against the site's own span.

## `provenance`: the join

`provenance::chain::provenance` is the crate's centrepiece. It takes the observed value (from the
manifest or the trace), the static candidates (from `lilyparse`'s semantic model and override-site
tracking), and produces one ordered `ProvenanceChain`: the builtin default first, then every
candidate, each with a `ContributionDisposition` and its evidence.

| Disposition | Meaning |
|---|---|
| `Applied` | The winner |
| `Superseded` | Buried under a later persistent override, never reverted back to |
| `Reverted` | Removed by a later `\revert` |
| `Expired` | A `\once` scoped past its own moment |
| `OutOfScope` | Outside the runtime instance's scope — a different music event, another broken piece |
| `WrongContext` | The static context does not match the runtime grob's context path |
| `DifferentTarget` | Right property path, wrong grob |
| `ObservedButNonCausal` | Present in the trace, but nothing links it to the observed value |
| `Unresolved` | The data cannot place this candidate |

**`winner` is an `Option`, and a chain with no winner is a successful result.** There is no
arbitrary tie-break anywhere in this module. Callers — `lilybridge`, the CLI, the IDE's Property
Viewer — are all built on that: `lilyforge grob why` exits `0` with no `winner` field, and the
Property Viewer says the cause is unresolved. If you add a caller, do not add a tie-break in it.

`provenance::explain::summarize`/`rejections` render a chain to prose. Prose lives here, in Rust,
never in the frontend — that is [ADR-0004](https://github.com/LilyForge/LilyForge/blob/main/docs/adr/0004-logic-in-rust.md).

## `override_gen`: intent in, verified edit out

```text
OverrideRequest { grob, property, value, intent }
  -> select::select_form   the narrowest mechanism that achieves the intent
  -> edit::propose          lossless TextEdits + a unified diff + a rationale
  -> verify::verify         (async) three real builds, in a temporary overlay
```

Three rules this module keeps, each of which has a matching rule in the layers above it:

- **The caller supplies the scope.** `EditIntent` is never inferred from a clicked grob. A single
  object tells nobody whether the user meant this note, this moment, the rest of the context or the
  context definition.
- **The proposal is the artifact.** `TextEdits` are what gets applied; the diff string is for
  display. No consumer re-derives the edit from the rendered diff — the IDE applies the edits
  through the same VFS overlay-then-flush path a save uses.
- **`verify` recompiles.** It copies the compilation unit into a temporary directory, applies the
  edit to the copy, and builds — so the user's tree is never touched — then builds the original as
  a baseline and compares instrumented traces, confirming both that the target reached its value
  and that protected non-targets did not move. That is three LilyPond builds instead of one, and
  the cost is disclosed everywhere it is offered rather than hidden.

`VerificationState` has five cases (`NotRun`, `Passed`, `Failed`, `Inconclusive`, `Unavailable`)
and every one of them survives to the user interface intact. A `Failed` or `Inconclusive` result
never quietly becomes a `Passed`-looking green tick.

## `collision`: broad phase, exact proof, classification

```text
candidate::candidates_for_page   spatial broad phase over grobs with a real, correlated position
  -> skyline                      prove or disprove each candidate with exact skyline geometry
  -> classify                     CollisionKind + CollisionSeverity
  -> collisions()                 the public entry point, with evidence and gaps per finding
```

**Never a bounding-box test.** Bounding boxes overlap constantly in real engraving without anything
actually colliding, so a bounding-box "collision detector" is a false-positive generator with a
confident voice.

The honest state of this module today: extent is real for many grob types and genuinely unresolved
for others, and absolute placement depends on correlating the manifest with the build's own
rendered SVG (`--svg` on the CLI, wired automatically in the IDE). A grob whose position could not
be correlated produces **no candidate at all** rather than a finding against a fabricated origin,
and every finding records its own evidence gaps. The consequence, recorded in
[`docs/EXPLANATIONS.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/EXPLANATIONS.md) §5: the
rule that fires today is `collision.insufficient-evidence`, not `collision.penetration`. The
algorithm is exact and fully tested against synthetic non-degenerate geometry; what is missing is
probe data, and the day a probe generation supplies it, the causal rule starts firing with no code
change here.

## `spacing`: no probe change at all

`spacing::collect::break_property_filter` configures the *existing* trace mechanism to observe
break permissions and penalties — this module needed no new instrumentation.
`horizontal::horizontal_spacing` reports per-column actual/ideal/minimum distance with the active
constraints; `breaking::break_analysis` reports candidates, permissions, penalties and, for lines,
the selected break. Anything not observed is reported as not observed.

**"Why did this break move?" is not answerable from one build**, and this module does not pretend
otherwise: that question belongs to `diff`.

## `scheme`: a dedicated process, and honest words about it

`scheme::process::eval` is async and spawns a **dedicated LilyPond process** — never the user's own
build. `docs/SCHEME-DEBUGGER.md` is the full framing, and its discipline is worth copying whenever
you write anything security-adjacent in this repository: process isolation is named as the real
boundary, and the trust policy, working-directory confinement, wall-clock timeout and memory
ceiling are each described by exactly what they stop and what they do not. The memory ceiling is
documented as aspirational rather than enforced, because it is.

`value::SchemeValue` is a bounded typed result — every LilyPond value kind, with truncation marked
as truncation and no unbounded recursive printing of a cyclic structure.

`breakpoint::evaluate` is a **filter over an already-collected trace** from a dedicated debug
rebuild. It is not a live pause inside a running compile, and every layer above it is required to
say so in those words.

## `explain`: claims, remedies, and refusing to guess

`explain::explain` walks a deterministic rule catalogue (`explain::rules`) over the collected
findings and produces a typed `Claim`/`Remedy` graph, rendered by `explain::render` with
documentation links resolved against the *installed* LilyPond version.

The catalogue lives in `docs/EXPLANATIONS.md`, with each rule's trigger, claim, evidence, remedy,
false-positive control and tests in one row. Two design points transfer to any rule you add:

- **A non-causal observation uses a non-causal predicate.** `diff.reflow-observed-alongside` claims
  that a reflow was observed *alongside* movement, never that it caused it, because per-grob causal
  tracing does not exist.
- **An ambiguous result is a claim in its own right.** `diff.contradiction` states that N equally
  plausible candidates exist, rather than dropping the finding or picking one.

## `diff`: two builds, tiered matching, a policy

`diff::diff` matches grobs between two builds in tiers, states what changed geometrically about
each, and judges the result against a caller-supplied `DiffPolicy`. An ambiguous match stays
`GrobMatch::Ambiguous` — retained, never silently paired. The CLI turns a policy violation into
exit code `5`, which makes `lilyforge grob diff` usable as a regression gate.

## `AnalysisCompleteness`, and why it is not `TraceCompleteness`

`analysis::AnalysisCompleteness` is the shared vocabulary — `Complete`, `Partial`, `Unsupported`,
`Unavailable` — that every analysis in this crate reports and every layer above preserves without
collapsing to a boolean. It is deliberately distinct from `trace::TraceCompleteness`: that one says
whether *one trace stream* was fully collected, this one says whether *one analysis result* is
trustworthy as a whole, which can fail for reasons a trace stream has no vocabulary for — a grob
whose absolute position could not be resolved, for instance. The two share their shape so that
understanding one gives you the other.

## Testing this crate

- `cargo test --package grobtrace` — the unit tests, plus `tests/collect.rs`, `tests/collision.rs`
  and `tests/scheme.rs`. The real-LilyPond-gated ones skip with a clear message when no toolchain is
  present, and `tests/collision.rs` asserts *both* halves of the current honest state: that at least
  one grob resolves a real, non-placeholder extent, and that every resulting finding is still
  reported as incomplete.
- The invariant that matters most is not in this crate at all: `crates/groblens/tests/invariant.rs`
  proves instrumented builds are byte-identical to plain ones, across the whole fixture corpus. Any
  change here that touches what the probe reads must keep it green.

## Where to look next

- [Click → provenance → override, end to end](click-to-provenance.md) — this crate as the IDE
  actually drives it, through `lilybridge`.
- [`groblens`](groblens.md) — where the measurements come from.
- `docs/GROBTRACE.md`, `docs/EXPLANATIONS.md`, `docs/SCHEME-DEBUGGER.md` — the normative records.
