# The LilyPond grammar

> **Purpose**: the complete, evidence-cited specification of the lexical and syntactic grammar
> `lilyparse` implements. **Audience**: anyone writing or reviewing `lilyparse`'s lexer, tree
> machinery, or the recursive-descent parser.

**Reference version**: GNU LilyPond **2.26.0** (Guile 3.0), verified on macOS 14.8.7
(Darwin 23.6.0, arm64), installed at `/opt/homebrew/Cellar/lilypond/2.26.0`. Every claim below was
established on this installation on the date this document was written. See [§9](#9-maintenance-re-verifying-against-a-new-release)
for what to redo against a new release.

## Verification method

Mirroring `docs/GLOSSARY.md`'s method, in the same order of authority:

1. **Empirical probing** — feed a candidate construct to a real `lilypond` invocation
   (`lilypond -dno-point-and-click -o <out> <probe>.ly`, `LANG=C LC_ALL=C` for stable English
   diagnostics) and observe accept, reject, or a specific diagnostic. This is the *only*
   authoritative source for lexical and syntactic questions and is how every finding below was
   obtained. Every citation of the form **Probe: `name`** names a `.ly` fixture whose exact text is
   reproduced or referenced in this document (the primary set lives in this repository's fixture
   corpus; the wider probing set used while developing this document is not committed, since the
   corpus already contains the durable subset, §8).
2. **The runtime-shipped `.ly` and `.scm` library** — cited by path relative to the data tree above,
   for command signatures, note-name tables, and similar, exactly as `docs/GLOSSARY.md` does.
3. **The official manuals** — used only to decide *what* to probe, never as ground truth for what
   the grammar accepts.

**No rule in this document is written from memory or general Bison/Flex convention.**

---

## 1. Lexical modes

LilyPond's lexer is **mode-dependent**: which token vocabulary is active, how a comment is
recognised, and how nesting behaves are all properties of the current mode, not of the language as a
whole. `lilyparse`'s lexer models this as an explicit **mode stack**, never a single mode variable,
because modes nest — `\markup { \bold { \italic "x" } }` stays in `Markup` through the braces, and
`#( … )` opened from inside `Markup` pushes `Scheme` on top of it.

| Mode | Entered by | Exited by | Comment rule | Nests with itself |
|---|---|---|---|---|
| `LilyPond` (top level / music) | Start of file, or return from a block's closing `}` | End of file | `%` line, `%{ %}` block, non-nesting (§6.F1) | N/A (the base mode) |
| `Notes` | `{`, `\relative`, `\absolute`, `\new … {`, any place a music expression is expected under the default input mode | Matching `}` | Same as `LilyPond` | Yes, by nested `{ }` |
| `Chords` | `\chordmode { … }`, `\chords { … }` | Matching `}` | Same as `LilyPond` | Yes |
| `Lyrics` | `\lyricmode { … }`, `\addlyrics { … }` | Matching `}` | Same as `LilyPond` | Yes |
| `Markup` | `\markup`, `\markuplist`, a markup command's markup-typed argument | End of the markup expression (a bare word/string is one expression; `{ … }` is delimited) | Same as `LilyPond` | Yes, by nested `{ }` |
| `Figures` | `\figuremode { … }` | Matching `}` | Same as `LilyPond` | Yes |
| `Drums` | `\drummode { … }` | Matching `}` | Same as `LilyPond` | Yes |
| `String` | An opening `"` reached while in `LilyPond`/`Notes`/`Chords`/`Lyrics`/`Markup`/`Figures`/`Drums` | The matching, unescaped `"`, or EOF (error, §6.F8) | None — no comment syntax inside a string | No (a string cannot contain another top-level string; a `\"` is an escape, §4.2) |
| `Scheme` | `#(`, `$(`, `#` immediately before a Scheme datum (a bare `#t`, `#f`, a number, a quoted list, …), `$` immediately before a datum | The closing delimiter of the datum being read (one datum per entry — see below) | Guile's: `;` to end of line, `#\|  \|#` block (**nests**, §6.F2), `#;` datum comment | Yes — a nested `#(` inside an open Scheme read is Guile's own nested list, handled by the Scheme-reader-aware sub-lexer (§6.F4), not by pushing a second `Scheme` mode frame |
| `SchemeString` | An opening `"` reached while `Scheme` is on top of the mode stack | The matching, unescaped `"`, or EOF | None | No |
| `LilyInScheme` (the `#{ … #}` crossover) | A `#{` token recognised while `Scheme` is on top of the mode stack **and** the lexer is mid-datum inside an already-open Scheme read (§2, §6.F3) | The matching `#}` | Whatever mode the crossover re-enters — its own content is lexed exactly as `LilyPond`/`Notes` would be, and it may itself open a *further* `Scheme` frame (this is how three-level nesting works, `scheme/nested-three-levels` fixture) | Yes, recursively with `Scheme` |

**`Scheme` reads exactly one datum, not a fixed brace-delimited region.** `#(` opens a Scheme list
and the *matching* `)` closes it, `#t`/`#3.5`/`#'sym` are a whole datum in themselves and pop the
`Scheme` frame the instant that atom is read, and a `#(list #{ #} #{ #})` sequence has the `Scheme`
mode frame stay open across both `LilyInScheme` crossovers because the enclosing list has not yet
closed. Implementing this correctly means the sub-lexer that reads inside `Scheme` must itself be a
real (partial) Scheme reader — see §6.F4 — not a brace/paren counter.

### 1.1 Why there are two Scheme-adjacent modes and not one

A separate `SchemeExpr` state (reading one datum) and a crossover state for `#{`/`#}` would be the
obvious model. This document collapses that into: `Scheme` *is* "reading one datum, Scheme-reader
rules", and `LilyInScheme` is the crossover, entered only from inside `Scheme` and never from
`LilyPond` mode directly. There is no separate "SchemeExpr" mode distinct from `Scheme` because
every entry into `Scheme` — `#(`, `#t`, `$(`, a bare `#3` — is "read one datum, Scheme-reader
rules"; the one-datum-then-pop behaviour is a property of how `Scheme` is exited, not a different
mode.

---

## 2. The mode-transition table

Rows are the mode on top of the stack; columns are the trigger token. `push X` means `X` becomes
the new top; `pop` means the top frame is removed and the mode beneath it is current again; `—`
means the trigger does not apply / is not itself a mode transition in that mode (it is lexed as an
ordinary token of that mode's vocabulary, or is a lexer error).

| Current top | `{` | `}` | `"` | `#(` / `$(` (as a fresh datum start) | *matching close of the Scheme datum* | `#{` | `#}` | `\markup`/`\markuplist` | `\lyricmode`/`\addlyrics` | `\chordmode`/`\chords` | `\drummode` | `\figuremode` |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| `LilyPond` | push `Notes` | — (error: unmatched) | push `String` | push `Scheme` | — | *lexer error — §3, finding 3* | — | push `Markup` | push `Lyrics` | push `Chords` | push `Drums` | push `Figures` |
| `Notes` | push `Notes` (nested) | pop | push `String` | push `Scheme` | — | *lexer error* | — | push `Markup` | push `Lyrics` | push `Chords` | push `Drums` | push `Figures` |
| `Chords`/`Lyrics`/`Drums`/`Figures` | push same-mode nested | pop | push `String` | push `Scheme` | — | *lexer error* | — | push `Markup` | push `Lyrics` (re-entrant) | push `Chords` (re-entrant) | push `Drums` (re-entrant) | push `Figures` (re-entrant) |
| `Markup` | push `Markup` (nested `{ }` block) | pop | push `String` | push `Scheme` | — | *lexer error* | — | push `Markup` (nested command) | push `Lyrics` | push `Chords` | push `Drums` | push `Figures` |
| `String` | — (ordinary char) | — (ordinary char) | pop (closing quote) | — (ordinary chars) | — | — (ordinary chars) | — | — | — | — | — | — |
| `Scheme` | — (not LilyPond syntax here; a literal `{` is a Scheme-reader error unless inside a string/char-literal handled by the sub-lexer) | — | push `SchemeString` | push nested Scheme list (same `Scheme` frame, sub-lexer tracks list depth internally — §6.F4) | pop | **push `LilyInScheme`** (only here — the crossover fires precisely because `Scheme` is already on top and a datum read is in progress) | — (unmatched — error) | — (a bare word inside Scheme is a symbol, not a mode switch) | — | — | — | — |
| `SchemeString` | — (ordinary char) | — (ordinary char) | pop (closing quote) | — | — | — | — | — | — | — | — | — |
| `LilyInScheme` | push `Notes`-equivalent nested `{ }` | pop (nested) | push `String` | push `Scheme` | — | *lexer error* (same rule recurses) | **pop**, returning to the enclosing `Scheme` frame | push `Markup` | push `Lyrics` | push `Chords` | push `Drums` | push `Figures` |

**The asymmetry that matters (finding 3, verified §3 below):** the `#{ … #}` → `push LilyInScheme`
transition exists **only** as an edge out of `Scheme`. There is no `LilyPond`/`Notes`/`Markup` →
`LilyInScheme` edge in this table, even though intuitively "start reading LilyPond-in-Scheme" sounds
like it should be reachable from anywhere a Scheme value is syntactically expected. It is not: a
bare assignment RHS, a `\paper`/`\layout` block RHS, and a music-function argument position are all
places LilyPond's *own* grammar expects a Scheme value, but none of them puts `Scheme` on the mode
stack first — they hand control to Guile's reader cold, and Guy's reader sees `#{` as its own
`#{ symbol }#` extended-symbol syntax and fails with `Unbound variable: #{\x7b;}#` before LilyPond's
lexer gets a chance to recognise the sandwich. Only a position that is already lexing *as* `Scheme`
— inside an open `#(`/`$(` list, including as the entire body of a `define-music-function` — reaches
the `push LilyInScheme` edge. §3 demonstrates this precisely, including the two cases that test the
rule.

---

## 3. Finding 3 in full: the `#{ … #}` reachability map

Six probes (`f3a`–`f3g`), each a real `lilypond` invocation:

| Position | Example | Result |
|---|---|---|
| Inside an already-open `#( … )` | `melody = #(let ((x #{ c4 d4 #})) x)` | **Accepted.** (`f3a`) |
| Bare assignment RHS | `melody = #{ c4 d4 e4 f4 #}` | **Rejected**: `Unbound variable: #{\x7d;}#`. Guile's reader, invoked cold to read the RHS, treats `#{` as the start of its own R7RS-adjacent extended-symbol syntax. (`f3b`) |
| `\paper`/`\layout`-block field RHS | `\paper { foo = #{ c4 #} }` | **Rejected**, identically. A block field's RHS is the same "hand off to Guile cold" position as a bare assignment. (`f3c`) |
| Inside an already-open `$( … )` | `melody = $(let ((x #{ c4 #})) x)` | **Accepted** — `$(` opens a Scheme read exactly like `#(` for this purpose. (`f3f`) |
| A scheme-typed music-function argument, bare | `\displayMusic #{ c4 #}` | **Rejected**, identically — `\displayMusic` expects a Scheme value next, and hands off to Guile cold, exactly like a bare RHS. (`f3e`) |
| A music-typed music-function argument, bare | `\relative #{ c4 #} }` | **Rejected**, identically, even though the argument position ultimately wants *music* — the failure happens in Guile's reader before LilyPond's argument-type checking ever runs. (`f3g`) |
| The whole body of `define-music-function` | `#(define-music-function () () #{ … #})` | **Accepted** — the function body is inside the open `#(define-music-function …)` list, so it is case one. This is `fixtures/scheme/nested-three-levels.ly`'s outermost level, and `fixtures/scheme/lily-in-scheme-one-level.ly`'s only level. |

**The rule, stated precisely for the parser to implement**: `#{` is recognised as LilyPond's own
escape if and only if the token immediately preceding it was produced while the lexer's mode stack
already had `Scheme` on top *and* that `Scheme` frame's datum read is still in progress (i.e., the
lexer is between the opening delimiter of a list/vector and its matching close, or is itself inside
a nested `LilyInScheme` region that opened a further `Scheme` frame). It is **not** a property of
"is a Scheme value expected here" at the LilyPond-grammar level — that question has the same answer
(yes) in both the accepted and rejected rows of the table above. It is purely a property of **which
reader currently owns the input**: LilyPond's own lexer (which knows about `#{`) or Guile's reader
invoked to consume a whole datum from cold (which does not).

The `f3a`/`f3b` pair above is the test of this rule.

---

## 4. Token vocabulary

### 4.1 Character classes

- **Whitespace**: space, tab, `\n`, `\r`, `\f`, `\v` (Unicode `White_Space` general categories are
  *not* used beyond ASCII whitespace — LilyPond's own lexer, like Flex-generated lexers generally,
  treats whitespace as the ASCII set; a Unicode space character such as U+00A0 NO-BREAK SPACE is
  **not** whitespace and is lexically part of whatever token it appears in, most likely producing an
  "unexpected character" error deeper in the grammar. This is a place where a naive "Unicode-aware"
  implementation would silently diverge from LilyPond, so `lilyparse`'s trivia recognition uses the
  ASCII set only, not `char::is_whitespace`).
- **Identifiers and command words** (`\foo`, a bare assignment-LHS word, a note-mode word before
  language resolution): a leading character that is a Unicode-alphabetic **letter, and only a
  letter** (never a digit, `_`, or `-`), followed by any number of letters, `_`, or `-` (**never a
  digit**). This is narrower than an initial reading of "identifier" suggests, and every clause is
  independently verified rather than assumed:
  - Letters alone: `café = { c4 d4 }` compiles and `\café` resolves it (probe `u_cafe_identifier`);
    an astral-plane character works identically — `𝄞melody = { c4 d4 }` / `\𝄞melody` compiles
    (probe `u_astral_identifier`, U+1D11E, a surrogate pair in UTF-16, 4 bytes in UTF-8). **This
    rules out grounding "letter" in Unicode's `Alphabetic` derived property**, which was this
    document's first draft and is wrong: U+1D11E MUSICAL SYMBOL G CLEF is Unicode general category
    `So` (Symbol, other) — not alphabetic, not a mark, not any `L*` category — and real LilyPond
    accepts it as an identifier character regardless. The rule that actually matches the evidence,
    with no counter-example found, is the cruder one a byte-oriented Flex lexer written against
    "any high-bit-set byte is a letter" would produce: **an ASCII letter, or any non-ASCII
    character at all, regardless of Unicode category.** `lilyparse`'s lexer implements exactly
    this (`is_word_start`/`is_word_continue` in `crates/lilyparse/src/lexer/mod.rs`), and this
    document is corrected to match rather than left stating the more "principled"-looking but
    empirically false rule.
  - `_` and `-` as **continuation** characters: `my_var = { c4 d4 }` / `\my_var`, and
    `my-var = { c4 d4 }` / `\my-var`, both compile cleanly (probes `ident_underscore`,
    `ident_hyphen`). **Only when a letter follows**: LilyPond's own rule is
    `{A}([-_]{A}|{A})*`. `x-- = { c4 }` is refused at the first `-`, and `d-.` is the note `d` with a
    staccato — not the word `d-`, which is what taking every trailing hyphen into the word (this
    lexer's first implementation) produced for the most common articulation there is. Lyric mode
    keeps the looser rule, since a syllable may carry a trailing hyphen.
  - `_` as a **leading** character is rejected outright: `_var = { c4 d4 }` fails at the
    definition itself, `syntax error, unexpected '_'` — the lexer never even attempts to read a
    word starting there, confirming `_` alone is always its own token, never a word-start (probe
    `ident_leading_underscore`). `\_` similarly is its own diagnostic, `undefined character or
    shorthand: \_`, distinct from the "not a note name" family a genuine word lookup produces.
  - **Digits are never part of an identifier or command word, in any position.**
    `var1 = { c4 d4 }` does not lex as one word — it fails
    `syntax error, unexpected UNSIGNED, expecting '.' or '='` with the caret landing exactly after
    `var`, i.e. the lexer read `var` as a complete word and `1` as a separate, ordinary unsigned
    integer token immediately following it (probe `ident_digit_continuation`); a leading digit
    fails the same way in the other direction, splitting `\1var` into the string-number token `\1`
    followed by a fresh word `var` (probe `ident_digit_start`, and see §5.4). This is the one place
    a "reasonable-looking" identifier grammar (letters, digits, underscore — the pattern almost
    every other language uses) is flatly wrong for LilyPond, which is exactly why this document
    insists on probing every clause independently rather than writing the rule from general
    convention.
- **Digits**: ASCII `0`–`9` only. LilyPond has no notion of Unicode digits anywhere in its own
  grammar (durations, octave counts, Scheme numbers all use `0`–`9`).

### 4.2 Trivia (all first-class `TokenKind`s, round-tripped per ADR-0001)

| Kind | Recognised in | Notes |
|---|---|---|
| `WHITESPACE` | every mode except `String`/`SchemeString` | Maximal run of ASCII whitespace (§4.1); newlines are not distinguished from spaces at the token level — line/column is `lilycore::text::LineIndex`'s job, not the lexer's. |
| `LINE_COMMENT` | `LilyPond`/`Notes`/`Chords`/`Lyrics`/`Markup`/`Figures`/`Drums` | `%` to end of line (not including the terminator). |
| `BLOCK_COMMENT` | same modes as `LINE_COMMENT` | `%{` … first `%}`, **non-nesting** (finding 1, §6.F1). |
| `SCHEME_LINE_COMMENT` | `Scheme` | `;` to end of line. |
| `SCHEME_BLOCK_COMMENT` | `Scheme` | `#\|` … matching `\|#`, **nesting** (finding 2, §6.F2). |
| `SCHEME_DATUM_COMMENT` | `Scheme` | `#;` followed by exactly one datum, both comment marker and the datum it elides are one trivia token together — the elided datum must still be read by the Scheme-reader-aware sub-lexer (finding 4) so that its own delimiters do not desynchronise the enclosing read. |
| `BOM` | only as the very first token of a file | A leading U+FEFF. **Not lexed by `lilyparse` at all** — see the note below; recorded here as a first-class kind for round-trip completeness in a caller that hands the lexer raw bytes including the mark. |

**On the BOM**: `lilycore::text::Text::from_str` already strips a leading BOM and reports it via
`Text::has_bom`/`Text::bom_len` (`crates/lilycore/src/text.rs`). `lilyparse::Lexer` is constructed
from a `&Text`, i.e. **after** that stripping, so the lexer itself never sees a BOM byte and
`TokenKind::Bom` is consequently unreachable from `Lexer::next_token` — it exists in the enum so
that `SyntaxKind` stays a superset of every token family, and so that a future consumer handed raw,
unstripped bytes (there is none today) has a place to put it. Real LilyPond itself also accepts a
BOM transparently (probe `p_bom_start`: a file beginning with `EF BB BF` compiles with no warning),
which is independent confirmation that stripping it before lexing, rather than trying to model it as
significant to the grammar, is the right layering.

### 4.3 Punctuation and delimiters (`LilyPond`/`Notes`/similar modes)

Representatively: `{` `}` (sequential music), `<<` `>>` (simultaneous music), `<` `>` (chord
brackets), `(` `)` (slur), `\(` `\)` (phrasing slur, command-word-shaped per §5.4), `~` (tie), `|`
(bar check), `\\` (voice separator inside `<< … >>`), `.` (one augmentation dot — a duration with
two dots is two adjacent `.` tokens, not a distinct two-character token), `-`/`^`/`_` (script
direction), and the articulation/spanner shorthands (`->`, `-.`, `-!`, `-^`, `-_`, …). **The
authoritative, exhaustive list is the `SyntaxKind` source** (`crates/lilyparse/src/syntax/kind.rs`),
hand-written to match this document; this document does not duplicate the full token list a second
time in prose, to avoid the two drifting apart — see the note in §4.5.

### 4.4 Scheme delimiters

| Token | Meaning | Reachability |
|---|---|---|
| `#(` | Open a Scheme list, deferred (lazily converted to music at the point LilyPond needs it) | Anywhere a Scheme value is grammatically expected, and anywhere already inside `Scheme` (nested list). |
| `$(` | Open a Scheme list, **immediate** (evaluated and substituted at parse time — LilyPond 2.23+'s "immediate" Scheme escape) | Same positions as `#(`. Probe `f3d`: `melody = $(ly:make-pitch 0 0 0)` compiles. |
| `#{` | Open the LilyPond-in-Scheme sandwich | **Only** from inside an already-open `Scheme` datum read — §3. |
| `#}` | Close the sandwich | Matches the innermost open `LilyInScheme`. |
| `#t` `#f` `#true` `#false` | Scheme booleans | A complete one-token datum; pops `Scheme` immediately after. |
| `#'` `#\`` `#,` `#,@` | Scheme quote/quasiquote/unquote reader shorthand | Prefixes the next datum; does not itself pop `Scheme`. |
| `#\<char>` | Scheme character literal | One atomic token to the sub-lexer, **including when `<char>` is itself a delimiter** — `#\)`, `#\(`, `#\#`, `#\ ` (a literal space, spelled `#\space` for the named form) all read as one unit (finding 4, §6.F4; probe `f4b`: `#\)` compiles without desynchronising the surrounding list). |
| `#(1 2 3)` (a leading `#` directly before `(` where a *vector* datum, not a list-open, is meant) | Scheme vector literal | Disambiguated the same way Guile disambiguates it: this is the same token shape as opening a list, and is handled correctly only because the sub-lexer defers to genuine Scheme-reader semantics rather than a LilyPond-specific rule (finding 4; probe `f4a` — the vector itself lexes and reads fine, the probe's failure is the *unrelated*, purely semantic `Unbound variable: c` from the unquoted symbol after it, which is the evidence that lexing succeeded). |

### 4.5 Generated vs. hand-written

`SyntaxKind`/`TokenKind` (`crates/lilyparse/src/syntax/kind.rs`,
`crates/lilyparse/src/lexer/token.rs`) are **hand-written**, kept in lockstep with this document by
convention and by the cross-mode transition-matrix test (`crate::lexer`'s own tests) that fails
loudly the moment the lexer's actual transition behaviour disagrees with §2 above. A generator was
considered and rejected: the token set is finite, changes rarely once a parser builds on it, and a
generator would be one more thing to keep correct for a one-time win.

---

## 5. Lexical grammar

### 5.1 Comments

See §4.2. The load-bearing fact, restated because it is the easiest thing to get wrong: **the
comment rule is a property of the mode on top of the stack, not a global lexer setting.** A `%`
inside an open `#( … )` is not a comment (probe `f2_percent_not_comment_in_scheme`:
`#(begin %whatever …)` fails with `Unbound variable: %whatever` — the `%` was read as an ordinary
symbol-constituent character by Guile's reader, exactly as Scheme specifies, and never reached
LilyPond's comment handling at all).

### 5.2 Strings

**LilyPond strings and Scheme strings are lexed by two different readers with two different escape
tables**, and testing one while believing you are testing the other is the single easiest mistake
to make when developing against this document — the author of this document made it once, live,
while verifying finding 6 (see the note at the end of this subsection).

**A LilyPond-mode string** — entered by a bare `"` in `LilyPond`/`Notes`/`Chords`/`Lyrics`/
`Markup`/`Figures`/`Drums` — recognises exactly:

| Escape | Result | Verified |
|---|---|---|
| `\"` | one literal `"` | `f6e`: `"a\nb\tc\"d\\e"` has length 9 (`a`,`\n`,`b`,`\t`,`c`,`"`,`d`,`\`,`e`) |
| `\\` | one literal `\` | same probe |
| `\n` | one literal newline character (U+000A) | same probe — confirmed by `string-length`, not merely by not erroring |
| `\t` | one literal tab character (U+0009) | same probe |
| any other `\X` | **two** literal characters, `\` and `X`, unchanged | `f6d`: `"a\xb"` has length 4 (`a`, `\`, `x`, `b`) and `display`s back as `a\xb` verbatim |

A literal, un-escaped newline inside the quotes is accepted without complaint and becomes part of
the string's content (`f6b`/`f6c`: a string literally spanning two source lines compiles, and
`string-length` on it — `f6c` — reports **17**, i.e. `"line one\nline two"` with exactly one
newline character contributed by the literal line break, confirming the physical line ending is
folded to a single `\n` content character regardless of whether the source uses `LF`; the `CRLF`
variant of the same probe, `p_crlf_in_multiline_string`, compiles identically). The string is
closed only by an unescaped `"`; reaching end of file first is `LexError::UnterminatedString`
(§6.F8, probe `p_unterminated_string_eof`: `error: EOF found inside string`).

**A Scheme-mode string** — entered by a `"` while `Scheme` is on top of the mode stack — is read by
Guile's own string reader and follows R7RS/Guile escape rules, which are **stricter**: Guile's
`\x` begins a hex-escape `\xHH;` and a malformed one is a hard read error
(`invalid character in escape sequence: #\"`), not two literal characters. **The seed finding's
"unrecognised escape becomes two literal characters" rule is a LilyPond-string-mode rule only.**
`lilyparse`'s `SchemeString` sub-lexer therefore does not reuse the `String` mode's escape table at
all; it defers to the Scheme-reader-aware sub-lexer of finding 4, and `lilyparse` does not attempt
to fully validate Guile's string-escape grammar (unreachable-in-practice hex-escape edge cases are
not this crate's concern — see §7's "not modelled" list) beyond finding the string's end correctly.

### 5.3 Numbers, durations, note-mode words

- **Unsigned integers**: `[0-9]+`, used for durations, octave counts are not digits (`'`/`,` runs),
  fraction numerators/denominators in multiplied durations, and Scheme numeric literals inside
  `Scheme` mode (a separate numeric grammar, Guile's own).
- **Durations**: an unsigned integer that is a power of two (`1`, `2`, `4`, `8`, `16`, …; the lexer
  does **not** reject a non-power-of-two integer used as a duration — that is a semantic check,
  `lilyparse::music`'s job, not the lexer's), followed by zero or more `.` (augmentation dots),
  optionally followed by `*` and a fraction (`n/d`) for a multiplied duration. Named long durations
  (`\breve`, `\longa`, `\maxima`) are ordinary command words, not a separate lexical category.
- **Note-mode words** (finding 5): a run of letter-class characters (§4.1's identifier character
  class) is lexed as one `NOTE_WORD` token with **no attempt to validate or decompose it** into
  pitch class, accidental, or microtonal modifier. Verified: `{ do4 re mi }` under the default
  (`nederlands`) language is *rejected*, but not lexically — the diagnostic is
  `not a note name: re`, a **semantic** message naming a specific word (probe `f5a`), which is
  exactly the evidence that the word was tokenised generically and only *then* looked up and
  rejected. The identical word compiles once `\language "italiano"` is in force (probe `f5b`), and
  `cis` (the default `nederlands` spelling of sharp C) compiles under the default language with no
  `\language` statement at all (probe `f5c`). **No note-name table for any language appears in
  `lilyparse`.** The real per-language tables live in `scm/lily/define-note-names.scm`'s
  `language-pitch-names` alist and are the semantic layer's concern (`lilyparse::music::pitch`) —
  the seam `lilyparse`'s crate rustdoc names.
- **Punctuation attached to a note-mode word but not part of it lexically**: octave marks (`'`,
  `,`), the duration that follows, and articulation shorthands (`-.`, `->`, …) are each their own
  token, immediately adjacent with no required whitespace; the grammar (the parser, not the lexer)
  is what assembles them into one note event.

### 5.4 Command words

`\` followed by one or more identifier-class characters (§4.1) — so `\café`, `\𝄞melody`, `\my_var`,
`\my-var` are valid command-word tokens exactly as validated in §4.1, and `\var1` is **not** one
token: it is `\var` followed by the separate integer `1` (§4.1's digit-exclusion clause). A small,
fixed set of one-or-two-character command tokens exist outside the general identifier rule,
precisely because the character after `\` is not identifier-class: the spanner shorthands `\<`,
`\>`, `\!`, `\(`, `\)` (verified compiling in probe `command_word_charset`), the digit-led forms
such as `\1` (a string-number event on a fretted instrument — verified as its own recognised
construct by probe `ident_digit_start`'s `Unattached StringNumberEvent` warning, which is LilyPond
correctly parsing `\1` as a complete, meaningful token rather than an error), and punctuation-led
forms such as `\_` (verified as its own diagnostic category, `undefined character or shorthand: \_`,
by probe `ident_leading_underscore` — "undefined **shorthand**" is LilyPond's own vocabulary for
exactly this token family). `lilyparse` lexes each of these as its own `SyntaxKind` variant rather
than attempting to decompose `\` plus punctuation/digit generically, because the set of recognised
shorthands is closed and small enough to enumerate directly in
`crates/lilyparse/src/syntax/kind.rs`, and an unrecognised `\` + non-identifier-character sequence
becomes a dedicated `TokenKind::UnknownShorthand` error token (its own `LexError` is not raised —
per §7 and this crate's *Error handling* boundary, deciding that a shorthand is unknown is exactly
the kind of grammar-level judgement the lexer leaves to the parser).

---

## 6. Pathological cases

Each entry: a minimal, real, LilyPond-verified example, the observed outcome, and the probe that
established it. The corpus fixture named, where one exists, is the durable, CI-checked form of the
same claim (§8); a probe with no corpus fixture was used only to develop this document and is not
itself committed.

### F1 — Block comments do not nest

```lilypond
%{ outer %{ inner %} still outer? %}
```

The comment ends at the **first** `%}`. `still outer? %}` is live source and is a syntax error
(`syntax error, unexpected SYMBOL`). Probe: `f1_block_comment_no_nest`. A lexer that counts `%{`/`%}`
nesting depth is wrong; `lilyparse`'s `BLOCK_COMMENT` scan stops at the first `%}` unconditionally.

### F2 — The comment character is mode-dependent

`%` inside an open `#( … )` is an ordinary character, not a comment marker (probe
`f2_percent_not_comment_in_scheme`, `Unbound variable: %whatever`). Inside `Scheme`, `;` is the
line comment (probe `f2b_scheme_semicolon_comment`), `#| … |#` is a block comment that **does**
nest (probe `f2c_scheme_block_comment_nests`: `#| outer #| inner |# still-outer |#` compiles clean,
confirming Guile's reader closed only the inner pair on the first `|#` and the whole thing on the
second — the reverse of `%{ %}`'s behaviour), and `#;` is a datum comment (probe
`f2d_scheme_datum_comment`).

### F3 — The `#{ … #}` sandwich's reachability

Full treatment in §3. Corpus: `fixtures/scheme/nested-three-levels.ly` (three levels, each entered
from an open `Scheme` read — this satisfies the reachability rule and needed no fix),
`fixtures/scheme/lily-in-scheme-one-level.ly` (one level, same rule).

### F4 — Embedded Scheme is genuinely Scheme

A nested vector (`#(1 2 3)`, probe `f4a`), a character literal containing an unbalanced delimiter
(`#\)`, probe `f4b`), a block comment containing parentheses (`#| (unbalanced |#`, probe `f4c`),
and a datum comment (`#;(ignored (nested))`, probe `f4d`) all compile without incident inside an
open `#( … )`. A string containing an unbalanced paren, read by Guile's own string reader,
likewise does not desynchronise anything (probe `f4e`). **A depth counter over parentheses alone is
wrong for `#\)`** — it is one token whose payload happens to look like a delimiter — and the
sub-lexer must recognise Scheme strings, character literals (including the named forms:
`#\space`, `#\newline`, …), block/datum comments, and vectors as atomic or properly-nested
constructs in Scheme's own terms.

### F5 — Note names are a mutable, `\language`-dependent table

Full treatment in §5.3. Probes `f5a`, `f5b`, `f5c`.

### F6 — LilyPond string escapes, and the trap in testing them

Full treatment in §5.2. The trap, stated as its own pathological case because it cost a wasted probe
cycle while writing this document: writing `#(display (string-length "a\xb"))` tests **Guile's**
string reader (the string literal sits directly inside an already-open `#(`), not LilyPond's — and
Guile rejects `\x` outright (`invalid character in escape sequence`), which looks superficially like
confirmation of "unrecognised escapes error" when the seed finding says the opposite. The correct
test assigns the string in `LilyPond` mode first (`lilyforgeStr = "a\xb"`) and inspects it from
Scheme afterward (probe `f6d`) — this is the only way to actually exercise the `String` mode's own
lexer rather than Guile's.

### Additional pathological cases beyond the six seeds

**An unterminated string at end of file.** `lilyforgeStr = "abc` with no closing quote:
`error: EOF found inside string`, then a cascading parse error. Probe
`p_unterminated_string_eof`; corpus: `fixtures/errors/` already has an unterminated-construct
category (verified present, §8 below).

**An unbalanced `{` recovered only at end of file.** `{ c4 d4` with no closing brace:
`error: syntax error, unexpected end of input`. Probe `p_unbalanced_brace_eof`. LilyPond's own
recovery here is minimal — it does not attempt to close the brace itself, it simply reports "ran out
of input while still inside a music expression" — which is the behaviour `lilyparse`'s lexer mirrors
at the token level (it has consumed every token it can and simply stops) and which the parser turns
into a recovered tree with an `ERROR` node.

**`\include` inside a string is not an include.** `lilyforgeStr = "\include \"foo.ly\""` compiles
(the backslash-include text is just string content, never triggers file inclusion) — probe
`p_include_inside_string`, consistent with `docs/PROJECTS.md`'s finding that `\include` is only
recognised as a top-level (or block-level) command, not string content; cross-referenced rather than
re-derived.

**A markup command whose arity makes a following note ambiguous with a markup argument.**
`c4^\markup \bold c4` compiles (probe `p_markup_arity_ambiguous_note`): the second `c4` is consumed
as `\bold`'s markup-typed argument (a markup word/token), not as a new note event, because once the
lexer is in `Markup` mode following `\bold`, `c4` lexes as a markup word, not as a `NOTE_WORD` plus
`DURATION`. This is exactly the "variable-arity problem" the grammar must state honestly (§7): the
grammar knows `\bold` takes one markup argument and greedily consumes the next markup-mode token(s)
as that argument, but cannot in general know how many *notes* the surrounding music expression
"intended" versus how many the markup swallowed — the disambiguation is purely lexical mode, not a
lookahead heuristic.

**A comment immediately before a mode-switching command.** `c4^\markup % comment\n { "hi" }`
compiles (probe `p_comment_before_mode_switch2`): trivia between two significant tokens never
interferes with a mode transition, because trivia tokens are attached to the tree (per ADR-0001)
but are transparent to the lexer's mode-stack logic — the mode transition triggers on the next
non-trivia token exactly as if the comment were not there.

**A BOM at the start of the file.** A file beginning with the three bytes `EF BB BF` compiles with
no warning (probe `p_bom_start`). As §4.2 states, `lilyparse` relies on `lilycore::text::Text`
having already stripped this before the lexer ever runs; real LilyPond's own transparent acceptance
of a leading BOM is independent confirmation this is the right layering rather than a grammar rule
the lexer itself must implement. Corpus: `fixtures/encoding/` (verified present, §8).

**CRLF and mixed line endings inside a multi-line string.** A string literal whose un-escaped
newline is a `CRLF` pair compiles identically to the `LF` case (probe
`p_crlf_in_multiline_string`); §5.2 already covers the content-folding detail. `lilyparse` never
normalises a line ending anywhere, including inside a string's content — it is preserved
byte-for-byte, which is what ADR-0001's round-trip guarantee requires regardless of what any
particular mode "means" by the bytes.

**An unclosed block comment at end of file.** `%{ unclosed comment` with no `%}` before EOF:
`error: EOF found inside a comment` (probe `p_unclosed_block_comment_eof`) —
`LexError::UnterminatedComment`.

**An unclosed Scheme region at end of file.** `melody = #(list 1 2` with no closing `)`: Guile's
reader reports `unexpected end of input while searching for: )`, and LilyPond's own parser then
reports a cascading syntax error (probe `p_unclosed_scheme_paren_eof`) —
`LexError::UnterminatedScheme`.

**Astral-plane characters in identifiers.** Already covered in §4.1 (probe `u_astral_identifier`).

**`\relative`/`\absolute` do not change tokenisation.** `\relative c' { c4 d e f }` compiles (probe
`relative_ordinary_function`) and lexes with exactly the same token stream as any other music
function call followed by a music-typed argument — `\relative` is grammatically an ordinary music
function, and its pitch-arithmetic semantics (comparing each note to its predecessor) are entirely a
semantic concern (`lilyparse::music::relative`), never a lexer or parser concept.

**Structural blocks nest as documented, with a semantic (not lexical) restriction.**
`\header { … } \book { \bookpart { \score { { c4 } \layout { } } } } \paper { }` compiles (probe
`structural_blocks_clean`); the parenthetical initial attempt with `\paper` nested *inside* `\score`
failed, but with the *semantic* diagnostic `\paper cannot be used in \score, use \layout instead`
(probe `structural_blocks`) — confirming the block-nesting grammar itself accepts `\paper`/`\layout`
interchangeably at the lexical/syntactic level and the restriction is enforced above the grammar,
which is the honest place for `lilyparse`'s own semantic layer to enforce it too, rather than baking
a special case into the syntactic grammar.

**Chord, drum, and figure modifiers lex inside their own modes without special-casing.**
`\chordmode { c1:m7 d:sus4 e:6.9- }`, `\drummode { bd4 sn hh }`, and
`\figuremode { <6 4> <5> }` all compile (probes `chords_basic`, `drums_basic`, `figures_basic`);
`:`, chord-modifier words, drum-name words and figure-bracket `<…>` groups are each ordinary tokens
of their respective mode's vocabulary — the `Chords`/`Drums`/`Figures` modes do not need bespoke
lexer states beyond the mode-stack entry already described in §1–2.

**Lyric melismata, extenders, and hyphens.**
`\lyricmode { al -- le sun __ }` compiles (probe `lyrics_melisma_hyphen_extender`) with `--`
(hyphen, a syllable break with no space) and `__` (extender) as their own tokens distinct from a
bare `-` (which is a different, unrelated token — the general "attach the next articulation/script"
infix operator used elsewhere in music mode) and a bare `_` (which does not appear in this corpus
of probes and is not claimed to have any special meaning here).

---

## 7. What is deliberately not modelled

Per ADR-0002's named limitation: **the meaning of a LilyPond file cannot in general be determined
without executing Scheme.** Concretely:

- **A user-defined music function's arity and argument types.** `\someUserFunction arg1 arg2` is
  only fully resolvable by evaluating the `define-music-function` that declared it. The grammar's
  conservative rule, which the parser implements over this document's specification: for a **known**
  function (LilyPond's own built-ins, whose signatures the builtin database extracts from the
  runtime-shipped Scheme sources — never hand-transcribed here or in the parser) the parser consumes
  exactly the declared argument count, each parsed according to its declared type (music, markup,
  Scheme, string, number, pitch, duration, …), predictable and total. For an **unknown** function —
  every call site the parser has no signature for, which includes every purely user-defined one
  parsed in isolation without evaluating its `\version`-scoped definition — the grammar degrades to
  "the identifier, then whatever the mode's normal expression grammar consumes next", i.e. it does
  **not** guess an arity. This is a first-class grammar fact, not a footnote: a call to an unknown
  function followed by what looks like two arguments may, in the real grammar, only take one, and
  `lilyparse` cannot know which without running Guile. `lilyparse` never runs Guile (ADR-0002).
- **Which pitch a note-mode word denotes**, and whether it is even a valid one under the active
  `\language` — §5.3, and `lilyparse::music::pitch`.
- **Grob names, context names, and markup-command arity tables** generally — all extracted from
  runtime-shipped Scheme source by the builtin database's generator, never hard-coded in
  `lilyparse`.
- **Whether a `\include`d file exists, or what it contains** — `lilyparse` lexes and parses one
  `Text` at a time; the include graph is `lilyproject`'s concern, consumed by whatever assembles a
  multi-file analysis (`lilyparse::db`, `lilyls`).
- **Anything Scheme evaluation could change about subsequent parsing** — e.g., a `#(ly:parser-…)`
  call that could in principle alter reader state. LilyPond's own architecture permits remarkably
  little of this in practice (Scheme evaluation during parsing is used for value construction, not
  grammar mutation, in every construct this document's probing encountered), but `lilyparse` makes
  no claim to detect or handle a construct that did attempt it — such a file is out of scope, per
  ADR-0002's "never execute source" boundary, by construction rather than by special-casing.

---

## 8. Fixture cross-reference

Checked against `fixtures/manifest.toml` while writing this document:

- `fixtures/scheme/nested-three-levels.ly` and `fixtures/scheme/lily-in-scheme-one-level.ly` already
  satisfy finding 3's reachability rule (each `#{` is reached from inside an open Scheme read) —
  **no fix needed**, although they were flagged as something to re-check.
- `fixtures/errors/` already contains fixtures with expectation `fails-to-compile` covering
  unterminated constructs; `fixtures/encoding/` already contains a BOM fixture and CRLF/CR
  fixtures. `fixtures/unicode/` contains non-ASCII identifier fixtures.
- Fixtures added for this document, each verified by `lilyforge fixtures verify` — see
  `fixtures/manifest.toml` for the authoritative entries and `crates/lilyparse/CHANGELOG.md` for a
  narrative summary:
  - `fixtures/syntax/scheme-sandwich-bare-rejected.ly` — the `melody = #{ c4 #}` (bare) case from
    §3's reachability rule, `fails-to-compile`.
  - `fixtures/unicode/astral-plane-identifier.ly` — the `𝄞melody` case from §4.1.

---

## 9. Corrections found while implementing the parser

Implementing the recursive-descent parser this document specifies the lexical half of found one
lexical gap, fixed rather than implemented around:

**`\figures` is a `\figuremode` alias, and the lexer's `MODE_SWITCH_COMMANDS` table did not know
it.** Probe (`LANG=C LC_ALL=C lilypond -dno-point-and-click`):

```lilypond
\version "2.24.0"
\figures { <6>4 <6 4>4 <5/>4 <_>4 }
```

compiles cleanly under GNU LilyPond 2.26.0 — `\figures { … }` and `\figuremode { … }` are the same
construct, the same relationship `chords`/`chordmode` already have in §1's mode table and in
`crate::lexer::MODE_SWITCH_COMMANDS`. `fixtures/syntax/figuremode.ly` already used the `\figures`
spelling, which is what surfaced the gap: without the alias, `\figures { … }` never pushed
[`Mode::Figures`], and every word inside it lexed as ordinary top-level `LilyPond`-mode content
instead. Fixed in `crate::lexer::MODE_SWITCH_COMMANDS` by adding `("figures", Mode::Figures)`
alongside the existing `("figuremode", Mode::Figures)` entry; no other lexical finding in this
document needed correction after implementing the parser against it.

**The syntactic grammar this document's §5–§7 describe at the lexical level is now executable
code, not prose.** `crate::parser` (`crates/lilyparse/src/parser/`) is the authoritative record of
every syntactic production — sequential/simultaneous music, structural blocks, markup, the mode
grammars, error recovery — with each module's own rustdoc citing the fixture or grammar-document
clause that justifies its shape. This document is not duplicated into a second, prose EBNF grammar
alongside it, for the same reason §4.5 gives for not duplicating the token list a second time: two
descriptions of the same grammar drift apart, and the crate's own rustdoc — checked by the
compiler and by the corpus-wide tests in `crates/lilyparse/tests/` — cannot.

### 9.1 Corrections found while generating projects

Generating projects (`docs/PROJECT-GENERATION.md`) wrote three idiomatic constructs the parser did
not accept or kept apart, each checked with LilyPond 2.24.4 and 2.26.0 before being fixed in
`crate::parser` and pinned in `crates/lilyparse/tests/ast.rs`:

1. **Embedded Scheme is a statement in `\header`, `\paper`, `\layout` and `\midi` bodies**, top level
   and inside `\score`. `\paper { #(set-paper-size "a5") indent = 20\mm }` compiles with no warning
   and yields an A5 page; the parser reported *expected a property assignment*. (The
   `paper-size = "a3landscape"` field some documentation suggests instead is silently ignored by
   2.24.4.)
2. **`\lyricsto "voice" \words` and `\addlyrics \words` take lyrics by name**, as the Notation
   Reference's own choir template writes them; `\lyricmode \words` does not (*syntax error,
   unexpected MUSIC_IDENTIFIER*). The parser required a `{` after all three.
3. **`\consists`, `\remove`, `\accepts`, `\denies`, `\alias`, `\defaultchild`, `\type`, `\description`
   and `\name` are one statement with their argument** inside a `\with` or `\context` body — LilyPond's
   `context_def_mod` production. Parsed as two items, `\remove Staff_performer` was formatted onto
   two lines.

---

## 10. Maintenance: re-verifying against a new release

Mirroring `docs/TOOLCHAIN.md` §10's troubleshooting structure. When the reference LilyPond version
changes:

1. Re-run every probe cited by name in this document (§3, §5, §6) against the new version, with
   `LANG=C LC_ALL=C lilypond -dno-point-and-click -o <tmp> <probe>.ly`. A changed exit code or a
   materially different diagnostic message for any of them means this document, the lexer, and the
   corpus's `min_lilypond`/`max_lilypond` bounds all need attention.
2. Re-run `lilyforge fixtures verify` — it re-checks every fixture's declared expectation against
   the newly installed LilyPond and will name any fixture whose expectation no longer holds.
3. Diff `scm/lily/define-note-names.scm` and the grob/context/markup-arity tables the builtin
   database extracts against the previous version's copies — a new language or a changed built-in
   signature does not change *this* document (the lexer treats note words generically regardless),
   but does change the extracted tables, and a grammar-document reader should not be surprised that
   the builtin database needed a regeneration when the lexer did not.
4. Watch specifically for changes to the six seed findings — they were, at the time of writing,
   the six places a casual reading of LilyPond's manuals would mislead an implementer, and a
   release note mentioning lexer, Scheme-integration, or string-handling changes should be checked
   against this document's §3/§5/§6 before anything else.
