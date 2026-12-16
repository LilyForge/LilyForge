# Position encoding

> **Purpose**: fix, once, how a position in a source file is represented at each point in the
> LilyForge ecosystem, and where the conversions between those representations happen.
> **Audience**: anyone writing code that touches a source position — which, in this project, is
> nearly everyone.

Every crate that touches positions links here.

**The rule, before anything else:**

> **A conversion between a byte offset and a line/column pair always names its encoding.**
> There is no default anywhere in LilyForge, and no function that omits the argument.

---

## 1. Why this document exists

Four representations of "where in the file" meet inside LilyForge, and three of them are used by
software we do not control:

| Source | Counts | Where it arrives |
|---|---|---|
| **GNU LilyPond** | **UTF-8 bytes** for a byte *offset*, **code points** for a diagnostic column or a `textedit:` `CHAR`/`COLUMN` — see §6.1 and §6.2 | diagnostic messages, `textedit:` URIs, Guile backtraces |
| **The Language Server Protocol** | **UTF-16 code units**, by default | every request and response from any editor |
| **Monaco** | **UTF-16 code units** | the desktop IDE's editor |
| **Rust `str`** | **UTF-8 bytes** | everything inside our own crates |

For a file containing only ASCII, all four agree, and every bug in this area is invisible. For a file
containing one accented character, they do not, and the cursor lands in the wrong place — after that
character, for the rest of the line, for the rest of the file if the mistake is in a line index.

LilyPond sources contain non-ASCII characters **routinely**, not exceptionally:

```lilypond
\header { title = "Träumerei" composer = "Robert Schumann" }
\addlyrics { Ky -- ri -- e e -- lé -- i -- son }
\markup { \italic "Andante — con moto" }
```

Titles, lyrics, markup and dynamics text are where a musician's own language lives. A tool that is
correct only on ASCII is a tool that is correct only on examples.

---

## 2. The three encodings

Take the string `Ré𝄞` — a Latin capital R, an `é` (U+00E9), and a treble clef (U+1D11E). The offset
*after* all three characters is:

| Encoding | Offset after `Ré𝄞` | Why |
|---|---|---|
| **UTF-8** — bytes | **7** | `R` is 1 byte, `é` is 2, `𝄞` is 4 |
| **UTF-16** — code units | **4** | `R` is 1 unit, `é` is 1, `𝄞` is **2** (a surrogate pair) |
| **UTF-32** — scalar values | **3** | one per `char` |

Three numbers for one position. Nothing about the number says which one it is, which is precisely why
the encoding has to travel with the operation rather than with the value.

### 2.1 The astral plane is where the bugs are

A character above U+FFFF — musical symbols, most emoji, historic scripts — is **four** UTF-8 bytes,
**two** UTF-16 code units and **one** UTF-32 scalar value. Code that assumes "one character, one
UTF-16 unit" is correct for the Basic Multilingual Plane and wrong for exactly the characters a music
notation tool is most likely to meet. 𝄞 is U+1D11E; the whole Musical Symbols block is astral.

There is a second trap in the same place: an offset **inside** a character is not a position at all.
`lilycore` refuses one rather than rounding it to a nearby boundary, in every encoding, both
directions. Rounding is how a cursor ends up one byte inside a surrogate pair and the editor's
rendering breaks.

### 2.2 Line terminators

`lilycore` recognises `LF`, `CRLF` and `CR`, detects which one dominates a document, and **never
rewrites any of them**. One consequence is worth knowing: in a `CRLF` document, the offset *between*
the `\r` and the `\n` is not a position, and converting it yields `None`. Every other character
boundary is a position. See `LineIndex::offset_to_line_col`.

### 2.3 The byte order mark

A leading U+FEFF is **not part of a document's content**: `Text::from_str` removes it, records it, and
reports it through `Text::has_bom`. That matches what editors and LSP clients do, and it means every
offset in LilyForge is an offset into the content.

**It also means an offset that came from outside LilyForge is three bytes off.** LilyPond counts the
mark; a `textedit:` URI counts the mark; `wc -c` counts the mark. `Text::bom_len` exists so that the
correction is a named operation rather than a constant somebody remembers:

```rust
// A byte offset reported by LilyPond, turned into an offset into our content.
let ours = reported.checked_sub(text.bom_len()).unwrap_or(TextSize::ZERO);
```

---

## 3. Where each representation is used

