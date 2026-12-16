# ADR-0003 — Incremental query engine

**Status**: Accepted

## Context

Analysis in LilyForge is a layered computation. Source text feeds a parse, the parse feeds a typed
AST, the AST feeds symbol tables, the symbol tables feed the context tree and override tracking,
and all of it feeds diagnostics, completion, navigation and formatting. A
[compilation unit](../GLOSSARY.md#compilation-unit-lilyforge-term) spans many files through
`\include`, so a change in one file can invalidate results derived from another.

Every keystroke changes the input. Recomputing the whole stack per keystroke on a 200-page score
is not viable, and neither is recomputing none of it. Meanwhile several consumers read
concurrently — the LSP handling completion while diagnostics are still being produced while the
user keeps typing — and stale-but-consistent answers are acceptable while inconsistent ones are
not.

The naive approach fails in a specific way that is worth naming: hand-written caches keyed on
"what I think changed" are correct for the cases the author thought of, and silently wrong for the
rest. A stale-cache bug in an editor presents as "sometimes the diagnostics are wrong", which is
nearly undiagnosable from a user report.

## Decision

Structure the analysis layer of `lilyparse` as a **memoised, dependency-tracked query database**
in the style of `salsa`, as used by rust-analyzer.

Computations are declared as **queries** over **inputs**. The engine records which queries read
which inputs and which other queries, and derives invalidation from that recorded graph rather
than from hand-written rules. When an input changes, only the transitively dependent queries are
recomputed, and a query whose recomputed dependencies produce unchanged values does not force its
own dependants to recompute.

Readers work against an immutable **`Snapshot`**: a consistent view of the database that cannot
change underneath them. Writers apply edits to the **`AnalysisHost`**. Long-running queries take a
`CancellationToken` and are cancelled when a newer edit arrives (contract AC-3).

## Alternatives considered

**Recompute on demand, no caching.** Trivially correct and trivially too slow. Rejected: even
parsing alone exceeds an interactive budget on a large compilation unit, before any semantic work.

**Manual caching with hand-written invalidation.** The conventional approach, and the one most
projects reach for. Rejected because invalidation correctness is exactly the thing humans get
wrong, and the failure mode is silent incorrectness rather than a crash. It also does not compose:
every new derived computation adds invalidation obligations to every existing one, so the cost
grows quadratically with features. Given that the incremental parser and every later layer add derived computations
continuously, this would degrade steadily.

**An actor model, one actor per file or per analysis.** Attractive for concurrency and message
ordering. Rejected because it solves the wrong problem: it organises *who computes* rather than
*what needs recomputing*, so each actor still needs its own invalidation logic. It also makes
consistent cross-file snapshots awkward, and cross-file consistency is the hard requirement here.

**Reuse the LSP's own document versioning as the invalidation signal.** Rejected as too coarse: it
invalidates per document, and says nothing about cross-file dependencies through `\include`.

## Consequences

**Positive.**

- Invalidation correctness follows from recorded dependencies rather than from author diligence,
  which is the difference between a property of the system and a hope about the code.
- Real-time responsiveness on large scores becomes achievable: an edit inside one `\score` block
  need not invalidate analysis of the rest of the compilation unit.
- Consistent concurrent reads via immutable snapshots, with no locks held across await points
  ([ARCHITECTURE.md](../ARCHITECTURE.md) §8).
- Cancellation has a natural home: a query checks its token at defined points and unwinds.
- Adding a derived analysis later costs one query definition and no invalidation
  logic anywhere else.

**Negative, and they are not small.**

- **A demanding invalidation-correctness burden shifts rather than disappears.** The engine is
  correct only if every input is registered as an input and every dependency is read *through* the
  engine. A query that reads the filesystem directly, consults a global, or captures a value from
  outside the database is silently wrong — and it will pass tests, because it is wrong only after
  a change. This requires review discipline and is the single most likely source of subtle bugs in
  `lilyparse`.
- **Memory grows with retained intermediate results.** Every memoised query result is held. This
  needs an eviction policy and a declared ceiling, measured against the performance budget, or a long editing
  session on a large score will grow without bound.
- **Query granularity is a design decision with no obvious right answer.** Too coarse and
  invalidation is useless; too fine and bookkeeping dominates the actual work. Getting it wrong is
  discovered only by measurement.
- **Debugging is harder.** When a result is stale, the cause is somewhere in a recorded dependency
  graph rather than in a call stack. Tooling to dump and inspect that graph is a real cost.
- **Every computation must be structured as a pure function of its inputs.** This constrains how
  the semantic model is written and rules out convenient mutable state, including in code
  contributed by people who have not internalised the rule.
- **Contributor barrier**, as with [ADR-0001](0001-lossless-cst.md): the model must be understood
  before it can be extended safely.

## References

- [ARCHITECTURE.md](../ARCHITECTURE.md) §3.6, §8, contract AC-3.
- [ADR-0001](0001-lossless-cst.md) — the green-tree sharing that makes reuse cheap.
- The `salsa` crate and rust-analyzer's use of it.
- The incremental parser — `AnalysisHost` and `Snapshot`; the performance budget — memory ceilings.
