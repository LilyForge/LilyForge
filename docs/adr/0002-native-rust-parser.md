# ADR-0002 — Native Rust parser

**Status**: Accepted

## Context

LilyForge needs to understand LilyPond source: to highlight it, index it, complete it, navigate it,
diagnose it, format it and rewrite it. LilyPond itself contains a perfectly good parser — a Bison
grammar driving a mode-dependent Flex lexer, tightly coupled to a Guile interpreter — and the
obvious question is why not use it.

The requirements that decide this are specific. Analysis must run on **every keystroke**, on files
that may be thousands of lines inside a compilation unit of hundreds of files. It must survive
**syntactically invalid input**, because a file being typed into is invalid most of the time. It
must be **cancellable** mid-parse when the user types again. It must **never execute** the source
being analysed, since a `.ly` file is an arbitrary Guile program
([ARCHITECTURE.md](../ARCHITECTURE.md) §11). And it must be usable as a library by third parties
who want a parser and nothing else.

LilyPond's own parser satisfies none of these. It is not incremental, it aborts on error rather
than recovering, it is not cancellable, and it is inseparable from the interpreter that executes
the file.

## Decision

**Parse LilyPond in native Rust**, in `lilyparse`, with no Guile and no LilyPond process involved.

The parser is recursive descent with explicit error recovery over the lossless CST of
[ADR-0001](0001-lossless-cst.md), driven by a stack-based lexer that models LilyPond's lexical
modes directly.

The scope of this decision is bounded and the boundary is the interesting part. `lilyparse` answers
questions about **what the source says**. It does not answer questions about **what the source
means when executed**, because in general that requires running Guile: a
[music function](../GLOSSARY.md#music-function) can construct arbitrary music at compile time.
Where meaning requires execution, LilyForge asks a real LilyPond process — which is what `groblens`
and `grobtrace` do.

**This dual strategy is deliberate and is not an inconsistency.** They are two different problems.
Incremental reparsing on every keystroke requires total control of the parser, so we write one.
Evaluating Scheme in the context of a build requires a real Guile, so we use one. Choosing a single
strategy for both would mean either an unusable editor or a reimplementation of Guile, and neither
is acceptable.

## Alternatives considered

**Embed `libguile` and reuse LilyPond's parser.** Would give perfect grammar fidelity for free.
Rejected: it is not incremental, not cancellable and not error-recovering, so the editor experience
would be unacceptable regardless of fidelity. It would also mean executing user source in our own
process to analyse it — an unacceptable security posture for merely opening a file — and it would
bind every consumer of `lilyparse` to a `libguile` build dependency and to GPL-3.0-or-later
licensing ([ADR-0010](0010-licensing-split.md)).

**Shell out to `lilypond` for analysis.** Simple and always correct about the grammar. Rejected on
latency alone: a process spawn per keystroke is orders of magnitude beyond any interactive budget.
It also executes the file, and it yields text diagnostics rather than a tree, so navigation,
completion and formatting remain impossible.

**Use LilyPond's parser through FFI without full embedding.** Rejected as not actually available:
the parser is not exposed as a reusable component, is entangled with global interpreter state, and
would still be non-incremental.

**Generate a parser from a formal grammar (LALR, PEG).** Rejected because error recovery and
incrementality in generated parsers are considerably harder to control than in hand-written
recursive descent, and because LilyPond's mode-dependent lexing does not fit a clean
lexer/parser split.

## Consequences

**Positive.**

- Full control over incrementality, error recovery, cancellation and diagnostics — the four
  properties an interactive tool needs and a batch compiler does not.
- Analysis never executes the source. Opening and browsing an untrusted score is safe.
- `lilyparse` is a pure-Rust library with no Guile dependency and a permissive licence, usable by
  anyone.
- The parser can accept input LilyPond rejects, which is necessary: half-typed files must still
  produce useful trees.

**Negative, and the first of these is serious.**

- **We now track LilyPond's grammar ourselves, forever.** Every LilyPond release may change syntax,
  and we will find out by being wrong. This is a permanent maintenance obligation with no upstream
  help.
- **Permanent divergence risk.** Our parser will accept things LilyPond rejects and reject things
  LilyPond accepts. The mitigation is **differential testing against a real LilyPond** over the
  whole fixture corpus, with measured conformance figures published in `docs/CONFORMANCE.md`
. Mitigation reduces this risk; it does not remove it.
- **The grammar must be written down before the code**, because LilyPond's is documented only by
  its implementation. `docs/LILYPOND-GRAMMAR.md` is real work that produces no
  running software.
- **Semantic limits are inherent.** Any construct whose meaning depends on executing Scheme is
  beyond static analysis. `lilyparse` must degrade honestly — preserve the region, decline to
  interpret it — rather than guess. Users will encounter cases where completion or diagnostics are
  necessarily silent.
- Mode-dependent lexing with recursive nesting of LilyPond in Scheme in LilyPond is genuinely
  difficult, and is why the lexer, the parser and the syntax tree are built as one crate.

## References

- [ARCHITECTURE.md](../ARCHITECTURE.md) §2.1 rule 3 and §11.
- [ADR-0001](0001-lossless-cst.md), [ADR-0003](0003-incremental-query-engine.md),
  [ADR-0009](0009-out-of-process-lilypond.md).
- [GLOSSARY.md](../GLOSSARY.md#music-function) — why meaning can require execution.
- [LILYPOND-GRAMMAR.md](../LILYPOND-GRAMMAR.md) and [CONFORMANCE.md](../CONFORMANCE.md).
