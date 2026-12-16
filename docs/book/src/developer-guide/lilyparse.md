# `lilyparse`: the mode stack, the lossless tree, and the parser

`lilyparse` is where LilyForge stops treating a score as a file to hand to an external process and
starts understanding it natively. It is built in layers. At the bottom, the **mode-stack lexer** and
the **lossless green/red syntax tree**, both proven correct (byte-exact round-trip, no panic on any
input) before a single grammar rule depended on them. On top, the **recursive-descent parser**
(`lilyparse::parser::parse`), which turns those tokens into a real, grammar-shaped tree — with error
recovery as a first-class design goal, not an afterthought. Then **incremental reparsing** and the
**typed AST layer** over the syntax tree, and the **incremental query engine** (`lilyparse::db`)
that makes the whole stack usable on every keystroke rather than only once per file open. Then
**meaning** rather than only what the source *says*, within the honest limit ADR-0002 draws: the
**builtin database** (`lilyparse::builtins::BuiltinDb`) extracted from a real installation, and the
**semantic model** (`lilyparse::semantic`, `lilyparse::music`) built by walking the typed AST
against it — never by executing Scheme. And finally the **cross-file index** (`lilyparse::index`),
**static diagnostics** (`lilyparse::diagnostics`, the `LP0001…` catalogue), the **canonical
formatter** (`lilyparse::fmt`), a `cargo-fuzz` target, and the **differential-conformance
measurement** against a real LilyPond that ADR-0002 promised from the start. `lilyforge fmt` and
`lilyforge check` expose it from the command line.

