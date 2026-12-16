# `lilyparse`

> **Domain layer** of the [LilyForge](../../README.md) ecosystem · **Status**: implemented —
> grammar, lexer, and lossless CST; recursive-descent parser with error recovery; incremental
> reparsing, the typed AST layer, and the incremental query engine; the builtin database and the
> semantic model; the cross-file index, static diagnostics, the canonical formatter, semantic
> transformations, fuzzing, and differential conformance

Owns everything derived from source text without running LilyPond: the mode-stack lexer, the lossless CST, the recursive-descent parser with error recovery, incremental reparsing, the typed AST layer, the builtin database extracted from a real installation, the semantic model, exact-rational musical time, the cross-file index, static diagnostics, the canonical formatter, and the incremental query engine. It does not own running LilyPond, nor any claim about what a score *looks like*: it knows what the source says, never what it renders to.

The dependency rules that constrain this crate are defined in
[docs/ARCHITECTURE.md](../../docs/ARCHITECTURE.md) §2.1 and enforced in CI by
`cargo xtask check-layers`. Within the workspace's own layered graph this crate still depends on
`lilycore` only — see the crate rustdoc's *Dependency correction* section; it has two ordinary,
non-workspace dependencies (`num-rational` for exact-rational musical time, `postcard` for the
embedded `BuiltinDb`'s wire format — see `docs/DEPENDENCIES.md`), neither of which is another
workspace member. The recursive-descent parser needs nothing beyond what the lexer and the tree
already declare.

## The grammar, the lexer and the syntax tree

- **[`docs/LILYPOND-GRAMMAR.md`](../../docs/LILYPOND-GRAMMAR.md)** — the complete, evidence-cited
  grammar: lexical modes, the mode-transition table, token vocabulary, lexical and syntactic
  grammar, and a pathological-cases section built from live probing against a real LilyPond 2.26.0.
  Corrected once, by the parser's own verification — see below.
- **`lexer`** — the mode-stack lexer (`Lexer`, `TokenKind`, `Mode`): allocation-free per token,
  Unicode-aware (per the grammar document's corrected identifier-charset rule), and proven
  non-panicking over the whole fixture corpus plus adversarial mutations and 10,000+ cases of
  arbitrary bytes.
- **`syntax`** — the lossless green/red tree (`GreenNode`/`GreenToken`, `SyntaxNode`/`SyntaxToken`,
  `TreeBuilder`), the event-sink API the parser drives.

## The parser

- **`parser`** (`parse`, `Parse`, `SyntaxError`) — a recursive-descent parser producing a real,
  grammar-shaped `SyntaxNode` tree for every construct `docs/LILYPOND-GRAMMAR.md` describes:
  sequential/simultaneous music, notes/chords/durations/postfix events, spanners,
  `\repeat`/`\alternative`, `\tuplet`/`\times`, `\relative`/`\absolute`/grace notes, `\new`/
  `\context`, `\override`/`\set`/`\unset`/`\revert`/`\tweak`/`\once`, `\markup`/`\markuplist` with
  command arity read from the builtin database, the lyric/chord/figure/drum mode grammars, and
  embedded Scheme kept opaque per ADR-0002.
- **Error recovery as a first-class design goal**: a bad token inside an open construct is wrapped
  in one `ErrorNode` and parsing continues in the same node; a token that starts a *different*
  top-level construct while a sequence is still open closes that sequence with exactly one
  diagnostic and does not consume the token — turning real LilyPond's cascading, misattributed
  failures into single, accurate ones. See the
  [developer guide](../../docs/book/src/developer-guide/lilyparse.md) for two worked examples.
- **The earlier `tokenize_flat` harness is deleted**, not demoted — see the `parser` module's
  rustdoc for why keeping it alongside a real parser was rejected. `tests/round_trip.rs` and
  `tests/no_panic.rs` now exercise `parse` directly.
- **One lexer gap fixed**: `\figures` (used by `fixtures/syntax/figuremode.ly` from the start) is a
  `\figuremode` alias real LilyPond accepts; `crate::lexer::MODE_SWITCH_COMMANDS` was missing it.
  See `docs/LILYPOND-GRAMMAR.md` §9.
- **Three new fixtures**, each verified against a real LilyPond installation:
  `fixtures/errors/unbalanced-brace-toplevel-cascade.ly` and
  `fixtures/errors/unbalanced-brace-in-assignment-cascade.ly` (the two cascading-recovery scenarios)
  and `fixtures/syntax/stray-tokens-in-sequence.ly` (token-level recovery).

## Incremental reparsing, the typed AST and the query engine

- **`incremental::reparse`** — reuses the syntax tree's green-tree interning to redo only the
  smallest subtree an edit actually touches: descends from the root through every node kind this
  crate knows how to reenter standalone (a top-level construct, a music-sequence item, an
  assignment's value), reentrant-reparses just that construct's own text, validates the attempt
  against three mode-boundary-escalation hazards (exact consumption, no trailing unterminated
  trivia, mode depth back at the base frame), and splices the result in — reusing every untouched
  sibling's green allocation by `Arc` identity. Falls back one level at a time, and ultimately to a
  full `crate::parser::parse`, whenever the attempt cannot be trusted; never fails.
- **`tests/differential_incremental.rs`** — a randomised differential-testing harness proving
  `reparse` and `parse` produce structurally identical trees (same `SyntaxKind`s at the same
  positions, same diagnostics) for 500+ single edits and 100+ sequences of five to twenty edits,
  across the whole fixture corpus including `errors/`.
- **`ast`** — a zero-copy typed layer over `SyntaxNode`/`SyntaxToken` (rust-analyzer's `AstNode`
  pattern, plus this crate's own `AstToken` for constructs — spanners, lyric syllables, string
  literals — that are bare tokens rather than dedicated nodes): `SourceFile`, `VersionDirective`,
  `IncludeDirective`, `Assignment`, `Score`/`Book`/`BookPart`/`Header`/`Paper`/`Layout`,
  `SequentialMusic`/`SimultaneousMusic`, `Note`/`Chord`/`Rest`/`Skip`/`PostfixEvent`/`SpannerToken`,
  `Repeat`/`Alternative`/`Tuplet`, `MusicFunctionCall`, `Markup`, the lyric/chord/figure/drum mode
  node shapes, and more — the accessor surface the semantic model walks.
- **`directives::scan_directives`** — pure syntax extraction of `\include`/`\version` from a
  `Parse`, no filesystem, no resolution; `IncludeSite`/`VersionDirective` carry a `TextRange`, not
  `lilycore::span::Span`, since this crate's `Parse` carries no `FileId` to build one from (see the
  module's own *No `FileId`, no `Span`* section).
- **`lilyproject::include::CstScanner`** replaces the prior hand-rolled `LineScanner` (deleted
  entirely, not demoted): parses the file with `lilyparse::parse` and reads its directives via
  `scan_directives`, verified to produce a byte-identical `IncludeGraph` to `LineScanner`'s own
  output across every project fixture, except where `CstScanner` is demonstrably more correct (an
  `\include` inside a comment or a string is never mistaken for a real one, by construction — the
  parser never produces an `IncludeStmt` node from text inside either).
- **`db`** — the incremental query engine (ADR-0003): `AnalysisHost` owns every tracked input
  (`set_file_text`, `apply_edit`, `set_include_resolution`) plus, additively,
  `set_builtin_db_version` — which `BuiltinDb` (if any) this host's own cold-start parses resolve
  markup-command arity against; see that method's own rustdoc for exactly which of this engine's
  parses it covers — and memoises the one value its own `apply_edit` needs warm, the previous
  `Parse`, so repeated edits chain through `reparse` instead of reparsing from scratch each time.
  `Snapshot`, obtained via `AnalysisHost::snapshot`, is an immutable, `Send + Sync` point-in-time
  view with its own private, lazily-filled cache, safe to query from another thread while the host
  keeps accepting edits: `parse`, `directives`, `include_edges`, and a derived, read-only
  `compilation_unit_closure` — the transitive closure reachable from a file through `include_edges`,
  computed from tracked inputs only. Every query takes a `lilycore::cancel::CancellationToken` and
  returns `None`, promptly, once it fires. `tests/db.rs` includes ADR-0003's own "rogue query"
  discipline demonstration: a test-only query that reads a value outside `AnalysisHost`'s tracked
  inputs, shown serving a stale result, in contrast with every real query here.
- **Deliberately not the `salsa` crate.** `db`'s own module documentation explains why: the query
  set is four fixed derivations over two input kinds, known in full at design time: this module
  implements salsa's *policy* — tracked inputs, memoised derived results, immutable snapshots — at
  that fixed granularity, not a generic incremental-computation engine.

## The builtin database and the semantic model

- **`builtins`** (`BuiltinDb`, `BuiltinDbVersion`, `schema`) — the offline generator
  (`cargo xtask gen-builtins`, outside this crate entirely — see `xtask`'s own rustdoc) extracts
  grobs, grob properties, interfaces, contexts, markup commands, music functions, note-name tables
  and drum-name tables from a real installation via Scheme probes, never by parsing `.ly`/`.scm`
  source; the result is embedded with `include_bytes!` and deserialised lazily, on first query, for
  at least 2.24.4 and 2.26.0 — proven to actually differ (167 vs. 163 grobs, 334 vs. 307 grob
  properties, and more, not two copies with a version label swapped).
- **`music`** (`Moment`, `Duration`, `Pitch`, `resolve_pitch`, `LanguageTimeline`, `SpannerPairing`)
  — exact-rational musical time throughout, verified against a real LilyPond's
  `ly:duration->number`/`ly:moment-main`/`ly:moment-grace`/`ly:moment<?` (`tests/moment_oracle.rs`,
  gated by `require_lilypond`): `Moment` derives `Ord` on `(main, grace)` in that field order, which
  is exactly the lexicographic-on-main-first comparison a real installation exhibits (see
  `docs/GLOSSARY.md`'s `moment` entry); pitch resolution is the real, language-aware answer to what
  the lexer defers, tracking `\language` across a file (and, via
  `LanguageTimeline::active_at_end`/`starting_from`, across an `\include` boundary in
  compilation-unit order); spanner pairing has the whole-file reach a single parse cannot.
- **`semantic`** (`SymbolTable`, `ContextTree`, `OverrideSite`, `collect_override_sites`,
  `replay_stack`) — the statically inferred context tree (explicit `\new`/`\context` nesting checked
  against `BuiltinDb`'s real `accepts`/`default_child` relationships, plus the implicit- context
  chain that produces), and `\override`/`\once`/`\tweak`/`\set`/`\revert` tracked as a real
  per-property-path stack with real scope and source site — the **static** half of property
  provenance only; a callback-computed value's real result still requires `groblens`/`grobtrace` and
  this crate never runs LilyPond to get one.
- **Markup-command arity comes from the database.** `parse_with_builtins(text, Some(db))` resolves
  real arity from `BuiltinDb::markup_command`; the existing `parse(text)` entry point is unchanged
  and keeps the honest zero-argument fallback for any caller with no database to hand — see
  `parser::markup::Parser::markup_arity`'s own rustdoc for why this is additive, not a breaking
  change to `AnalysisHost` or any other caller.
- **Three new fixtures**, each verified against a real LilyPond installation:
  `fixtures/syntax/language-mid-file.ly`, `fixtures/syntax/grace-note-at-start.ly` and
  `fixtures/overrides/mis-scoped-override.ly`.

## The index, diagnostics, formatter, fuzzing and conformance

- **`index`** (`Index`, `Definition`, `DefinitionKind`, `Reference`) — the cross-file definitions/
  references index, incremental via `db::Snapshot::index`. Every assignment and every
  `\new`/`\context Context = "name"` context alias is a definition; a zero-argument bare command
  word is a candidate reference (a call taking arguments is unambiguously a music-function call,
  never indexed here); resolution is deliberately permissive across files rather than modelling
  `\include`'s real splice order, which this crate does not build — see the module's own
  documentation for why that trade is the right one.
- **`diagnostics`** (`catalogue`, `convert`, `analyze_file`) — the `LP0001…` catalogue and the
  conversion from every fact the parser and the semantic model defer: `SyntaxError`,
  missing/outdated `\version`, an unresolved pitch, an unrecognised
  grob/property/interface/context/markup-command/ music-function name, a mis-scoped `\override`, and
  an unresolved `Index` reference. Every conversion is a pure function; `analyze_file` drives the
  whole pipeline over one file. `docs/DIAGNOSTICS.md` is the full reference.
- **`fmt`** (`format`, `format_range`, `FormatOptions`) — the canonical, CST-based formatter.
  Guaranteed idempotent and meaning-preserving, over the whole corpus, not merely asserted for the
  fixtures on hand. `docs/FORMATTING.md` is the full reference.
- **`crates/lilyparse/fuzz/`** — a `cargo-fuzz` target for `parser::parse`, with a minimised,
  committed corpus and a bounded CI job; zero crashes found while it was built.
- **`cargo xtask measure-conformance`** and **`docs/CONFORMANCE.md`** — the real, differential
  conformance measurement against GNU LilyPond this crate's parser has claimed since ADR-0002:
  123 fixtures, 90.2% agreement, every disagreement traced to a stated limitation.
- **`lilyforge fmt` and `lilyforge check`** (`apps/lilyforge-cli`) — the crate's command-line
  surface.

## What it does not implement yet

- Any CLI command from *this* crate directly — a parser is not itself a user-facing capability;
  `lilyforge fmt`/`check` (above) are `apps/lilyforge-cli`'s own commands, built on this crate's
  public API.
- Wiring a real `lilyproject::Workspace`'s resolved `IncludeGraph` into `AnalysisHost` — that is
  `lilyls`'s (`lilyls::analysis`): `AnalysisHost` is tested in isolation, with
  `set_include_resolution` fed by hand or by a test, not by this crate reaching into `lilyproject`
  (which it must never depend on) itself.
- Dynamic property provenance: `semantic::OverrideSite` is the static half only. What value a grob
  property actually takes at layout time, including a callback's real result, requires running
  LilyPond — `groblens`/`grobtrace`, never this crate.
- `\relative`'s pitch-interval resolution to absolute pitches, and full temporal-position walking
  over `<< … >>`/`\repeat volta`/`\repeat percent`/`\repeat tremolo` timing nuances —
  `music::Moment` and `music::Duration` give the exact-rational primitives; a whole-tree time-walker
  built on them is left until something needs it, rather than built speculatively ahead of a
  consumer.
- Context sharing by name (two `\new Staff = "up"` referring to the same running context) and any
  context-creation heuristic beyond a `default_child` chain — `semantic::ContextTree`'s own module
  documentation states this scope limit plainly.

## API reference

```bash
cargo doc --package lilyparse --no-deps --open
```

## Performance

Measured on **macOS 14.8.7 (Darwin 23.6.0), Apple Silicon (arm64)**, `cargo build --release`, GNU
LilyPond 2.26.0 not involved in these numbers (it is a development-time grammar-verification oracle
and a differential-testing gate only — see the crate rustdoc).

| Operation | Target (seed) | Measured |
|---|---|---|
| Lexing, per line, typical density | < 200 ns | **~49.7 ns/line**, on the corpus's largest fixture (`large/long-file`, 5 454 lines, 43 947 bytes) |
| Parsing the largest `large/` corpus fixture | < 30 ms | **~1.63 ms** |
| Round-trip check (`parse` + reconstruct + compare) over the whole corpus (121 fixtures) | < 500 ms | **~176 µs** for reconstruction alone (parsing itself is the row above; comparison is a `String` `==`, not separately measured) |
| Recovery overhead: one deliberate error, vs. the same fixture fixed | < 2× | **~1.05×** (`benches/lexer.rs`'s `recovery_overhead` group: the toplevel cascading-recovery fixture against the same source with the missing `}` restored) |
| `reparse` after a single-character edit, 10 000-line file, edit near the middle | < 5 ms | **~1.25 ms** |
| `reparse` after a single-character edit, worst case (forces full reparse via mode escalation) | < 30 ms | **~10.5 ms** |
| `AnalysisHost::apply_edit` overhead beyond `reparse` itself | < 1 ms | **~14 µs**, warm host (`examples/measure_incremental.rs`) — well under target, since the extra work is one more `Text::apply` call and two `FxHashMap` operations, not another parse |
| `Snapshot::compilation_unit_closure` over a 200-file closure, warm | < 5 ms | **~8 µs** |
| Escalation rate to full reparse over a realistic randomised edit sequence | measured and recorded, not gated | **~29%** (86/300), 300 pseudo-random single-character edits applied in sequence to the corpus's largest fixture — high because most candidate insertion points in real source text are inter-token trivia (`db`/`incremental`'s own documentation explains why an edit landing purely in trivia between two flat siblings correctly widens past the nearest node), not because typical, code-shaped edits escalate this often; the `near-the-middle` row above targets a token deliberately, for exactly this reason |
| `BuiltinDb::for_version` (first call, deserialisation) | < 5 ms | **~1.0–1.6 ms**, `2.26.0.postcard` (263 029 bytes), one-shot manual measurement (see below) |
| `BuiltinDb` query (grob/property/interface/context/markup/music-function/pitch-names), warm | < 100 ns | **5.7–28 ns**, every query kind (`benches/builtins.rs`) |
| Full semantic pass (`ContextTree::build` + `collect_override_sites`) over the largest `large/` fixture | < 100 ms | **~2.44 ms** |
| Memory: parsed-tree size vs. source size, largest fixture | recorded, not yet gated | see below |
| Memory: `AnalysisHost` retained after a 300-edit session, largest fixture | recorded, not yet gated (ADR-0003) | see below |
| Memory: embedded `BuiltinDb` size, per version | declared, measured | see below |

The analysis targets, measured the same way (`cargo run --release --example measure_analysis`):

| Operation | Target | Measured |
|---|---|---|
| `Index` construction, 50-file compilation unit, cold | < 50 ms | **~0.5–0.7 ms**, 50 files each shaped like `minimal/bare-note` (a typical included part; 50 copies of the corpus's single largest, most complex fixture instead would measure an adversarial worst case the target was never written against — see the example's own comment) |
| `Index` update after a single-file edit | < 5 ms | **~0.15–0.2 ms**, host warmed first (every file's parse already memoised via `AnalysisHost::apply_edit`) so only the edited file is reparsed before `Index::build` runs again over the whole (now cheaply obtained) closure — see below for why rebuilding the `Index` itself is still `O(whole closure)` |
| Full diagnostic conversion pass, largest `large/` fixture | < 50 ms | **~8–10 ms** |
| `format`, largest `large/` fixture | < 100 ms | **~1.0–1.2 ms** |
| `format_range` over a typical selection | < 5 ms | **~0.6–0.7 ms** |
| Idempotence check (`format` twice) overhead | < 2× a single `format` call | **~1.75–2.0×**, compared like-for-like: one parse+format cycle from source text against `is_idempotent`'s own parse+format+reparse+format |

**`Index::build` itself is not incremental** — only the per-file *parse* it consumes is
(`crate::db::Snapshot::parse`'s own memoisation). A `Snapshot::index` call always walks every file
in the compilation unit's closure fresh, even when only one file's parse actually changed; measured
directly against 50 copies of the corpus's largest fixture (`benches/analysis.rs`'s original shape,
before it was changed to the realistic-size measurement above), rebuilding the `Index` this way over
that adversarially large closure took on the order of 100 ms even with every parse already warm —
well past this table's `< 5 ms` update target. This is a real, open scope limit (an
incrementally-updatable `Index`, analogous to `reparse`'s own green-tree reuse), not a regression
hidden by this table's realistic-scale numbers: a typical project's included parts are short, which
is why the measurement above uses one, but a project genuinely built from many large files would not
see the same headroom.

These are seed numbers, not final gates — the budgets CI enforces are `docs/PERFORMANCE.md`'s — and
the workspace target is well inside every one of them — measured honestly rather than tuned to a
number that was itself a guess. Reproduce with:

```bash
cargo run --package lilyparse --release --example measure
cargo run --package lilyparse --release --example measure_incremental
cargo run --package lilyparse --release --example measure_analysis
cargo bench --package lilyparse
```

### Memory

The parsed tree over the largest fixture (`large/long-file`, 43 947 bytes, 5 454 lines) has **17 746
tokens**, whose interned text totals exactly 43 947 bytes — expected, since every source byte
belongs to exactly one token, grammar-shaped tree or flat one alike. Interning barely helps a file
this size: a 5 000-line score's tokens (note events, durations, words) are overwhelmingly unique, so
`TreeBuilder`'s token pool mostly avoids duplicating storage, not eliminating it. Node count grew
relative to the retired flat harness (every note, chord, duration and statement is now a real node,
not a bare token run), which is expected — a real grammar-shaped tree trades a flatter token list
for structure a consumer can actually query, and is exactly the trade reuse-on-edit and the semantic
layer need.

**The query engine's own number, per ADR-0003's declared cost**: after driving 300 pseudo-random
single-character edits through `AnalysisHost::apply_edit` on the same largest fixture, the host's
one memoised value — its `parse_cache` entry for that file — holds a tree of **18 036 tokens**,
totalling **44 247 bytes** of interned token text. Close to, and in the same range as, the
from-scratch figures above (a 300-edit session on a 43 947-byte file changes its length only
slightly), which is exactly the property `reparse`'s green-tree reuse exists to produce: an editing
session does not make the retained tree balloon relative to a single from-scratch parse of
similarly-sized text. `AnalysisHost` retains exactly one `Parse` per file it knows about — no
history, no undo log — so this number scales with open-file count and per-file size, not with edit
count. It is recorded, not gated.

### Embedded `BuiltinDb` size

Every binary depending on `lilyparse` now ships both embedded databases via `include_bytes!`
(`crates/lilyparse/data/*.postcard`), so their size is a declared cost, not an incidental one:

| Version | Size | Grobs | Grob properties | Interfaces | Contexts | Markup commands | Music functions | Languages | Drum names |
|---|---|---|---|---|---|---|---|---|---|
| 2.24.4 | **230 KiB** (236 425 bytes) | 163 | 307 | 164 | 41 | 185 | 168 | 16 | 127 |
| 2.26.0 | **256 KiB** (263 029 bytes) | 167 | 334 | 172 | 43 | 203 | 199 | 16 | 129 |

Regenerate with `cargo xtask gen-builtins --lilypond <path>`, once per installation; see
`docs/book/`'s developer guide for the full walkthrough. The two databases differing in every
column (never two copies with a version label swapped) is asserted by
`crate::builtins::db::tests::both_embedded_versions_are_reachable_exactly` and the version-specific
counts above, both reproducible from the committed `*.provenance.toml` sidecars.