```text
  ┌──────────────────────┐
  │  Monaco (UTF-16)     │
  └──────────┬───────────┘
             │  LSP positions, UTF-16 by default
  ┌──────────▼───────────┐
  │  lilyls              │  negotiates the encoding at initialize,
  │                      │  and converts **here and nowhere else**
  └──────────┬───────────┘
             │  lilycore::span::Span — FileId + UTF-8 byte range
  ┌──────────▼───────────┐        ┌────────────────────────┐
  │  lilyparse           │        │  lilybuild             │
  │  UTF-8 byte offsets  │        │  converts LilyPond's   │
  │  throughout          │        │  byte offsets, once    │
  └──────────────────────┘        └───────────┬────────────┘
                                              │ stdout / textedit: URIs
                                  ┌───────────▼────────────┐
                                  │  GNU LilyPond (bytes)  │
                                  └────────────────────────┘
```

**Internally, LilyForge is UTF-8 byte offsets, everywhere, with no exception.** `TextSize`,
`TextRange` and `Span` are byte-based; the parser's trees, the semantic model, the diagnostics and the
artifact source maps are all byte-based. There are exactly two boundaries where a conversion happens:

1. **`lilyls`**, for everything an editor sends or receives. The encoding is negotiated once, during
   `initialize`, and is then a property of the session.
2. **`lilybuild`**, for LilyPond's own output — which is already bytes, and so needs only the byte
   order mark correction of §2.3 and the line/column arithmetic to produce a `Span`.

Everything else in the ecosystem never converts anything, because it never sees anything but bytes.

---

## 4. The API, and what it guarantees

Everything lives in `lilycore::text`. The shape of it:

```rust
pub enum PositionEncoding { Utf8, Utf16, Utf32 }   // no Default, deliberately

impl LineIndex {
    pub fn offset_to_line_col(&self, offset: TextSize, enc: PositionEncoding) -> Option<LineCol>;
    pub fn line_col_to_offset(&self, pos: LineCol, enc: PositionEncoding) -> Option<TextSize>;
    pub fn range_to_line_cols(&self, range: TextRange, enc: PositionEncoding)
        -> Option<(LineCol, LineCol)>;
    pub fn line_cols_to_range(&self, start: LineCol, end: LineCol, enc: PositionEncoding)
        -> Result<Option<TextRange>>;
}
```

A `LineIndex` is obtained only from `Text::line_index`, which borrows it from the document it
describes — so an index cannot be used against a different document for as long as the borrow lasts.

### 4.1 Guarantees, and how they are established

| Guarantee | How it is verified |
|---|---|
| `line_col_to_offset ∘ offset_to_line_col` is the identity for every valid offset, in every encoding | `proptest`, against generated Unicode including astral-plane characters |
| Both functions agree with a naive `char_indices`/`len_utf16` implementation | `proptest`, differentially, offset by offset |
| Every offset returned is on a character boundary; an offset inside a character is refused | `proptest`, plus pinned examples for surrogate pairs |
| An edit never invalidates the guarantees | `proptest`, comparing `Text::apply` against `String::replace_range` |

The property tests are `crates/lilycore/tests/properties.rs`. The reference implementation is written
independently, in that file, deliberately: an optimised conversion that agrees with a straightforward
one on a hundred thousand random inputs is one a language server can be built on.

### 4.2 There is no `Default` for `PositionEncoding`

A default would be chosen once, by whoever wrote the type, and then applied silently in the one place
where the client had asked for something else. `LineCol` likewise does **not** record which encoding
its column is in — LSP sends a bare pair and the encoding is a session-level fact — so the discipline
is that a `LineCol` never travels further than the code that knows the encoding it was made with.

### 4.3 Performance

The reason this can be done properly rather than approximately: it is not expensive.

A `LineIndex` records, per line, whether it contains any non-ASCII byte, and for the lines that do,
the byte range of each such character. An all-ASCII line — nearly every line of nearly every LilyPond
source — converts in constant time with no scan at all. Locating the line is a binary search.
Measured on a 1 MiB source (see `crates/lilycore/README.md` for the machine):

| Operation | ASCII line | Line with non-ASCII characters |
|---|---|---|
| `offset_to_line_col` | 12.7 ns | 16.1 ns |
| `line_col_to_offset` | 2.2 ns | 4.3 ns |

Against a budget of 1 µs. There is no performance argument for getting this wrong.

---

## 5. Rules for code that touches positions

1. **Never add a conversion function that does not take a `PositionEncoding`.** If one would be
   convenient, the inconvenience is the point.
2. **Never convert outside `lilyls` and `lilybuild`.** A conversion anywhere else means a position
   crossed a boundary in the wrong representation, and the fix is upstream of the conversion.
3. **Never compare a column against a byte offset**, and never store one in a field typed for the
   other. `TextSize` is a byte offset; `LineCol::col` is a column in an unstated encoding.
4. **When an offset enters from outside**, apply `Text::bom_len` and say in a comment that you have.
5. **When adding a test that involves positions**, include a non-ASCII character. A test whose input
   is ASCII tests the fast path and nothing else.
