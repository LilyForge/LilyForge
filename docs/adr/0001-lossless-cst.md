# ADR-0001 — Lossless concrete syntax tree

**Status**: Accepted

## Context

`lilyparse` must serve several consumers with conflicting needs. A language server needs a tree
that survives syntactically invalid input, because a file is invalid most of the time while
someone is typing in it. A formatter needs to know about whitespace and comments. Refactorings
such as "extract variable" or "insert this `\override` here" must rewrite source without
disturbing anything else on the page. And the Override Generator must insert
generated code at a computed position in a file the user has hand-formatted, without reflowing it.

A conventional abstract syntax tree discards whitespace, comments and exact token text. Everything
above then becomes impossible or approximate: a formatter cannot preserve the author's deliberate
line breaks, and any rewrite has to be done by string surgery on byte offsets, which breaks as soon
as two edits overlap.

LilyPond source also contains material a parser cannot fully interpret — embedded Guile Scheme,
user-defined music functions with unknown signatures — but which must still round-trip untouched.

## Decision

Represent parsed source as a **lossless concrete syntax tree** in the style of rust-analyzer's
`rowan`: an interned, immutable **green tree** holding node kinds, token text and widths with no
absolute positions, and a lightweight **red tree** layered on top providing absolute offsets and
parent links on demand.

The tree preserves every byte of input, including whitespace, comments and unparsed regions.
Concatenating the tokens of any tree reproduces the source **byte for byte**. This round-trip
property is enforced by a property test over the whole fixture corpus.

Untyped `SyntaxNode` access is the substrate; a typed AST layer provides
zero-copy typed views over it for consumers that want them.

## Alternatives considered

**A plain AST.** Simpler, smaller, and the obvious choice for a compiler front end. Rejected
because it makes the formatter, the refactorings and the Override Generator either impossible or
lossy, and those are stated project goals rather than nice-to-haves. It also handles malformed
input badly: an AST node has no natural representation for "there was something here we could not
parse", whereas a CST simply keeps the tokens.

**tree-sitter.** A mature incremental parser with an existing ecosystem, error recovery, and a
lossless tree. Genuinely attractive, and rejected on two grounds. First, LilyPond's lexer is
**mode-dependent** — note mode, chord mode, lyric mode, markup mode, figure mode, drum mode, plus
Scheme nested inside LilyPond nested inside Scheme — and expressing that stack-based mode switching
in tree-sitter's grammar model is awkward at best. Second, the semantic layer, incremental query
engine, cancellation and typed error model all have to be built in Rust regardless, so the C
dependency and FFI boundary buy less than they cost.

**A token stream with no tree.** Sufficient for syntax highlighting and nothing else. Rejected
immediately; it does not support navigation, completion, refactoring or the semantic model.

**A dual representation — AST for analysis, source text for edits.** Rejected because keeping two
representations synchronised across incremental edits is exactly the bug factory the CST avoids,
and every edit would need offsets translated between them.

## Consequences

**Positive.**

- Byte-exact round-trip is guaranteed and testable, so any rewrite is a tree operation rather than
  string surgery.
- A formatter that preserves the author's intentional line breaks becomes possible.
- Malformed input still produces a complete tree, so highlighting, symbols and navigation keep
  working while the user types. Error recovery has somewhere to put the tokens it could not parse.
- Green node interning makes structural sharing cheap, which is what makes incremental reparsing
  able to reuse untouched subtrees.
- Unparsed regions — embedded Scheme, unknown music functions — are preserved verbatim rather than
  being lost.

**Negative, and these are real costs.**

- **Memory.** Storing every whitespace and comment token costs substantially more than an AST.
  Interning mitigates but does not eliminate this, and the design target is a 200-page score. A
  memory ceiling must be declared and measured against the performance budget.
- **API complexity.** Consumers face untyped nodes with `SyntaxKind` tags rather than an
  ergonomic typed tree. The typed AST layer in the incremental parser is extra work that exists purely to
  repay this cost, and it must be maintained in step with every grammar change.
- **A larger `SyntaxKind` enumeration** covering every trivia and delimiter kind, which must be
  kept exhaustive and consistent across the lexer, the parser and every later layer.
- **Two-tree indirection** means node access is less direct than field access on a struct, and
  hot paths must be written with that in mind.
- **Higher barrier to contribution.** A contributor who has not met a rowan-style tree before has
  something to learn before their first patch to `lilyparse`.

## References

- [ARCHITECTURE.md](../ARCHITECTURE.md) §3.6 — the `lilyparse` charter.
- [ADR-0002](0002-native-rust-parser.md) — why the parser is native Rust.
- [ADR-0003](0003-incremental-query-engine.md) — the query engine that consumes this tree.
- rust-analyzer's `rowan` crate and its syntax-tree design notes.
- The lexer and CST work — lexer and CST; the incremental parser — incremental reparsing and the typed AST.
