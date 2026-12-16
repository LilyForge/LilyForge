# Formatting

> **Purpose**: the reference for `lilyparse::fmt`'s canonical formatter — where each style rule
> comes from, the bounded scope this version covers, and the configuration surface.
> **Audience**: anyone whose file `lilyforge fmt` reformats differently than expected, and anyone
> extending the formatter's coverage.

---

## 0. Where the style comes from

`docs/LILYPOND-GRAMMAR.md` fixes the *grammar*; this document fixes a *style*. Two real, available
sources ground it, in the order of authority this document uses throughout:

1. **The corpus itself** (`fixtures/`), original LilyForge material, written in whatever canonical
   style this document settles on and used as the formatter's own golden-output test data
   (`crates/lilyparse/tests/format_semantics.rs`, `fmt::idempotence`'s corpus-wide property test).
2. **LilyPond's own shipped `.ly` library** (`ly/engraver-init.ly` and its neighbours) — real,
   human-written LilyPond source, two-space indented per nesting level, with `\context { … }`
   blocks and `\override` statements each on their own line. A genuine data point about how
   LilyPond source is conventionally written, cited as precedent here and nowhere treated as a
   specification handed down without reason.

Nothing here was invented from general programming-language-formatter conventions (Rust's,
JavaScript's) without checking against these two sources first — music notation source has idioms (a
chord's pitches, a run of similarly-shaped bars) a generic reindenter mishandles if it does not
account for them, which is why §2 below draws this formatter's scope narrowly rather than attempting
a fully general pretty-printer at once.

---

## 1. `FormatOptions` — the one configuration surface

```rust
pub struct FormatOptions {
    pub max_width: u32,
    pub indent_width: u32,
}
```

`lilyforge fmt` and `lilyls` both build one of these from `lilycore::config`'s layered configuration
rather than threading a longer parameter list: `FormatOptions` is the formatter's one configuration
surface.

- **`indent_width` defaults to `2`.** Grounded in §0's two sources: the corpus and
  `ly/engraver-init.ly` both use two spaces per level.
- **`max_width` defaults to `100`.** No LilyPond-specific convention exists to cite for `.ly`
  files; `100` is this workspace's own `rustfmt.toml` value, already governing every other
  language in this repository, used as the nearest real precedent rather than an arbitrary number.
- **Never enforced by truncating.** A construct this formatter's bounded scope does not
  independently break (§2) simply exceeds the width; `lilyparse::fmt::format` never produces
  invalid output to satisfy it.

---

## 2. The scope this version covers, stated plainly

Only **breakable containers** — the constructs delimited by `{ }` or `<< >>`:
`SequentialMusic`, `SimultaneousMusic`, every `\header`/`\layout`/`\paper`/`\midi`/`\score`/
`\book`/`\bookpart`/context-definition/`\with` block, `MarkupList`, `\lyricmode`/`\chordmode`/
`\figuremode`/`\drummode` bodies, and `\alternative` — participate in this formatter's break
preservation and width-driven wrapping (`crate::fmt::style::is_breakable_container`). A line break
the author introduced somewhere else (mid-`\override` statement, inside a chord's pitch list,
inside a property path) is **not** preserved: that whitespace is canonicalised to a single space
like any other inline gap.

This is a deliberate, bounded first version, not a defect: extending break-awareness to every
construct (a `RepeatExpr`'s own preamble, a `NewContextExpr`'s `\with` clause, a chord's pitch
list) is future work the `crate::fmt::style` module names explicitly as its own scope note.

Two constructs are handled specially regardless of this scope, because getting them wrong would
corrupt the file rather than merely reformat it plainly:

- **A line comment anywhere** forces every breakable-container ancestor broken — it consumes to
  end of line, so it can never sit inside a one-line rendering. The whitespace immediately
  following a line comment always gets a real newline, regardless of any other rule in force at
  that point (`crate::fmt::format::Renderer::render_whitespace`'s own priority order).
- **Embedded Scheme (`SchemeExpr`) is rendered verbatim, opaque.** ADR-0002: this crate never
  parses Scheme's own grammar, so it cannot safely re-indent one either. If its raw text already
  contains a newline, that still forces its container broken, for the same
  embed-a-newline-inside-one-line reason as a comment.

A same-line trailing comment (`c4 % note`) stays attached to what precedes it; a comment the
author already put on its own line keeps that break — independent of whether its enclosing
container is otherwise flat or broken.

---

## 3. Flat vs. broken, precisely

Every breakable container renders **flat** (one line) or **broken** (its delimiter, then one item
per line at one deeper indent, then the matching delimiter at the container's own indent) — exactly
the "if it fits on one line, keep it one line; otherwise break every element onto its own line"
heuristic `rustfmt` uses for match arms and struct literals, applied here at block granularity.

A container is forced **broken** when any of the following holds, computed bottom-up, purely from
the tree (`crate::fmt::style::compute_decisions`) — never from a live rendering pass, which is
what makes the decision stable and therefore idempotent (§5):

1. **The author already put a newline between two of its own direct items**: `{ c4\nd4 }` easily fits on one line under the default width,
   but the break the author already chose survives.
2. **It contains a line comment** among its own direct children's trivia (§2).
3. **A nested breakable container is itself broken** — broken-ness propagates outward, because a
   descendant that emits a real newline cannot be embedded in an ancestor's one-line rendering no
   matter how short the ancestor's own content is.
4. **Its flat-rendered width, at its estimated starting column, exceeds `max_width`.** The
   starting column is *estimated* as `breakable-container nesting depth × indent_width`, not
   tracked exactly during rendering — exact for the overwhelmingly common case (a broken
   container's items are indented flush) and an *underestimate* otherwise (a container sharing its
   line with preceding preamble tokens), which only ever makes this formatter keep something flat
   that a column-perfect implementation might have broken; it never produces invalid output either
   way.

Otherwise the container renders flat.

---

## 4. Comments and blank lines

Every comment token is copied verbatim, in its original position — never deleted, never moved.
Blank lines are preserved up to **one** (two consecutive newlines collapse to two; three or more
also collapse to two), at both the top level and inside a broken container's items — a user's
intentional paragraph spacing survives formatting, without an unbounded run of blank lines
accumulating across repeated formats.

---

## 5. Idempotence and meaning-preservation, proven

`format(format(x)) == format(x)` for every corpus fixture
(`crate::fmt::idempotence::tests::the_whole_fixture_corpus_is_idempotent`) — a property test, not
an assertion about the fixtures on hand alone: `is_idempotent` is `pub`, reusable by a future
`lilyls` sanity check or a `lilyforge fmt --check` self-test.

Meaning-preservation is proven directly: `crates/lilyparse/tests/format_semantics.rs` formats every
corpus fixture, reparses the result, and checks three things are byte-for-byte or value-for-value
identical before and after — the full significant-token sequence (kind and text, trivia excluded),
every resolved pitch, and every override site's grob/property/resolved-context. This holds by
construction, not by luck: `crate::fmt::format` rewrites only
[`SyntaxKind::Whitespace`](../crates/lilyparse/src/syntax/kind.rs) token *text* — never a token's
content, never the order or count of tokens — and every semantic computation in `crate::semantic`
and `crate::music` is built by walking the typed AST, which already filters trivia out before it
ever sees a token.

---

## 6. Range formatting

`lilyparse::fmt::format_range` extends the given byte range to the smallest enclosing renderable
unit — the nearest ancestor that is either a breakable container or a direct top-level child of
the source file — and returns the single `lilycore::text::TextEdit` that replaces exactly that
unit's own span with its canonical rendering, seeded at that unit's real starting depth (so a
range deep inside nested blocks is indented as if the whole file had been formatted, not naively
re-based to depth zero). This is deliberately more precise than "reformat the whole file": a
selection landing mid-construct is extended to a whole music expression, never to arbitrary
partial tokens, and the edit touches nothing outside that span.

---

## 7. Related documents

- [LILYPOND-GRAMMAR.md](LILYPOND-GRAMMAR.md) — the grammar this formatter's per-mode rendering
  walks.
- [CONVENTIONS.md](CONVENTIONS.md) §8 — the no-generated-output-committed discipline this
  document's own §0 follows for where the style comes from.
- [CLI.md](CLI.md) §4.8 — `lilyforge fmt`, the CLI surface over this module.
- `crates/lilyparse/src/fmt/` — the implementation: `style.rs` (breakable-container detection and
  the broken/flat decision), `format.rs` (the renderer), `idempotence.rs` (the property test).