6. **Do not reimplement any of this.** `lilycore::text` is the only implementation, and
   [ARCHITECTURE.md](ARCHITECTURE.md) AC-2 makes that binding.
7. **Positions that come out of LilyPond are code points, not bytes.** §6 shows the measurement.
   Converting one as if it were the other is silently correct on ASCII and silently wrong on
   everything else, which is the worst shape a bug can have.

---

## 6. What LilyPond's own positions mean

From measurement rather than from documentation. Every claim here was verified on macOS 14.8 with
**GNU LilyPond 2.26.0**, and the method is recorded so that it can be repeated against a future
release.

### 6.1 Diagnostic columns are 1-based **code points**

Not bytes, and not UTF-16 code units. LilyPond's diagnostics look like this:

```text
lf-col.ly:2:20: error: unknown command: `\bogus'
{ c4^\markup "ééé" 
                   \bogus d }
```

The source line is printed **split at the error column**: the text before it on one line, the
remainder on the next. That split is itself a check on the interpretation.

For `{ c4^\markup "ééé" \bogus d }`, the `\bogus` begins at:

| Measure | 0-based | 1-based |
|---|---|---|
| Bytes | 22 | 23 |
| **Code points** | 19 | **20** |
| UTF-16 code units | 19 | 20 |

LilyPond reported **20**. To separate code points from UTF-16 units, the same test was run with
U+1D11E MUSICAL SYMBOL G CLEF, which is one code point and *two* UTF-16 units:

```text
lf-col3.ly:2:19: error: unknown command: `\bogus'
{ c4^\markup "𝄞é" 
```

Bytes would be 23, UTF-16 units 20, code points **19**. LilyPond reported 19.

**Columns in LilyPond diagnostics are 1-based counts of Unicode code points.** `lilybuild` owns the
diagnostic parser and converts them to `TextSize` byte offsets through `lilycore::text` — and never
assumes they are bytes, which is the mistake this section exists to prevent. The fixtures
`unicode/astral-plane` and `markup/non-ascii` are the inputs that catch it.

> **This contradicts the obvious assumption**, once written into the plan, that LilyPond's columns
> are "byte offsets within the line, 0-based". It was verified, and it is not what 2.26.0 does —
> which is why this section shows its working rather than asserting a result.

### 6.2 `textedit:` URIs carry two numbers, and the first is also code points

```text
textedit:///tmp/lf-pc.ly:2:19:20
```

The form is `file:line:char:column`, with `line` 1-based. For the note `d` in
`{ c4^\markup "ééé" d }`, `char` is **19** — the 0-based code-point index, where the byte offset
would be 22. `lilybuild::pointclick` parses these for point-and-click, and the unit normalisation it
has to do is code points → bytes → the editor's encoding, **not** bytes → the editor's encoding.

**Re-verified independently**, empirically, against the same GNU LilyPond 2.26.0 installation,
because this specific finding was not to be taken on the glossary's or this document's word alone.
The measurement agreed exactly: for `{ c4^\markup "ééé" d }`, `d` produced `char=19`, `column=20` —
the same 0-based code-point index §6.2 already recorded, not the byte offset (22)
`docs/GLOSSARY.md`'s prose description would suggest. `docs/GLOSSARY.md`'s `textedit URI` entry is
corrected accordingly. See §6.6 for the conversion `lilybuild` performs with this.

### 6.3 Paths LilyPond reports are not canonical

- An **absolute** input path is echoed back verbatim; symbolic links are **not** resolved. `/tmp/x.ly`
  is reported as `/tmp/x.ly` even though `/tmp` is a link to `/private/tmp`.
- A **relative** input path is resolved against the process's *canonical* working directory: the same
  file compiled as `x.ly` from `/tmp` is reported as `/private/tmp/x.ly`.
- The data tree from `(ly:get-option 'datadir)` **is** link-resolved.

So the same file can arrive spelled two ways within one build, depending only on how it was named on
the command line. **Any component mapping LilyPond's output back to a `FileId` must canonicalise
both sides** — `lilycore::vfs::resolve_symlinks` is the function, and `VfsPath`'s lexical
normalisation is not enough on its own, because the difference is a real link rather than a `..`.

### 6.4 A byte-order mark is content to LilyPond

LilyPond 2.26.0 accepts a UTF-8 BOM at the start of a file and compiles it without complaint
(`fixtures/encoding/utf8-bom.ly`). It is not stripped from the positions LilyPond reports, so a
consumer that reads offsets from LilyPond against a `Text` must apply `Text::bom_len` exactly as §3
already requires for editor-supplied offsets.