The full, evidence-cited grammar these two layers implement lives in
[`docs/LILYPOND-GRAMMAR.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/LILYPOND-GRAMMAR.md).
This page is the worked example; that document is the specification.

## Why a mode *stack*, not a mode variable

LilyPond's lexer is not one grammar — it is several, switched between depending on what is
currently being read. Inside `\markup { \bold { \italic "x" } }`, ordinary music syntax does not
apply; inside `#( … )`, LilyPond syntax does not apply at all, Scheme's does; and `#{ … #}` can
switch back to LilyPond syntax *from inside* that Scheme expression, arbitrarily deep. A single
"current mode" variable cannot express "when this `}` closes, go back to whatever was three levels
out" — only a stack can.

`lilyparse::lexer::Mode` is that stack's element type:

```rust
pub enum Mode {
    LilyPond, Chords, Lyrics, Markup, Figures, Drums,
    String, SchemeString,
    Scheme { paren_depth: u32 },
    LilyInScheme,
}
```

Two things about this are less obvious than they look:

**`LilyPond`, `Chords`, `Lyrics`, `Markup`, `Figures`, and `Drums` are lexed identically.** The
grammar document's own transition table shows the same entry/exit/comment/nesting behaviour for all
six; the only thing that differs between them is which *grammar rule* — the parser's job — a bare
word gets checked against afterward. The lexer therefore drives all six through one scanning
function and only pushes a specific one of them when the mode-switching command is **immediately
followed by `{`** — the one case where the region's extent is lexically unambiguous. A bare,
unbraced markup argument (`\markup \bold c4`) is lexed in whatever mode was already active, because
resolving its true extent in general needs grammar (sometimes Scheme execution) this lexer does not
have — pushing a mode that could never be correctly popped again would be a worse approximation than
not pushing one at all.

**`Scheme` reads exactly one datum, not a fixed region.** `#(+ 1 2)` and a bare `#t` both open a
`Scheme` frame; the first pops when its outermost `)` closes, the second pops the instant that one
atom is read. The frame's own `paren_depth` field tracks how deep the *current* list/vector
nesting is, and that depth is exactly what decides whether `#{ … #}` — LilyPond's own escape back
out of Scheme — is reachable at all: **only mid-datum** (`paren_depth >= 1`, or a longer prefix
chain still awaiting its atom), never at the very start of a fresh read. This is the specific,
counter-intuitive fact `docs/LILYPOND-GRAMMAR.md` §3 calls finding 3:

```lilypond
%% Accepted — #{ #} reached while already inside the open #( … ) list.
melody = #(let ((x #{ c4 d4 #})) x)

%% Rejected — #{ reached directly after `=`, no enclosing Scheme read open yet.
melody = #{ c4 d4 e4 f4 #}
```

The second form fails because Guile's *own* reader is what handles a bare `#`, and Guile has its
own, unrelated `#{ symbol }#` extended-symbol syntax that intercepts `#{` first. `lilyparse`
replicates the observable shape of that failure (`TokenKind::UnrecognizedSchemeExtendedSymbol`)
without trying to reproduce Guile's internal algorithm — see that variant's rustdoc for the exact
reasoning, and `fixtures/syntax/scheme-sandwich-bare-rejected.ly` for the corpus fixture.

## Reading a green/red tree

Two trees exist for one syntax tree, layered on top of each other, following rust-analyzer's
`rowan` design:

- The **green tree** (`syntax::GreenNode`/`GreenToken`) is interned and position-free. A node
  knows its kind and its children's *widths*, never an absolute offset. Structurally identical
  subtrees — an empty markup argument list, which appears constantly in a real score — share one
  allocation, because `syntax::builder::TreeBuilder` interns bottom-up: by the time a parent node
  is built, its children have already passed through the same pool, so comparing children by
  *pointer identity* is exactly as correct as comparing full structure would be.
- The **red tree** (`syntax::SyntaxNode`/`SyntaxToken`) is a positioned *view* over a green tree,
  built lazily as you walk it. It carries an absolute `TextSize` offset and a parent link,
  computed the moment you ask for a child — never for the whole tree up front, which is what makes
  the green tree's memory saving real rather than theoretical.

A worked example, using `lilyparse::parser::parse` — the real, grammar-driven builder (an earlier
harness, `tokenize_flat`, is retired now that a real parser exists to exercise the tree machinery
honestly; see `crate::parser`'s module rustdoc for why it was deleted rather than kept alongside
it):

```rust
use lilycore::text::Text;
use lilyparse::parse;

let text = Text::from_str("{ c4 d4 e4 f4 }")?;
let result = parse(&text);                 // never fails — see below
let root = result.syntax();                // a positioned view, built on demand

assert!(result.ok());                       // no recovery was needed for well-formed input
assert_eq!(root.text(), "{ c4 d4 e4 f4 }"); // byte-exact round trip: ADR-0001's guarantee, still

// The tree now has real grammatical structure, not a flat token dump.
let sequence = root.children().next().unwrap();
assert_eq!(format!("{:?}", sequence.kind()), "SequentialMusic");
```

## Error recovery: two shapes, chosen by what the bad token means

`parse` never fails — there is no `Result`; a parser that cannot fail to produce *something* is the
whole point of error recovery. Every grammar production either accepts a token as ordinary content,
or does one of two things, chosen by what the token means where it was found
(`crate::parser::recovery`):

1. **Token-level, forgiving.** A token that cannot start anything the current production
   recognises, but is not itself evidence that an *enclosing* construct is unclosed (a stray `@`),
   is wrapped in one `ErrorNode` covering just that token, one diagnostic is recorded, and the
   surrounding node keeps going.
2. **Construct-level, silent.** A token that is itself the start of a *different* top-level
   construct, reached while a sequence is still open, closes that sequence with **one** diagnostic
   naming what was expected — and does **not** consume the token, so whatever actually owns it (the
   top-level driver loop) parses it next.

The second rule is what turns real LilyPond's cascading failures into LilyForge's single, accurate
ones. Two examples, verified on GNU LilyPond 2.26.0 and reproduced as
`fixtures/errors/unbalanced-brace-toplevel-cascade.ly` and
`fixtures/errors/unbalanced-brace-in-assignment-cascade.ly`:

**An unclosed top-level `\score`.**

```lilypond
\score { { c4 d e f }
\score { { g4 a b c } }
```

| | Real LilyPond 2.26.0 | LilyForge |
|---|---|---|
| Diagnostics | 1 (`syntax error, unexpected \score, expecting '}'`), then `fatal error` | 1 (`expected '}' to close this construct, found`` `\score` ``) |
| The second `\score` | **Never reached.** The whole file fails; nothing about the second score is parsed, checked, or reported on. | Parsed normally, as a **sibling** top-level `ScoreBlock` — not nested inside the first, broken one. |

**An unclosed brace inside an assignment.**

```lilypond
music = { c4 d4 e4
\score { \music }
```

| | Real LilyPond 2.26.0 | LilyForge |
|---|---|---|
| Diagnostics | 4: `unexpected \score`; `unknown command: `\music''; `string outside of text script`; `unexpected end of input` | 1: `expected '}' to close this construct, found`` `\score` `` |
| Why real LilyPond's other three are noise | The unclosed `{` breaks the assignment, so `music` is never bound — which is *why* `\music` is "unknown", which is *why* the parser then misreads the rest of the line as string/text-script content. One root cause, three derived, misleading restatements of it. | Not produced at all: the assignment closes with one diagnostic at the true point of failure, and `\score { \music }` parses as its own well-formed (if semantically unresolved) construct. |

Both scenarios are `crates/lilyparse/tests/recovery.rs`'s first two tests, asserting the exact
diagnostic count and the resulting tree shape — not merely described here.

**Recovery *within* an already-open sequence is comparatively forgiving**, matching real
LilyPond's own behaviour there: `{ c4 d4 @@@ e4 f4 }` produces three "Ignoring non-music
expression" warnings in real LilyPond (one per stray `@`) and compiles; LilyForge produces three
`ErrorNode`-wrapped tokens and keeps `e4 f4` as ordinary notes in the same `SequentialMusic` —
`fixtures/syntax/stray-tokens-in-sequence.ly`, `tests/recovery.rs`'s third test.

## Markup arity, and why it cannot be guessed

A markup command's arity is genuinely not recoverable from surrounding syntax — `\bold`'s is *known*
(exactly one markup argument), not inferred from what follows, which is what keeps
`\bold "x" \italic "y"` from `\bold` swallowing `\italic`'s argument. `lilyparse` reads it from the
builtin database's real extraction of `scm/lily/define-markup-commands.scm` (`parse_with_builtins`),
never from memory of the LilyPond manual. Without a database, and for any command the database does
not know, it falls back to zero arguments: the honest rule `docs/LILYPOND-GRAMMAR.md` §7 states for
every construct this crate cannot know the arity of, never a guess dressed up as certainty.

## Incremental reparsing: reusing the interned tree, not rebuilding it

A language server calls `parse` on every keystroke. Re-lexing and re-parsing a 200-page score from
scratch each time is not viable, and ADR-0001's green-tree interning is exactly what makes *not*
doing that possible: `lilyparse::incremental::reparse` finds the smallest node whose text fully
contains an edit, reparses **just that construct's own text**, and splices the result back into the
old tree — every untouched sibling keeps its original `Arc` allocation, by identity, not merely by
value.

```rust
use lilycore::span::{TextRange, TextSize};
use lilycore::text::{Text, TextEdit, TextEdits};
use lilyparse::incremental::reparse;
use lilyparse::parser::parse;

let old_text = Text::from_str("music = { c4 d4 e4 }\n\\score { \\music }\n")?;
let old_parse = parse(&old_text);

// Edit deep inside `music`'s own value — `\score` never changes.
let edits = TextEdits::new(vec![TextEdit::new(
    TextRange::new(TextSize::new(17), TextSize::new(17))?,
    " f4",
)])?;
let new_parse = reparse(&old_parse, &old_text, &edits);

// The untouched `\score` construct is the *same allocation*, not merely an equal one.
let old_score = &old_parse.top_level()[1];
let new_score = &new_parse.top_level()[1];
assert_eq!(old_score.green(), new_score.green());
```

**Descent only goes as deep as it can trust.** It follows a top-level construct into a music
sequence, into an assignment's own value — every node kind `lilyparse` knows how to reenter with a
*fresh* lexer and get the same answer a whole-file parse would have given. It stops at a
`\score`/`\book`/`\markup`/`\lyricmode`/embedded-Scheme boundary, because reentering one of those in
isolation would mean guessing what ambient lexer mode a fresh parser should start in — exactly the
hazard `crate::parser::reentry`'s module documentation exists to explain. Reparsing that whole
construct wholesale is still far cheaper than reparsing the file, and, more importantly, still
correct.

**Every reentrant attempt is validated before it is trusted**, against three ways an edit can make
the assumed boundary wrong: the reparsed construct must consume every byte it was given; its last
token must not be an unterminated string/comment/Scheme region; and the lexer's mode stack must be
back at its base frame. Any failure widens to the parent and tries again — `reparse` never fails,
it only ever falls back, down to a full `parse` of the whole file as the last resort.

A 600-case randomised differential-testing harness (`tests/differential_incremental.rs`) proves
`reparse` produces a tree structurally identical to `parse(&new_text)` for single edits and for
sequences of five to twenty edits, across the whole fixture corpus, including `errors/` — an
edit that does not fix an already-invalid file must still reparse identically to a from-scratch
parse of the edited, still-invalid text.

## The typed AST layer

`SyntaxNode`/`SyntaxKind` are grammar-shaped but untyped — `node.kind() == SyntaxKind::Assignment`
tells you what you found, not how to ask it "what's your value?" without hand-rolling a child walk
every time. `lilyparse::ast` is a zero-copy typed layer on top, in rust-analyzer's `AstNode`
pattern:

```rust
use lilycore::text::Text;
use lilyparse::ast::{AstNode, Assignment};
use lilyparse::parse;

let text = Text::from_str("music = { c4 d4 e4 }\n")?;
let result = parse(&text);
let root = result.syntax();

let assignment = root.children().find_map(Assignment::cast).unwrap();
assert_eq!(assignment.name().unwrap().text(), "music");
```

Every `AstNode` impl (`Assignment`, `Score`, `SequentialMusic`, `Note`, …) is a thin, `Clone`able
wrapper around one `SyntaxNode` — `cast` either succeeds or returns `None`, there is no fallible
downcast that panics, and `.syntax()` always gets you back to the untyped tree underneath. A
sibling trait, `AstToken`, covers the handful of constructs — spanners, lyric syllables, string
literals — that are bare tokens in the grammar and never get a dedicated `SyntaxKind` node of their
own.

## The incremental query engine

Parsing is one layer. A real editing session needs `\version`/`\include` extraction, symbol tables
and diagnostics, all derived from parses, all needing to stay correct as the user keeps typing
across possibly many files linked by `\include`. ADR-0003 answers this with a memoised,
dependency-tracked query database in the style of `salsa`:

```rust
use lilycore::cancel::CancellationToken;
use lilycore::id::FileId;
use lilycore::text::Text;
use lilyparse::db::AnalysisHost;

let mut host = AnalysisHost::new();
let file = FileId::from_raw(0);
host.set_file_text(file, Text::from_str("\\include \"parts.ly\"\nmusic = { c4 }\n")?);

let token = CancellationToken::new();
let snapshot = host.snapshot();
let directives = snapshot.directives(file, &token).unwrap();
assert_eq!(directives.includes.len(), 1);
```

**`AnalysisHost`** owns every input explicitly — `set_file_text`, `apply_edit`,
`set_include_resolution` — and nothing else: no query here ever reaches into the filesystem or
`lilyproject` to resolve an `\include` itself, because a query that reads something outside the
tracked-input mechanism is exactly the bug ADR-0003 warns is silently wrong until the untracked
value changes. `tests/db.rs` includes a deliberate, test-only demonstration of that failure mode —
a "rogue" query reading a value `AnalysisHost` never tracks, shown serving a stale answer — set
directly against every real query here, which does not share its mistake.

**`Snapshot`**, obtained via `AnalysisHost::snapshot`, is an immutable, `Send + Sync` point-in-time
view: safe to query from another thread while the host keeps accepting edits, because a snapshot's
results never change underneath the holder. Every query takes a `CancellationToken` and returns
`None`, promptly, once it fires — including `compilation_unit_closure`, the transitive closure of
files reachable through `include_edges`, which checks its token once per file visited rather than
only at entry.

`lilyparse::db` is deliberately not the `salsa` crate itself — its own module documentation explains
why: four fixed derivations over two input kinds is a small enough, known-in-full-upfront shape that
a generic, macro-driven incremental-computation engine would be premature infrastructure, and not
the *policy* ADR-0003 actually asks for (tracked inputs, memoised results, invalidation from the
dependency graph, immutable snapshots), which this module does implement, at the granularity the
queries need.

## The builtin database, and regenerating it for a new LilyPond release

`lilyparse` never invokes LilyPond and never depends on `lilytool` — but the builtin database
(grobs, grob properties, interfaces, contexts, markup commands, music functions, note-name and
drum-name tables) is inherently *about* a specific installation, and reading it correctly means
asking Guile, not re-parsing `.ly`/`.scm` source with this crate's own parser (that would defeat the
entire point of consulting a real installation). The tension is resolved by splitting the work
across the layer boundary rather than crossing it:

- **`cargo xtask gen-builtins`** does the asking. `xtask` is excluded from the workspace's layered
  dependency graph (`layers.toml`) and is therefore free to depend on `lilytool` (toolchain
  discovery) and on `lilyparse::builtins::schema` (so the wire format the generator writes and the
  format `BuiltinDb` reads back are the same Rust type) — the first and, so far, only two edges
  `layers.toml`'s `[[permitted]]` list grants it.
- The generator compiles a throwaway `.ly` file whose toplevel `#(begin ...)` block runs *after*
  the standard initialisation files have loaded, so bindings like `all-grob-descriptions`,
  `$defaultlayout`, `drumPitchNames` and `language-pitch-names` are already in scope. Every
  extraction section is wrapped in its own `catch`, so a future LilyPond release renaming or
  removing one variable is reported by name — which section, which Guile error key, which
  arguments — rather than silently losing the rest of the database.
- The probe writes one S-expression, in a small tagged shape `xtask/src/sexpr.rs` reads back
  (`crate::sexpr::Sexpr`), to a path named by an environment variable — never to stdout, which
  LilyPond's own progress messages already share. A grob property whose default is a Scheme
  procedure (or an `ly:make-unpure-pure-container`, which wraps two of them) is tagged `(cb "name")`
  — recorded by name, never as executable data, and never by `write`-ing the value directly, which
  would embed an anonymous procedure's *memory address* and silently break the "idempotent and
  diffable" requirement between two runs of the same LilyPond on the same input.
- The result is serialised with `postcard` and committed to `crates/lilyparse/data/*.postcard`,
  embedded via `include_bytes!` and deserialised lazily, on first query, behind a `OnceLock`.

**Regenerate for a new release** — for example, when a new LilyPond version ships:

```bash
cargo xtask gen-builtins --lilypond /path/to/new/lilypond --timeout-seconds 180
```

This writes `crates/lilyparse/data/<version>.postcard` and a matching
`<version>.provenance.toml` sidecar recording the generating binary, the counts extracted, and the
output's byte size. Add a matching `static EMBEDDED_<VERSION>: Embedded` entry in
`crates/lilyparse/src/builtins/db.rs`'s `all_embedded` and its own `include_bytes!` line, and add a
test asserting the new database differs from at least one already-embedded version in some
recorded respect — never trust that regenerating the same version twice, or adding a new one,
actually captured real data without checking.

## Worked example: override-site tracking

`semantic::OverrideSite` is the static half of property provenance — where an
`\override`/`\once`/`\tweak`/`\set`/`\revert` was issued and in what context, never what value a
grob property actually resolves to at layout time (that is `groblens`/`grobtrace`). Given:

```lilypond
\version "2.24.0"
\new Staff {
  \new Voice {
    \override StaffSymbol.color = #red
    c4 d4
  }
}
```

`StaffSymbol` is created at `Staff` level, not `Voice` — a real, common mistake
(`docs/GLOSSARY.md`'s `\override` entry names it as the commonest source of an override that
appears to do nothing). Building the semantic model over this file:

```rust
use lilycore::text::Text;
use lilyparse::builtins::{BuiltinDb, BuiltinDbVersion};
use lilyparse::parser::parse;
use lilyparse::semantic::{collect_override_sites, ContextTree};

let db = BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).unwrap();
let text = Text::from_str(
    "\\new Staff { \\new Voice { \\override StaffSymbol.color = #red c4 d4 } }",
)
.unwrap();
let parsed = parse(&text);
let root = parsed.syntax();

let tree = ContextTree::build(&root, db);
let sites = collect_override_sites(&root, &tree);

let site = &sites[0];
assert_eq!(site.grob, "StaffSymbol");
assert_eq!(site.property_path, vec!["color".to_owned()]);
// The *actual* context this override was issued in — Voice, not Staff. This crate never
// decides whether that is a mistake; it makes the fact representable at all, for the
// diagnostic layer to turn into a diagnostic.
assert_eq!(site.context.context_type.as_deref(), Some("Voice"));
```

Nothing here says "this is wrong" — `OverrideSite` is a fact carrying a real, resolved `ContextRef`,
a `TextRange`, and a `kind`. The diagnostic layer is what compares `site.context.context_type`
against which context `StaffSymbol` is actually created in (via `db.grob("StaffSymbol")`'s
interfaces, cross-referenced against which contexts' engravers create it) and decide whether to
raise `LP00NN: this override cannot affect StaffSymbol from Voice`. Replaying the same sites through
`semantic::replay_stack` for a sequence of `\override`s and `\revert`s on the same property path
gives the stack contents at any point — most recent last, exactly `docs/GLOSSARY.md`'s `\revert`
entry describes.

## Adding a new diagnostic code

The `LP0001…` catalogue (`docs/DIAGNOSTICS.md` is the full reference) is deliberately mechanical to
extend, in four steps:

1. **Add the `const`** in `crates/lilyparse/src/diagnostics/catalogue.rs`, at the next free number:

   ```rust
   pub const MY_NEW_PROBLEM: DiagnosticCode = DiagnosticCode::new(CodeProducer::LilyParse, 8);
   ```

   Never renumber an existing entry, and never skip `LP0001` — it is `lilycore::diagnostic::
   DiagnosticCode`'s own reserved doctest example ("missing `\version`"), fixed from the start.

2. **Write the conversion function** in `diagnostics/convert.rs`. It must be a **pure** function
   from an already-computed fact (plus a `FileId`, and whatever small amount of context — a
   `BuiltinDb`, a `ContextTree` — the fact alone does not carry) to a `lilycore::diagnostic::
   Diagnostic`, or an `Option<Diagnostic>` when the fact might not be a problem at all. No new
   analysis happens here: if answering the question needs walking the AST again, that walk belongs
   in `crate::semantic`/`crate::music`/`crate::index`, and this function only turns its
   already-computed output into a message.

3. **Wire it into `analyze_file`** (`diagnostics/analyze.rs`), the one entry point that drives the
   whole pipeline over a file — the function `lilyforge check` (and, eventually, `lilyls`) calls
   for "every diagnostic in this file."

4. **Add a row to `docs/DIAGNOSTICS.md`** and **at least one test** asserting the exact code,
   severity, message content, and suggested fix where one exists — the same discipline every
   existing entry in `diagnostics/convert.rs`'s own test module follows.

If the new diagnostic needs a suggestion (a typo'd name, an unresolved reference), reuse
`diagnostics::suggest` — bounded Levenshtein distance, capped at two results — rather than writing
a second suggestion mechanism; see `docs/DIAGNOSTICS.md` §5 for exactly how it is bounded and why.

## The cross-file index

`lilyparse::index::Index` answers two questions per compilation unit: where is `name` *defined*
(`Index::definitions`), and where is it *used* (`Index::references`, each resolved to a definition
or `None`). The one subtlety worth knowing before reading the code: a
[`crate::ast::MusicFunctionCall`] is genuinely ambiguous between "call a music function" and
"reference a previously assigned identifier" — `\myMelody` alone could be either — **except** that
referencing an identifier never takes arguments, so `Index` treats only the zero-argument shape as
a candidate reference; a call with arguments is unambiguously a function call and is judged instead
by `diagnostics::unknown_music_function_diagnostic` against `BuiltinDb`. `Index` itself carries no
`BuiltinDb` dependency at all — resolving a zero-argument call against builtin names, as opposed to
the compilation unit's own definitions, is `diagnostics::convert::unresolved_reference_diagnostic`'s
job, which checks `BuiltinDb::music_function` before ever reporting `LP0007`.

`Index::build` takes `(FileId, SyntaxNode)` pairs directly rather than reaching into `lilyproject`
for the include graph itself — the same dependency-direction discipline `AnalysisHost` holds.
`crate::db::Snapshot::index` is the incremental, memoised entry point most callers want; it builds
the pair list from `Snapshot::compilation_unit_closure`, which is itself a read-only walk over
already-memoised per-file parses.

## The canonical formatter, and its one deliberate scope limit

`lilyparse::fmt::format`/`format_range` rewrite only `SyntaxKind::Whitespace` token *text* — never
a token's content, never the order or count of tokens — which is what makes meaning-preservation a
property of the design rather than something proven only after the fact (still checked directly,
over the whole corpus, by `tests/format_semantics.rs`).

The one thing worth knowing before extending it: only **breakable containers** — constructs
delimited by `{ }`/`<< >>` (`fmt::style::is_breakable_container`) — get this formatter's
break-preservation and width-driven wrapping. A break the author put somewhere else (mid-statement,
inside a chord's pitch list) is canonicalised to a single space like any other inline gap. This is
a bounded, documented first version (`docs/FORMATTING.md` §2), not a defect discovered later;
extending break-awareness to more constructs is real future work, done by adding more kinds to
`is_breakable_container` and its matching delimiter/preamble handling in `fmt::style` and
`fmt::format`, not by changing the algorithm's shape.

## Fuzzing

`crates/lilyparse/fuzz/` is a standalone `cargo-fuzz` crate (its own `[workspace]` table, invisible
to `cargo metadata` at the repository root and to `cargo xtask check-layers`) fuzzing
`parser::parse` with `libfuzzer-sys`'s `&str`-typed harness. Run it with:

```bash
rustup toolchain install nightly
cargo install cargo-fuzz --locked
cd crates/lilyparse/fuzz && cargo +nightly fuzz run parse
```

The committed, minimised corpus at `fuzz/corpus/parse/` is replayed on **stable** Rust, in the
ordinary test suite, by `tests/fuzz_corpus.rs` — no nightly or `cargo-fuzz` needed for that half.
See `fuzz/README.md` for the corpus-commit policy and how to regenerate it after a grammar change.

## Reading `docs/CONFORMANCE.md`

`docs/CONFORMANCE.md` is generated, never hand-edited, by `cargo xtask measure-conformance`
(`xtask/src/command/measure_conformance.rs`), which compiles the whole fixture corpus with a real
LilyPond (reusing `lilyfixtures::verify`, the same harness `lilyforge fixtures verify` already
uses) and parses it with `lilyparse`, classifying every fixture into one of four outcomes: both
accept, both reject, a **false rejection** (LilyPond accepts, lilyparse rejects — the more
concerning class), or a **false acceptance** (LilyPond rejects, lilyparse accepts). The one
definition worth internalising before reading a false-rejection row as alarming: "lilyparse
accepts" means `Parse::ok()` — zero recorded `SyntaxError`s — not "produced a tree" (`parse` always
produces something; that would make the whole measurement vacuous). A LilyPond warning and a
lilyparse recovered `SyntaxError` are the same kind of event and both count as "accepts" — see the
report's own §3 entry for `syntax/stray-tokens-in-sequence`, which is exactly this edge, not a bug.

Every disagreement the report lists is either traced to `KNOWN_LIMITATIONS`
(`measure_conformance.rs`'s own const table, one hand-written explanation per fixture id) or
rendered `**UNEXPLAINED**`. Regenerating the report after a change: run the command again, and
review the diff — a new `**UNEXPLAINED**` row is either a genuine regression (fixed before the
regenerated report is committed) or a newly discovered, real limitation (added to
`KNOWN_LIMITATIONS` with the same one-line discipline as every existing entry, then re-run).

## Where to look next

- `docs/LILYPOND-GRAMMAR.md` — every lexical claim above, cited against a real `lilypond`
  invocation or a runtime-shipped Scheme source.
- `crates/lilyparse/src/lexer/` — `mode.rs` (the stack), `scheme.rs` (the Scheme-reader-aware
  sub-lexer, including why its datum-skipper is an explicit loop rather than recursion), `strings.rs`.
- `crates/lilyparse/src/syntax/` — `green.rs`, `red.rs`, `builder.rs`.
- `crates/lilyparse/src/parser/` — `driver.rs` (the token buffer, `Parse`/`SyntaxError`, and
  `parse`/`parse_with_builtins`), `recovery.rs` (the two recovery shapes above), `music.rs`,
  `structure.rs`, `markup.rs` (`Parser::markup_arity`, reading the builtin database), `modes.rs`.
- `crates/lilyparse/tests/round_trip.rs` and `tests/no_panic.rs` — the corpus-wide proofs, now
  against the real parser.
- `crates/lilyparse/tests/recovery.rs`, `tests/golden_tree.rs`, `tests/differential.rs` — the
  recovery, tree-shape, and real-LilyPond-gated proofs.
- `crates/lilyparse/src/incremental/reparse.rs` — the descent algorithm and, in its own module
  documentation, the full account of the three mode-boundary-escalation hazards it defends against.
- `crates/lilyparse/src/parser/reentry.rs` — the narrow bridge that lets `incremental` reenter the
  grammar for one construct in isolation, and why doing so from a fresh lexer is correct, not merely
  fast.
- `crates/lilyparse/src/ast/` — `node.rs` (the `AstNode`/`AstToken` traits), `nodes.rs` (every typed
  wrapper).
- `crates/lilyparse/src/directives.rs` — `scan_directives`, and why `IncludeSite`/`VersionDirective`
  carry a `TextRange` rather than `lilycore::span::Span`.
- `crates/lilyparse/src/db/` — `host.rs` (`AnalysisHost`), `snapshot.rs` (`Snapshot` and its private
  memoisation cache), `queries.rs` (the pure derivation functions), and `mod.rs`'s own documentation
  for the full dependency graph this module tracks and why it is not the `salsa` crate.
- `crates/lilyparse/tests/differential_incremental.rs` and `tests/incremental.rs` — the randomised
  proof and the targeted regression tests for each escalation hazard.
- `crates/lilyparse/tests/db.rs` — the query-engine tests, including the "rogue query" discipline
  demonstration.
- `crates/lilyproject/src/include.rs` — `CstScanner`, the replacement for the hand-rolled
  `LineScanner`.
- `crates/lilyparse/src/builtins/` — `schema.rs` (the wire-format types both the generator and
  `BuiltinDb` share), `db.rs` (`BuiltinDb`, the embedded `OnceLock`s, `for_version`'s selection
  rule).
- `crates/lilyparse/src/music/` — `moment.rs`, `duration.rs`, `pitch.rs` (`resolve_pitch`,
  `LanguageTimeline`), `spanner.rs` (`SpannerPairing`).
- `crates/lilyparse/src/semantic/` — `symbols.rs` (`SymbolTable`), `context_tree.rs`
  (`ContextTree`, `Nesting`), `overrides.rs` (`OverrideSite`, `collect_override_sites`,
  `replay_stack`).
- `xtask/src/command/gen_builtins.rs` and `gen_builtins_probe.scm` — the generator and its
  embedded Scheme probe; `xtask/src/sexpr.rs` — the narrow S-expression reader that reads the
  probe's output back.
- `crates/lilyparse/tests/moment_oracle.rs` — the `moment`/`duration` oracle comparisons against a
  real, installed LilyPond, gated by `require_lilypond`.
- `fixtures/syntax/language-mid-file.ly`, `fixtures/syntax/grace-note-at-start.ly`,
  `fixtures/overrides/mis-scoped-override.ly` — the semantic model's three dedicated fixtures.
- `crates/lilyparse/src/index.rs` — `Index`, `Definition`, `Reference`, and the zero-vs-nonzero-
  argument split this page's own *cross-file index* section explains.
- `crates/lilyparse/src/diagnostics/` — `catalogue.rs` (the codes), `convert.rs` (the pure
  conversions and their tests), `analyze.rs` (`analyze_file`).
- `crates/lilyparse/src/fmt/` — `style.rs` (breakable-container detection and the broken/flat
  decision), `format.rs` (the renderer), `idempotence.rs` (the corpus-wide property test).
- `crates/lilyparse/tests/format_semantics.rs` — the meaning-preservation proof.
- `crates/lilyparse/fuzz/` — the `cargo-fuzz` crate; `tests/fuzz_corpus.rs` — its corpus replayed
  on stable Rust.
- `xtask/src/command/measure_conformance.rs` — the differential-conformance harness;
  `docs/CONFORMANCE.md` — its published output.
- `apps/lilyforge-cli/src/cmd/fmt.rs` and `cmd/check.rs` — `lilyforge fmt`/`check`, `docs/CLI.md`
  §4.8–4.9.
- `docs/DIAGNOSTICS.md`, `docs/FORMATTING.md` — the full references this page's own new sections
  summarise.