### 6.5 How `lilybuild` performs the conversion

`lilybuild::parse::parse_output` converts a diagnostic's 1-based line and 1-based code-point column
to a `TextSize` byte offset as follows:

1. Subtract `1` from both, to get a 0-based line and a 0-based code-point column.
2. If the line is `0` (the file's first) and the file has a byte-order mark, subtract a further `1`
   code point from the column — the BOM is one extra leading character LilyPond counts, per §6.4,
   that is not part of `Text`'s own content, so it is removed from the count rather than converted
   into a byte quantity (`Text::bom_len` is for byte offsets arriving from outside; this column has
   not become one yet).
3. Call `LineIndex::line_col_to_offset` with `PositionEncoding::Utf32` — code points, which is
   exactly LilyPond's own unit (§6.1).
4. If that returns `None` — the column is past the end of the line, which LilyPond does emit —
   clamp to the line's end and log at `debug` rather than fail.

The fixtures that catch a mistake here: a diagnostic on a line with `é` (2 bytes, 1 code point),
one with `𝄞` (4 bytes, 1 code point, 2 UTF-16 units), one after a byte-order mark, and one whose
column lands exactly at the end of the line.

File identity — matching the path a diagnostic names against the compilation unit — does **not**
call `resolve_symlinks` at parse time, because `parse_output` is a pure function with no filesystem
access. Instead, `crate::process::Builder` resolves the entry point and every included file through
`resolve_symlinks` **before** spawning LilyPond and passes it the resolved paths; since an absolute
input path is echoed back verbatim (§6.3), what LilyPond reports is therefore already canonical, and
matching it against the compilation unit is plain lexical `VfsPath` equality. Both sides are
resolved; neither needs a second pass.

### 6.6 How `lilybuild::pointclick` performs the `textedit:` conversion

`lilybuild::pointclick::TexteditUri::to_span` is **the one conversion point** — nothing downstream
of it ever sees a raw `CHAR` or `COLUMN` again, the same discipline §6.5 establishes for a
diagnostic's line and column. It differs from §6.5 in exactly the ways §6.1 and §6.2 predict it
must:

1. `CHAR` is **already 0-based** (unlike a diagnostic's column, which is 1-based and needs `- 1`),
   so no subtraction happens on it. `LINE` is 1-based, like a diagnostic's, and is decremented as
   §6.5 step 1 does.
2. `COLUMN` (`CHAR + 1`) is not used for the conversion at all — it is kept on [`TexteditUri`] only
   so a caller can assert the invariant against real output, per that type's own documentation.
   Converting from `CHAR` directly, rather than deriving a 0-based value from `COLUMN`, avoids
   re-introducing an off-by-one the two fields' own relationship makes easy to get backwards.
3. Call `LineIndex::line_col_to_offset` with `PositionEncoding::Utf32` — the identical encoding §6.5
   uses, because the cross-check holds: a diagnostic's column and a `textedit:` URI's
   `CHAR`/`COLUMN` are the same quantity, code points, reached through two different LilyPond code
   paths. There is no byte-order-mark correction here that mirrors §6.5 step 2, because the
   measurements were not taken against a BOM-prefixed file; a future re-verification should check
   this rather than assume it.
4. If that returns `None` — the file has changed since the build that produced this URI ran, so the
   position it names no longer exists — the caller receives
   `PointClickError::PositionOutOfRange` rather than a clamped guess: unlike a diagnostic (whose
   column, per §6.5 step 4, is trusted because it was just measured against the same content the
   caller is about to read), a `textedit:` URI can be considerably older than the file it names,
   and clamping it to *some* position would silently point at the wrong note.

The fixtures that catch a mistake here are the same shape as §6.5's: a link captured from real SVG
output on a line with `é`, one with `𝄞`, and a URI whose line/column no longer exists in the file's
current content, to prove the `None` path is taken rather than papered over.

---

## 7. Related documents

- [ARCHITECTURE.md](ARCHITECTURE.md) §6.2 — `Span` and `FileId` as concepts, and the rule that
  conversion happens at the boundary.
- [GLOSSARY.md](GLOSSARY.md) — `textedit URI`, and the warning attached to it.
- [CONVENTIONS.md](CONVENTIONS.md) §1.3 — why a position is a newtype and not a `u32`.
- `crates/lilycore/README.md` — the measured baseline and the machine it was taken on.
- [TOOLCHAIN.md](TOOLCHAIN.md) §8 — the same findings from the toolchain's side, including why
  nothing may compile a score under `LC_ALL=C`.
- `fixtures/unicode/` — the inputs that catch a byte-versus-code-point mistake.
- `cargo doc --package lilycore --open` — `lilycore::text`, which carries the invariants as rustdoc.
