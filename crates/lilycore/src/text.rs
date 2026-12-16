// SPDX-License-Identifier: MIT OR Apache-2.0

//! Document storage, line indexing, and provably correct position-encoding conversion.
//!
//! **Owns**: [`Text`], [`LineIndex`], [`LineCol`], [`PositionEncoding`], [`LineEnding`],
//! [`TextEdit`], [`TextEdits`] and [`OffsetMap`].
//!
//! **Does not own**: anything about what the text means. This module does not know that a document
//! is LilyPond source, and it does not know what a token is.
//!
//! # The rule this module exists to enforce
//!
//! **Every conversion between a byte offset and a line/column pair names its encoding.** There is
//! no default, no `impl Default for PositionEncoding`, and no function in this crate that converts a
//! position without an explicit [`PositionEncoding`] argument. LilyPond reports byte offsets, LSP
//! clients speak UTF-16 code units by default, Monaco speaks UTF-16, and Rust strings are UTF-8.
//! One silent assumption anywhere in that chain puts the cursor in the wrong place on every file
//! containing a non-ASCII character — and LilyPond sources contain them routinely, in lyrics, titles
//! and markup. See [`docs/POSITION-ENCODING.md`][enc].
//!
//! [enc]: https://github.com/LilyForge/LilyForge/blob/main/docs/POSITION-ENCODING.md
//!
//! # Invariants
//!
//! These are guarantees, tested by the property tests beside this module:
//!
//! 1. **Round-trip identity.** For every document and every *valid* offset — a UTF-8 character
//!    boundary that is not in the interior of a line terminator — and in every encoding,
//!    [`LineIndex::offset_to_line_col`] followed by [`LineIndex::line_col_to_offset`] returns the
//!    original offset. The converse holds for every position the first function can produce.
//! 2. **Boundaries.** Every offset this module returns lies on a character boundary. An offset that
//!    does not is rejected — with `None` from a conversion, or with
//!    [`CoreError::NotOnCharBoundary`] from an edit — never rounded to a nearby one.
//! 3. **Agreement with a naive implementation.** Conversions agree, for arbitrary Unicode including
//!    astral-plane characters, with a direct implementation over `str::char_indices` and
//!    `char::len_utf16`.
//! 4. **Edits preserve validity.** Applying a [`TextEdits`] to a [`Text`] yields a `Text` whose rope
//!    is valid UTF-8 and whose content equals the result of applying the same edits to a `String`.
//! 5. **Nothing is normalised.** Line endings are detected and reported, never rewritten. A byte
//!    order mark is detected, excluded from the content, and reported, never silently discarded.
//!
//! # Panics
//!
//! None. No function in this module panics on any input, including an offset in the middle of a
//! character, an out-of-range line, a 4 GiB document or a rope operation that fails.

use std::fmt;
use std::sync::{Arc, OnceLock};

use camino::Utf8Path;
use ropey::Rope;
use rustc_hash::FxHashMap;

use crate::error::{CoreError, Result};
use crate::span::{TextRange, TextSize};

/// How a column is counted.
///
/// The three encodings LilyForge has to speak, and the reason every conversion in this crate names
/// one. The variants' `serde` representations are the strings the LSP `positionEncoding` capability
/// uses, so that `lilyls` can negotiate with a client without a translation table.
///
/// There is deliberately **no** `Default` implementation. A default would be chosen once, by
/// whoever wrote the type, and then silently applied in the one place where the client had asked for
/// something else.
///
/// Its `serde` representation is **not** behind the `serde` feature: it is a configuration setting
/// (`position_encoding` in `config.toml`), and configuration is parsed from TOML by `serde`, so its
/// implementations are load-bearing rather than optional. See the feature matrix in the crate
/// documentation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum PositionEncoding {
    /// Columns count UTF-8 bytes. LilyForge's internal representation, and what LilyPond reports.
    #[serde(rename = "utf-8")]
    Utf8,
    /// Columns count UTF-16 code units. The LSP default, and what Monaco uses. A character outside
    /// the Basic Multilingual Plane counts as two.
    #[serde(rename = "utf-16")]
    Utf16,
    /// Columns count Unicode scalar values. One per `char`.
    #[serde(rename = "utf-32")]
    Utf32,
}

impl PositionEncoding {
    /// The name this encoding has in the LSP `positionEncoding` capability.
    #[must_use]
    pub const fn lsp_name(self) -> &'static str {
        match self {
            Self::Utf8 => "utf-8",
            Self::Utf16 => "utf-16",
            Self::Utf32 => "utf-32",
        }
    }
}

impl fmt::Display for PositionEncoding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.lsp_name())
    }
}

/// A line terminator.
///
/// LilyPond sources are edited on all three platforms, frequently on more than one for the same
/// score. A tool that normalises line endings on save turns a one-character change into a diff
/// touching every line, which is why this crate detects and reports the ending and never rewrites
/// it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum LineEnding {
    /// `\n`. Unix, and the default for a document with no terminator at all.
    Lf,
    /// `\r\n`. Windows.
    CrLf,
    /// `\r`. Classic Mac OS, still found in older scores.
    Cr,
}

impl LineEnding {
    /// The characters this ending consists of.
    ///
    /// Code that inserts a new line into a document uses this rather than a literal `"\n"`, so that
    /// the insertion matches the document it goes into.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::CrLf => "\r\n",
            Self::Cr => "\r",
        }
    }

    /// The ending's length in bytes.
    #[must_use]
    pub const fn len(self) -> TextSize {
        match self {
            Self::Lf | Self::Cr => TextSize::new(1),
            Self::CrLf => TextSize::new(2),
        }
    }
}

impl fmt::Display for LineEnding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Lf => "LF",
            Self::CrLf => "CRLF",
            Self::Cr => "CR",
        };
        f.write_str(name)
    }
}

/// A zero-based line and column.
///
/// # Invariants
///
/// - Both fields are zero-based, as in LSP. An editor that displays one-based numbers adds one at
///   the point of display.
/// - **`col` is in the units of whichever [`PositionEncoding`] produced it, and this type does not
///   record which.** It cannot: LSP sends a bare line/character pair and the encoding is negotiated
///   once per session. The discipline is therefore in the API around it — every conversion names its
///   encoding — and the rule for consumers is that a `LineCol` never travels further than the code
///   that knows the encoding it was made with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct LineCol {
    /// The zero-based line.
    pub line: u32,
    /// The zero-based column, in the units of the encoding that produced it.
    pub col: u32,
}

impl LineCol {
    /// A position from a line and a column.
    #[must_use]
    pub const fn new(line: u32, col: u32) -> Self {
        Self { line, col }
    }
}

/// One non-ASCII character, recorded so that a column can be converted without rescanning the text.
#[derive(Debug, Clone, Copy)]
struct WideChar {
    /// Offset of the character's first byte, from the start of the document.
    start: TextSize,
    /// The character's length in UTF-8 bytes: 2, 3 or 4.
    len: u8,
}

impl WideChar {
    /// How many code units this character occupies in `encoding`.
    const fn units(self, encoding: PositionEncoding) -> u32 {
        match encoding {
            PositionEncoding::Utf8 => self.len as u32,
            // Exactly the four-byte characters are the surrogate pairs: U+10000 and above.
            PositionEncoding::Utf16 if self.len == 4 => 2,
            PositionEncoding::Utf16 | PositionEncoding::Utf32 => 1,
        }
    }
}

/// The line structure of one [`Text`], and the conversions that depend on it.
///
/// Built once per document version, on first use, and cached by the [`Text`] it belongs to.
///
/// # Invariants
///
/// - A `LineIndex` is only obtainable from [`Text::line_index`], which borrows it from the `Text`
///   it describes. It has no public constructor, so there is no way to build one against one
///   document and then apply it to another for as long as the borrow lasts. This is the "enforce by
///   construction, not by convention", the rule this crate's data model follows throughout.
/// - Every document has at least one line. An empty document has exactly one, empty, line; a
///   document ending in a terminator has an empty final line, as LSP requires.
///
/// # Performance
///
/// - Construction is a single pass over the bytes: one `Vec` push per line, and one entry per
///   non-ASCII character.
/// - Locating the line containing an offset is a binary search: O(log n) in the number of lines.
/// - Converting a column is O(1) for a line containing no non-ASCII byte, and O(k) in the number of
///   non-ASCII characters in that line otherwise. **The fast path is the common one**: the table of
///   wide characters is sparse, keyed by line, and a line that is entirely ASCII — nearly every line
///   of nearly every LilyPond source — is simply absent from it, so the conversion is a subtraction.
#[derive(Debug, Clone)]
pub struct LineIndex {
    /// The offset of each line's first byte. Length is the line count; the first element is zero.
    line_starts: Vec<TextSize>,
    /// The length in bytes of each line's terminator: 0, 1 or 2. The final line's is always 0.
    terminator_lens: Vec<u8>,
    /// The document's length in bytes.
    len: TextSize,
    /// The non-ASCII characters of each line that has any. Absent for an all-ASCII line.
    wide: FxHashMap<u32, Box<[WideChar]>>,
    /// How many terminators of each kind were seen, for [`LineIndex::dominant_line_ending`].
    lf: u32,
    crlf: u32,
    cr: u32,
}

impl LineIndex {
    /// Scan `rope` and build its index.
    ///
    /// Private: see the invariants on the type.
    fn build(rope: &Rope) -> Self {
        let mut index = Self {
            line_starts: vec![TextSize::ZERO],
            terminator_lens: Vec::new(),
            len: TextSize::ZERO,
            wide: FxHashMap::default(),
            lf: 0,
            crlf: 0,
            cr: 0,
        };

        let mut wide_in_line: Vec<WideChar> = Vec::new();
        // Set while the previous byte was a `\r` whose successor has not yet been seen: a `\r` is
        // only a terminator once we know whether an `\n` follows it, and the pair may in principle
        // straddle two rope chunks.
        let mut pending_cr: Option<u32> = None;
        let mut offset: u32 = 0;

        for chunk in rope.chunks() {
            for byte in chunk.bytes() {
                if let Some(cr_at) = pending_cr.take() {
                    if byte == b'\n' {
                        index.push_line(cr_at, 2, &mut wide_in_line);
                        index.crlf += 1;
                        offset = offset.saturating_add(1);
                        continue;
                    }
                    index.push_line(cr_at, 1, &mut wide_in_line);
                    index.cr += 1;
                }

                match byte {
                    b'\n' => {
                        index.push_line(offset, 1, &mut wide_in_line);
                        index.lf += 1;
                    }
                    b'\r' => pending_cr = Some(offset),
                    // A UTF-8 leading byte of a multi-byte sequence. Continuation bytes
                    // (`0x80..=0xBF`) are skipped: they belong to the character already recorded.
                    0xC0..=0xF7 => wide_in_line.push(WideChar {
                        start: TextSize::new(offset),
                        len: utf8_len(byte),
                    }),
                    _ => {}
                }

                offset = offset.saturating_add(1);
            }
        }

        if let Some(cr_at) = pending_cr {
            index.push_line(cr_at, 1, &mut wide_in_line);
            index.cr += 1;
        }

        // The final line has no terminator, and its content runs to the end of the document.
        index.terminator_lens.push(0);
        index.len = TextSize::new(offset);
        if !wide_in_line.is_empty() {
            let line = u32::try_from(index.line_starts.len().saturating_sub(1)).unwrap_or(u32::MAX);
            index.wide.insert(line, wide_in_line.into_boxed_slice());
        }

        index.line_starts.shrink_to_fit();
        index.terminator_lens.shrink_to_fit();
        index
    }

    /// Close the current line at `content_end` and open the next one after its terminator.
    fn push_line(
        &mut self,
        content_end: u32,
        terminator_len: u8,
        wide_in_line: &mut Vec<WideChar>,
    ) {
        let line = u32::try_from(self.line_starts.len().saturating_sub(1)).unwrap_or(u32::MAX);
        if !wide_in_line.is_empty() {
            self.wide
                .insert(line, std::mem::take(wide_in_line).into_boxed_slice());
        }
        self.terminator_lens.push(terminator_len);
        self.line_starts.push(TextSize::new(
            content_end.saturating_add(u32::from(terminator_len)),
        ));
    }

    /// How many lines the document has. Always at least one.
    #[must_use]
    pub fn line_count(&self) -> u32 {
        // The vector is built one push at a time and a `u32` offset bounds the byte length, so the
        // line count cannot exceed `u32::MAX`.
        u32::try_from(self.line_starts.len()).unwrap_or(u32::MAX)
    }

    /// The document's length in bytes.
    #[must_use]
    pub fn len(&self) -> TextSize {
        self.len
    }

    /// Whether the document is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == TextSize::ZERO
    }

    /// The offset of `line`'s first byte, or `None` if there is no such line.
    #[must_use]
    pub fn line_start(&self, line: u32) -> Option<TextSize> {
        self.line_starts.get(line as usize).copied()
    }

    /// The range of `line`'s content, **excluding** its terminator.
    ///
    /// Returns `None` if there is no such line. The last line of every document is addressable, even
    /// when it is empty because the document ends with a terminator.
    #[must_use]
    pub fn line_range(&self, line: u32) -> Option<TextRange> {
        let start = self.line_start(line)?;
        let end = self.line_content_end(line)?;
        // `content_end >= start` by construction, so this cannot be an invalid range.
        TextRange::new(start, end).ok()
    }

    /// The range of `line` **including** its terminator.
    ///
    /// This is the range to replace when rewriting a whole line — a formatter or an LSP edit that
    /// drops a line must take its terminator with it — and it equals
    /// [`line_range`](Self::line_range) for the final line, which has none.
    #[must_use]
    pub fn line_range_with_terminator(&self, line: u32) -> Option<TextRange> {
        let start = self.line_start(line)?;
        let end = match self.line_starts.get(line as usize + 1) {
            Some(&next) => next,
            None => self.len,
        };
        TextRange::new(start, end).ok()
    }

    /// The line ending used by the majority of this document's lines.
    ///
    /// Ties go to the more common ending in practice, in the order `LF`, `CRLF`, `CR`. A document
    /// with no terminator at all reports [`LineEnding::Lf`], which is the value a caller inserting
    /// the document's first line ending would otherwise have to invent.
    #[must_use]
    pub fn dominant_line_ending(&self) -> LineEnding {
        if self.lf >= self.crlf && self.lf >= self.cr {
            LineEnding::Lf
        } else if self.crlf >= self.cr {
            LineEnding::CrLf
        } else {
            LineEnding::Cr
        }
    }

    /// Whether the document mixes line endings.
    ///
    /// Worth reporting to the user — it is usually an accident, and it is the reason a diff looks
    /// larger than the change — but never worth silently repairing.
    #[must_use]
    pub fn has_mixed_line_endings(&self) -> bool {
        u32::from(self.lf > 0) + u32::from(self.crlf > 0) + u32::from(self.cr > 0) > 1
    }

    /// The end of `line`'s content: its terminator's first byte, or the end of the document.
    fn line_content_end(&self, line: u32) -> Option<TextSize> {
        let index = line as usize;
        let terminator = u32::from(*self.terminator_lens.get(index)?);
        match self.line_starts.get(index + 1) {
            Some(&next_start) => next_start.checked_sub(TextSize::new(terminator)),
            None => Some(self.len),
        }
    }

    /// The line containing `offset`, by binary search.
    fn line_of(&self, offset: TextSize) -> u32 {
        // `partition_point` gives the count of line starts at or before the offset; the first is
        // always zero, so the count is at least one and the subtraction cannot underflow.
        let count = self.line_starts.partition_point(|&start| start <= offset);
        u32::try_from(count.saturating_sub(1)).unwrap_or(u32::MAX)
    }

    /// The non-ASCII characters of `line`, in ascending order. Empty for an all-ASCII line.
    fn wide_chars(&self, line: u32) -> &[WideChar] {
        self.wide.get(&line).map_or(&[], |chars| &**chars)
    }

    /// Convert a byte offset to a line and a column counted in `encoding`.
    ///
    /// Returns `None` when the offset is not a valid position, which means one of:
    ///
    /// - it is past the end of the document;
    /// - it is not on a UTF-8 character boundary;
    /// - it is in the **interior of a line terminator** — the single offset between the `\r` and the
    ///   `\n` of a `CRLF`. That offset is not a place a cursor can be, and mapping it to either
    ///   neighbouring line would break the round-trip guarantee. Offsets *at* the terminator's first
    ///   byte are valid and denote the end of the line.
    ///
    /// # Examples
    ///
    /// ```
    /// use lilycore::text::{PositionEncoding, Text};
    /// use lilycore::span::TextSize;
    ///
    /// // "Ré" is three bytes: `R` plus a two-byte `é`.
    /// let text = Text::from_str("Ré\nmi")?;
    /// let index = text.line_index();
    ///
    /// let after_e_acute = TextSize::new(3);
    /// assert_eq!(index.offset_to_line_col(after_e_acute, PositionEncoding::Utf8).unwrap().col, 3);
    /// assert_eq!(index.offset_to_line_col(after_e_acute, PositionEncoding::Utf16).unwrap().col, 2);
    /// assert_eq!(index.offset_to_line_col(after_e_acute, PositionEncoding::Utf32).unwrap().col, 2);
    ///
    /// // Inside the `é`: not a position.
    /// assert!(index.offset_to_line_col(TextSize::new(2), PositionEncoding::Utf8).is_none());
    /// # Ok::<_, lilycore::error::CoreError>(())
    /// ```
    #[must_use]
    pub fn offset_to_line_col(
        &self,
        offset: TextSize,
        encoding: PositionEncoding,
    ) -> Option<LineCol> {
        if offset > self.len {
            return None;
        }

        let line = self.line_of(offset);
        let start = self.line_start(line)?;
        let content_end = self.line_content_end(line)?;
        if offset > content_end {
            // Inside a `CRLF` terminator.
            return None;
        }

        let mut col = offset.to_u32().checked_sub(start.to_u32())?;

        // The fast path is the empty slice: an all-ASCII line is absent from the table, the loop
        // does not run, and the column is the byte distance. In UTF-8 the correction below is
        // always zero, so the same loop serves all three encodings without a branch — what it is
        // doing for UTF-8 is the boundary check.
        for wide in self.wide_chars(line) {
            if wide.start >= offset {
                break;
            }
            let byte_len = u32::from(wide.len);
            // A character the offset falls inside is not a boundary.
            if wide.start.to_u32().checked_add(byte_len)? > offset.to_u32() {
                return None;
            }
            col = col.checked_sub(byte_len.checked_sub(wide.units(encoding))?)?;
        }

        Some(LineCol { line, col })
    }

    /// Convert a line and a column counted in `encoding` to a byte offset.
    ///
    /// Returns `None` when the position does not exist, which means one of:
    ///
    /// - the line is past the end of the document;
    /// - the column is past the end of that line's content. Note that LSP clients routinely send
    ///   such positions, and clamping them is a policy decision this crate does not take: `lilyls`
    ///   clamps deliberately, where it can say in its own documentation that it does.
    /// - the column falls inside a character rather than between two.
    ///
    /// # Examples
    ///
    /// ```
    /// use lilycore::text::{LineCol, PositionEncoding, Text};
    /// use lilycore::span::TextSize;
    ///
    /// // A treble clef, U+1D11E, is four UTF-8 bytes and two UTF-16 code units.
    /// let text = Text::from_str("\u{1d11e}x")?;
    /// let index = text.line_index();
    ///
    /// let after_clef_utf16 = LineCol::new(0, 2);
    /// assert_eq!(
    ///     index.line_col_to_offset(after_clef_utf16, PositionEncoding::Utf16),
    ///     Some(TextSize::new(4)),
    /// );
    /// // Column 1 in UTF-16 is the middle of the surrogate pair.
    /// assert_eq!(index.line_col_to_offset(LineCol::new(0, 1), PositionEncoding::Utf16), None);
    /// # Ok::<_, lilycore::error::CoreError>(())
    /// ```
    #[must_use]
    pub fn line_col_to_offset(&self, pos: LineCol, encoding: PositionEncoding) -> Option<TextSize> {
        let start = self.line_start(pos.line)?;
        let content_end = self.line_content_end(pos.line)?;
        let content_len = content_end.to_u32().checked_sub(start.to_u32())?;

        let wide = self.wide_chars(pos.line);
        if wide.is_empty() {
            // The fast path: in an all-ASCII line every encoding counts the same units, so no scan
            // is needed at all.
            return (pos.col <= content_len)
                .then(|| TextSize::new(start.to_u32().saturating_add(pos.col)));
        }

        let mut byte: u32 = 0;
        let mut unit: u32 = 0;

        for wide in wide {
            let wide_byte = wide.start.to_u32().checked_sub(start.to_u32())?;
            let ascii_run = wide_byte.checked_sub(byte)?;

            // Inside the run of ASCII before this character, one byte is one unit in every
            // encoding.
            if pos.col < unit.checked_add(ascii_run)? {
                let within = pos.col.checked_sub(unit)?;
                return Some(TextSize::new(
                    start.to_u32().checked_add(byte)?.checked_add(within)?,
                ));
            }
            byte = byte.checked_add(ascii_run)?;
            unit = unit.checked_add(ascii_run)?;

            let units = wide.units(encoding);
            if pos.col < unit.checked_add(units)? {
                // `pos.col >= unit` here, so equality means the character's first byte and anything
                // else means its interior.
                return (pos.col == unit)
                    .then(|| TextSize::new(start.to_u32().saturating_add(byte)));
            }
            unit = unit.checked_add(units)?;
            byte = byte.checked_add(u32::from(wide.len))?;
        }

        let tail = content_len.checked_sub(byte)?;
        if pos.col <= unit.checked_add(tail)? {
            let within = pos.col.checked_sub(unit)?;
            return Some(TextSize::new(
                start.to_u32().checked_add(byte)?.checked_add(within)?,
            ));
        }
        None
    }

    /// Convert a byte range to a pair of positions counted in `encoding`.
    ///
    /// The form LSP needs, since an LSP `Range` is two positions. `None` if either end is not a
    /// valid position, for the reasons given on [`offset_to_line_col`](Self::offset_to_line_col).
    #[must_use]
    pub fn range_to_line_cols(
        &self,
        range: TextRange,
        encoding: PositionEncoding,
    ) -> Option<(LineCol, LineCol)> {
        let start = self.offset_to_line_col(range.start(), encoding)?;
        let end = self.offset_to_line_col(range.end(), encoding)?;
        Some((start, end))
    }

    /// Convert a pair of positions counted in `encoding` to a byte range.
    ///
    /// # Errors
    ///
    /// [`CoreError::InvalidRange`] if the converted end precedes the converted start, which happens
    /// when the caller passes positions in the wrong order.
    ///
    /// Returns `Ok(None)` — rather than an error — when either position does not exist, so that a
    /// caller can distinguish "the client sent a position past the end of the line", which is
    /// routine, from "the client sent an inverted range", which is a client defect.
    pub fn line_cols_to_range(
        &self,
        start: LineCol,
        end: LineCol,
        encoding: PositionEncoding,
    ) -> Result<Option<TextRange>> {
        let (Some(start), Some(end)) = (
            self.line_col_to_offset(start, encoding),
            self.line_col_to_offset(end, encoding),
        ) else {
            return Ok(None);
        };
        TextRange::new(start, end).map(Some)
    }
}

/// The length in bytes of the UTF-8 character beginning with `leading`.
const fn utf8_len(leading: u8) -> u8 {
    match leading {
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        // The input is a `&str`, so the only remaining case for a leading byte is a four-byte
        // sequence.
        _ => 4,
    }
}

/// An immutable document: rope-backed, cheap to clone, cheap to edit.
///
/// # Invariants
///
/// - **Immutable.** Every operation that changes the content produces a new `Text`. This is what
///   makes snapshot-based concurrency possible: a reader clones a `Text`, drops whatever lock it
///   held, and works from a value that no writer can change underneath it. `lilyparse`'s query
///   database generalises this pattern to everything it derives.
/// - **Cheap to clone.** Cloning shares the rope's internal nodes; it is not a copy of the text.
/// - **Valid UTF-8**, always. There is no constructor that accepts invalid bytes, and no edit that
///   can produce them.
/// - **No byte order mark in the content.** A leading U+FEFF is detected, removed from the content,
///   and reported by [`has_bom`](Self::has_bom); every offset is into the content *after* it. See
///   [`bom_len`](Self::bom_len), which exists precisely so that code converting a file byte offset —
///   LilyPond's diagnostics, a `textedit:` URI — can add it back.
/// - **Line endings untouched.** Editing a `CRLF` document leaves every existing `CRLF` exactly
///   where it was. Text inserted by an edit is inserted verbatim: this crate never translates a
///   `\n` in an edit's replacement text, because silent translation is normalisation, and callers
///   who want the document's own ending ask for it with [`line_ending`](Self::line_ending).
///
/// # Panics
///
/// None.
///
/// # Examples
///
/// ```
/// use lilycore::text::Text;
///
/// let text = Text::from_str("\u{feff}c d e\r\n")?;
/// assert!(text.has_bom());
/// assert_eq!(text.line_ending(), lilycore::text::LineEnding::CrLf);
/// // The mark is not part of the content, so `c` is at offset zero.
/// assert_eq!(text.slice(lilycore::span::TextRange::at(0.into(), 1.into())?), Some("c".to_owned()));
/// # Ok::<_, lilycore::error::CoreError>(())
/// ```
#[derive(Clone, Default)]
pub struct Text {
    rope: Rope,
    has_bom: bool,
    /// Derived, built on first use. Not part of the value's identity, which is why [`PartialEq`]
    /// ignores it and why a clone does not force it.
    index: OnceLock<Arc<LineIndex>>,
}

impl Text {
    /// The UTF-8 byte order mark, as a string.
    pub const BOM: &'static str = "\u{feff}";

    /// An empty document with no byte order mark.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// A document from a string.
    ///
    /// A leading byte order mark is removed from the content and recorded. Nothing else is changed:
    /// line endings are left exactly as they are.
    ///
    /// # Errors
    ///
    /// [`CoreError::TextTooLarge`] if the string is longer than [`TextSize::MAX`] bytes. Offsets are
    /// `u32` — see [`crate::span`] for why — so a larger document cannot be addressed.
    #[allow(
        clippy::should_implement_trait,
        reason = "the name is `lilycore`'s API contract, and `FromStr` cannot express the \
                  byte-order-mark handling documented above without also accepting the mark in \
                  the middle of a parse"
    )]
    pub fn from_str(s: &str) -> Result<Self> {
        let (content, has_bom) = match s.strip_prefix(Self::BOM) {
            Some(rest) => (rest, true),
            None => (s, false),
        };

        if TextSize::from_usize(content.len()).is_none() {
            return Err(CoreError::TextTooLarge {
                path: None,
                len: content.len(),
                max: u32::MAX,
            });
        }

        Ok(Self {
            rope: Rope::from_str(content),
            has_bom,
            index: OnceLock::new(),
        })
    }

    /// A document from a file's bytes.
    ///
    /// The path is carried only so that a failure can name the file, which is the difference between
    /// an actionable message and a mystery.
    ///
    /// # Errors
    ///
    /// - [`CoreError::InvalidUtf8`] if the bytes are not valid UTF-8, naming the file and the offset
    ///   of the first invalid byte. This is a normal, expected outcome — LilyPond sources are UTF-8,
    ///   but users open files that are not — and this crate does not transcode.
    /// - [`CoreError::TextTooLarge`] if the file is longer than [`TextSize::MAX`] bytes.
    pub fn from_bytes(bytes: &[u8], path: &Utf8Path) -> Result<Self> {
        let text = std::str::from_utf8(bytes).map_err(|error| CoreError::InvalidUtf8 {
            path: path.to_owned(),
            valid_up_to: error.valid_up_to(),
            error_len: error.error_len().and_then(|len| u8::try_from(len).ok()),
        })?;

        Self::from_str(text).map_err(|error| match error {
            CoreError::TextTooLarge { len, max, .. } => CoreError::TextTooLarge {
                path: Some(path.to_owned()),
                len,
                max,
            },
            other => other,
        })
    }

    /// The document's length in bytes, excluding any byte order mark.
    #[must_use]
    pub fn len(&self) -> TextSize {
        // The constructors reject anything longer, so the conversion cannot fail.
        TextSize::from_usize(self.rope.len_bytes()).unwrap_or(TextSize::MAX)
    }

    /// Whether the document is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rope.len_bytes() == 0
    }

    /// The document's line index, built on first use and cached.
    ///
    /// The returned reference borrows from `self`, which is what stops an index from one document
    /// being used with offsets from another.
    #[must_use]
    pub fn line_index(&self) -> &LineIndex {
        self.index
            .get_or_init(|| Arc::new(LineIndex::build(&self.rope)))
    }

    /// The line ending used by the majority of this document's lines.
    ///
    /// Recomputed from the current content — via [`line_index`](Self::line_index) — rather than
    /// remembered from when the document was loaded, so that it is always an honest description of
    /// what the document actually contains. Editing never changes existing terminators, so a `CRLF`
    /// document stays a `CRLF` document.
    #[must_use]
    pub fn line_ending(&self) -> LineEnding {
        self.line_index().dominant_line_ending()
    }

    /// Whether the document began with a UTF-8 byte order mark.
    ///
    /// The mark is not part of the content. A caller that writes the document back to disk is
    /// responsible for re-emitting it; this crate does not write files.
    #[must_use]
    pub fn has_bom(&self) -> bool {
        self.has_bom
    }

    /// The number of bytes the byte order mark occupies in the file: three, or zero.
    ///
    /// **Add this to any byte offset that came from outside LilyForge** — a LilyPond diagnostic, a
    /// `textedit:` URI, a `wc -c` count — before treating it as an offset into this document, and
    /// subtract it when going the other way. Forgetting to is a three-byte error that only appears
    /// on files a Windows editor has saved, which is exactly the kind of bug that reaches users.
    #[must_use]
    pub fn bom_len(&self) -> TextSize {
        if self.has_bom {
            TextSize::new(3)
        } else {
            TextSize::ZERO
        }
    }

    /// The text in `range`, or `None` if the range is out of bounds or not on character boundaries.
    #[must_use]
    pub fn slice(&self, range: TextRange) -> Option<String> {
        self.rope
            .get_byte_slice(range.start().to_usize()..range.end().to_usize())
            .map(|slice| slice.to_string())
    }

    /// The content of `line`, excluding its terminator, or `None` if there is no such line.
    #[must_use]
    pub fn line(&self, line: u32) -> Option<String> {
        self.slice(self.line_index().line_range(line)?)
    }

    /// The document's content as a sequence of contiguous string chunks.
    ///
    /// The way to scan the whole document without materialising it: a lexer walks the chunks and
    /// keeps its own offset. Chunk boundaries always fall on character boundaries, and no
    /// `CRLF` pair is split across two chunks.
    pub fn chunks(&self) -> impl Iterator<Item = &str> + '_ {
        self.rope.chunks()
    }

    /// Apply `edits`, producing a new document and the map from its predecessor's offsets to its
    /// own.
    ///
    /// The edits' ranges are all interpreted against **this** document, not against the
    /// intermediate results — which is why they must not overlap, and why
    /// [`TextEdits::new`] rejects overlapping ones rather than defining an application order.
    ///
    /// The returned [`OffsetMap`] is what incremental reparsing needs to move the previous parse's
    /// spans forward without reparsing.
    ///
    /// # Errors
    ///
    /// - [`CoreError::EditOutOfBounds`] if an edit's range extends past the end of the document.
    /// - [`CoreError::NotOnCharBoundary`] if an edit's range starts or ends inside a character.
    ///
    /// # Examples
    ///
    /// ```
    /// use lilycore::span::{TextRange, TextSize};
    /// use lilycore::text::{Text, TextEdit, TextEdits};
    ///
    /// let before = Text::from_str("c d e\r\nf g a\r\n")?;
    /// let edits = TextEdits::new(vec![TextEdit::new(
    ///     TextRange::new(TextSize::new(2), TextSize::new(3))?,
    ///     "dis",
    /// )])?;
    ///
    /// let (after, map) = before.apply(&edits)?;
    /// assert_eq!(after.to_string(), "c dis e\r\nf g a\r\n");
    /// // Only the intended change: both line endings survive.
    /// assert_eq!(after.line_ending(), lilycore::text::LineEnding::CrLf);
    /// // The second line moved forward by the two bytes the edit added.
    /// assert_eq!(map.map(TextSize::new(7)), TextSize::new(9));
    /// # Ok::<_, lilycore::error::CoreError>(())
    /// ```
    pub fn apply(&self, edits: &TextEdits) -> Result<(Self, OffsetMap)> {
        let len = self.len();
        let mut entries = Vec::with_capacity(edits.len());
        let mut delta: i64 = 0;

        for edit in edits {
            if edit.range.end() > len {
                return Err(CoreError::EditOutOfBounds {
                    range: (edit.range.start().to_u32(), edit.range.end().to_u32()),
                    len: len.to_u32(),
                });
            }
            self.require_boundary(edit.range.start())?;
            self.require_boundary(edit.range.end())?;

            let post_start = offset_plus(edit.range.start(), delta);
            let new_len =
                TextSize::from_usize(edit.new_text.len()).ok_or(CoreError::TextTooLarge {
                    path: None,
                    len: edit.new_text.len(),
                    max: u32::MAX,
                })?;
            let post_end = post_start.saturating_add(new_len);
            entries.push(OffsetMapEntry {
                pre_start: edit.range.start(),
                pre_end: edit.range.end(),
                post_start,
                post_end,
            });
            delta += i64::from(new_len.to_u32()) - i64::from(edit.range.len().to_u32());
        }

        let mut rope = self.rope.clone();
        // Back to front, so that an edit's offsets are still the offsets of the document its range
        // was written against.
        for edit in edits.iter().rev() {
            let start_char = rope
                .try_byte_to_char(edit.range.start().to_usize())
                .map_err(|_| CoreError::NotOnCharBoundary {
                    offset: edit.range.start().to_u32(),
                })?;
            let end_char = rope
                .try_byte_to_char(edit.range.end().to_usize())
                .map_err(|_| CoreError::NotOnCharBoundary {
                    offset: edit.range.end().to_u32(),
                })?;

            if end_char > start_char {
                rope.try_remove(start_char..end_char)
                    .map_err(|_| CoreError::EditOutOfBounds {
                        range: (edit.range.start().to_u32(), edit.range.end().to_u32()),
                        len: len.to_u32(),
                    })?;
            }
            if !edit.new_text.is_empty() {
                rope.try_insert(start_char, &edit.new_text).map_err(|_| {
                    CoreError::EditOutOfBounds {
                        range: (edit.range.start().to_u32(), edit.range.end().to_u32()),
                        len: len.to_u32(),
                    }
                })?;
            }
        }

        if TextSize::from_usize(rope.len_bytes()).is_none() {
            return Err(CoreError::TextTooLarge {
                path: None,
                len: rope.len_bytes(),
                max: u32::MAX,
            });
        }

        let after = Self {
            rope,
            has_bom: self.has_bom,
            index: OnceLock::new(),
        };
        Ok((
            after,
            OffsetMap {
                entries: entries.into_boxed_slice(),
            },
        ))
    }

    /// Fail unless `offset` is on a character boundary within the document.
    fn require_boundary(&self, offset: TextSize) -> Result<()> {
        let char_index = self.rope.try_byte_to_char(offset.to_usize()).map_err(|_| {
            CoreError::NotOnCharBoundary {
                offset: offset.to_u32(),
            }
        })?;
        let round_trip =
            self.rope
                .try_char_to_byte(char_index)
                .map_err(|_| CoreError::NotOnCharBoundary {
                    offset: offset.to_u32(),
                })?;
        if round_trip == offset.to_usize() {
            Ok(())
        } else {
            // `byte_to_char` rounds an interior byte down to the character containing it, so a
            // disagreement here is exactly the "inside a character" case.
            Err(CoreError::NotOnCharBoundary {
                offset: offset.to_u32(),
            })
        }
    }
}

/// Rewrite every line terminator in `text` that is not already `target`, leaving content and the
/// byte order mark otherwise untouched.
///
/// The one place line-ending conversion happens — through [`Text::apply`], like any other edit,
/// never by a caller splitting and rejoining lines with naive string replacement. A document
/// already entirely in `target` returns unchanged (no edit is generated for a terminator that
/// already matches).
///
/// # Errors
///
/// As [`Text::apply`].
pub fn convert_line_endings(text: &Text, target: LineEnding) -> Result<Text> {
    let index = text.line_index();
    let mut edits = Vec::new();
    for line in 0..index.line_count() {
        let (Some(content_range), Some(full_range)) = (
            index.line_range(line),
            index.line_range_with_terminator(line),
        ) else {
            continue;
        };
        if full_range == content_range {
            continue; // the last line, with no terminator to convert.
        }
        let terminator_range =
            TextRange::new(content_range.end(), full_range.end()).unwrap_or(full_range);
        if text.slice(terminator_range).as_deref() == Some(target.as_str()) {
            continue;
        }
        let Some(content) = text.slice(content_range) else {
            continue;
        };
        edits.push(TextEdit::new(
            full_range,
            format!("{content}{}", target.as_str()),
        ));
    }
    if edits.is_empty() {
        return Ok(text.clone());
    }
    let (converted, _map) = text.apply(&TextEdits::new(edits)?)?;
    Ok(converted)
}

/// Shift `offset` by a signed delta, clamping at the representable bounds.
fn offset_plus(offset: TextSize, delta: i64) -> TextSize {
    let shifted = i64::from(offset.to_u32()).saturating_add(delta);
    u32::try_from(shifted.max(0)).map_or(TextSize::MAX, TextSize::new)
}

/// Deliberately content-free: a `Debug` that printed the document would put the user's score into
/// every log line that formats a struct containing one, and
/// [`docs/CONVENTIONS.md`][conv] §4 forbids logging file contents.
///
/// [conv]: https://github.com/LilyForge/LilyForge/blob/main/docs/CONVENTIONS.md
impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Text")
            .field("len", &self.rope.len_bytes())
            .field("lines", &self.rope.len_lines())
            .field("has_bom", &self.has_bom)
            .finish_non_exhaustive()
    }
}

/// Writes the whole document.
///
/// This is the one deliberate way to get the content out as a `String`. It must never appear in a
/// `tracing` event: see [`Debug`](fmt::Debug) above.
impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for chunk in self.rope.chunks() {
            f.write_str(chunk)?;
        }
        Ok(())
    }
}

/// Compares content and byte order mark; ignores the cached line index, which is derived.
impl PartialEq for Text {
    fn eq(&self, other: &Self) -> bool {
        self.has_bom == other.has_bom && self.rope == other.rope
    }
}

impl Eq for Text {}

/// One replacement of a range of a document by a string.
///
/// An insertion is an edit whose range is empty; a deletion is one whose replacement is empty.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct TextEdit {
    /// The range to replace, in the document the edit was computed against.
    pub range: TextRange,
    /// What to put there. Inserted verbatim, including its line endings.
    pub new_text: String,
}

impl TextEdit {
    /// Replace `range` with `new_text`.
    #[must_use]
    pub fn new(range: TextRange, new_text: impl Into<String>) -> Self {
        Self {
            range,
            new_text: new_text.into(),
        }
    }

    /// Insert `text` at `offset`.
    #[must_use]
    pub fn insertion(offset: TextSize, text: impl Into<String>) -> Self {
        Self {
            range: TextRange::empty(offset),
            new_text: text.into(),
        }
    }

    /// Delete `range`.
    #[must_use]
    pub fn deletion(range: TextRange) -> Self {
        Self {
            range,
            new_text: String::new(),
        }
    }

    /// Whether the edit inserts without deleting.
    #[must_use]
    pub fn is_insertion(&self) -> bool {
        self.range.is_empty()
    }
}

/// An ordered, non-overlapping set of edits, all interpreted against one document.
///
/// # Invariants
///
/// - **Sorted** by range start, then by range end. Two edits with identical ranges keep the order
///   they were supplied in, so a caller that deliberately inserts two strings at the same point gets
///   them in the order it wrote them.
/// - **Non-overlapping**: no two ranges share a byte. Abutting edits — `0..3` and `3..5` — are
///   allowed, as is an insertion at the boundary of a replacement. Overlap is rejected at
///   construction rather than resolved by an application order, because there is no application
///   order that is not a silent choice about which edit wins.
/// - Every range is interpreted against the **pre-edit** document. This is what LSP and Monaco both
///   specify, and it is what makes an edit set computable without simulating it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(try_from = "Vec<TextEdit>", into = "Vec<TextEdit>")
)]
pub struct TextEdits {
    edits: Vec<TextEdit>,
}

#[cfg(feature = "serde")]
impl TryFrom<Vec<TextEdit>> for TextEdits {
    type Error = CoreError;

    fn try_from(edits: Vec<TextEdit>) -> Result<Self> {
        Self::new(edits)
    }
}

#[cfg(feature = "serde")]
impl From<TextEdits> for Vec<TextEdit> {
    fn from(edits: TextEdits) -> Self {
        edits.edits
    }
}

impl TextEdits {
    /// Validate and order `edits`.
    ///
    /// # Errors
    ///
    /// [`CoreError::OverlappingEdits`], naming **both** offending ranges. Knowing that an overlap
    /// exists is not enough to find it in an edit set a code action generated.
    pub fn new(mut edits: Vec<TextEdit>) -> Result<Self> {
        edits.sort_by_key(|edit| (edit.range.start(), edit.range.end()));

        for pair in edits.windows(2) {
            // `windows(2)` yields exactly two elements, so both indices exist.
            if let [first, second] = pair {
                if first.range.intersects(second.range) {
                    return Err(CoreError::OverlappingEdits {
                        first: (first.range.start().to_u32(), first.range.end().to_u32()),
                        second: (second.range.start().to_u32(), second.range.end().to_u32()),
                    });
                }
            }
        }

        Ok(Self { edits })
    }

    /// An empty edit set, which applies as the identity.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// A single edit.
    #[must_use]
    pub fn single(edit: TextEdit) -> Self {
        Self { edits: vec![edit] }
    }

    /// The edits, in order.
    #[must_use]
    pub fn as_slice(&self) -> &[TextEdit] {
        &self.edits
    }

    /// The edits, in order.
    pub fn iter(&self) -> std::slice::Iter<'_, TextEdit> {
        self.edits.iter()
    }

    /// How many edits there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.edits.len()
    }

    /// Whether there are no edits.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.edits.is_empty()
    }
}

impl<'a> IntoIterator for &'a TextEdits {
    type Item = &'a TextEdit;
    type IntoIter = std::slice::Iter<'a, TextEdit>;

    fn into_iter(self) -> Self::IntoIter {
        self.edits.iter()
    }
}

/// One edit's contribution to an [`OffsetMap`].
#[derive(Debug, Clone, Copy)]
struct OffsetMapEntry {
    pre_start: TextSize,
    pre_end: TextSize,
    post_start: TextSize,
    post_end: TextSize,
}

/// The map from a document's offsets to the offsets of the document an edit produced.
///
/// # The mapping rule
///
/// For an offset `o` in the pre-edit document, taking the edits in ascending order:
///
/// - An offset **before every edit** is unchanged.
/// - An offset **at or after an edit's end** moves by the accumulated difference between the lengths
///   of the replacements and the ranges they replaced. In particular, an offset at the position of a
///   pure **insertion** maps to *after* the inserted text: the insertion happened at that point, so
///   text that used to be there now follows it.
/// - An offset **strictly inside a replaced range** maps to the **start of the replacement**. There
///   is no correct answer here — the text it pointed at is gone — and the start is chosen because it
///   keeps the map monotone, keeps a collapsed range collapsed rather than inverted, and is what a
///   caller wants when it is moving a cursor out of deleted text.
///
/// The map is therefore monotone non-decreasing, which is what lets [`map_range`](Self::map_range)
/// produce a valid range without checking.
#[derive(Debug, Clone)]
pub struct OffsetMap {
    /// Ascending by `pre_start`, non-overlapping: the invariants of the [`TextEdits`] it came from.
    entries: Box<[OffsetMapEntry]>,
}

impl OffsetMap {
    /// The identity map, for the case where nothing was edited.
    #[must_use]
    pub fn identity() -> Self {
        Self {
            entries: Box::default(),
        }
    }

    /// Whether this map changes nothing.
    #[must_use]
    pub fn is_identity(&self) -> bool {
        self.entries.is_empty()
    }

    /// Where `offset` ended up, by the rule documented on the type.
    #[must_use]
    pub fn map(&self, offset: TextSize) -> TextSize {
        let count = self
            .entries
            .partition_point(|entry| entry.pre_start <= offset);
        let Some(entry) = count
            .checked_sub(1)
            .and_then(|index| self.entries.get(index))
        else {
            return offset;
        };

        if offset >= entry.pre_end {
            let past = offset.saturating_sub(entry.pre_end);
            entry.post_end.saturating_add(past)
        } else {
            entry.post_start
        }
    }

    /// Where `range` ended up.
    ///
    /// Both ends are mapped by [`map`](Self::map). Because that map is monotone, the result is
    /// always a valid range; a range wholly inside a replacement collapses to the empty range at the
    /// replacement's start.
    #[must_use]
    pub fn map_range(&self, range: TextRange) -> TextRange {
        let start = self.map(range.start());
        let end = self.map(range.end());
        TextRange::new(start, end).unwrap_or(TextRange::empty(start))
    }

    /// Where `span` ended up. The file is carried through unchanged.
    #[must_use]
    pub fn map_span(&self, span: crate::span::Span) -> crate::span::Span {
        crate::span::Span {
            file: span.file,
            range: self.map_range(span.range),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn text(s: &str) -> Text {
        Text::from_str(s).expect("the test input fits in a document")
    }

    fn range(start: u32, end: u32) -> TextRange {
        TextRange::new(TextSize::new(start), TextSize::new(end)).expect("a well-ordered range")
    }

    /// A naive reference implementation of the two conversions, written directly over `str`. The
    /// property tests compare the indexed implementation against this, which is the only way to
    /// have confidence in an optimised conversion.
    mod reference {
        use super::*;

        pub(super) fn line_starts(s: &str) -> Vec<u32> {
            let mut starts = vec![0u32];
            let bytes = s.as_bytes();
            let mut i = 0;
            while i < bytes.len() {
                match bytes[i] {
                    b'\n' => {
                        starts.push(u32::try_from(i + 1).unwrap());
                        i += 1;
                    }
                    b'\r' => {
                        let skip = if bytes.get(i + 1) == Some(&b'\n') {
                            2
                        } else {
                            1
                        };
                        starts.push(u32::try_from(i + skip).unwrap());
                        i += skip;
                    }
                    _ => i += 1,
                }
            }
            starts
        }

        /// The end of a line's content, excluding its terminator.
        pub(super) fn content_end(s: &str, line: usize) -> u32 {
            let starts = line_starts(s);
            match starts.get(line + 1) {
                Some(&next) => {
                    let bytes = s.as_bytes();
                    let mut end = next - 1;
                    if bytes.get(end as usize) == Some(&b'\n')
                        && end > starts[line]
                        && bytes.get(end as usize - 1) == Some(&b'\r')
                    {
                        end -= 1;
                    }
                    end
                }
                None => u32::try_from(s.len()).unwrap(),
            }
        }

        pub(super) fn units(c: char, encoding: PositionEncoding) -> u32 {
            match encoding {
                PositionEncoding::Utf8 => u32::try_from(c.len_utf8()).unwrap(),
                PositionEncoding::Utf16 => u32::try_from(c.len_utf16()).unwrap(),
                PositionEncoding::Utf32 => 1,
            }
        }

        pub(super) fn offset_to_line_col(
            s: &str,
            offset: u32,
            encoding: PositionEncoding,
        ) -> Option<LineCol> {
            if offset as usize > s.len() || !s.is_char_boundary(offset as usize) {
                return None;
            }
            let starts = line_starts(s);
            let line = starts.partition_point(|&start| start <= offset) - 1;
            let end = content_end(s, line);
            if offset > end {
                return None;
            }
            let slice = &s[starts[line] as usize..offset as usize];
            let col = slice.chars().map(|c| units(c, encoding)).sum();
            Some(LineCol {
                line: u32::try_from(line).unwrap(),
                col,
            })
        }

        pub(super) fn line_col_to_offset(
            s: &str,
            pos: LineCol,
            encoding: PositionEncoding,
        ) -> Option<u32> {
            let starts = line_starts(s);
            let start = *starts.get(pos.line as usize)?;
            let end = content_end(s, pos.line as usize);
            let line_text = &s[start as usize..end as usize];

            let mut units_seen = 0u32;
            for (byte, c) in line_text.char_indices() {
                if units_seen == pos.col {
                    return Some(start + u32::try_from(byte).unwrap());
                }
                units_seen += units(c, encoding);
                if units_seen > pos.col {
                    // The column fell inside this character.
                    return None;
                }
            }
            (units_seen == pos.col).then_some(end)
        }
    }

    #[test]
    fn an_empty_document_has_one_line() {
        let document = text("");
        let index = document.line_index();
        assert_eq!(index.line_count(), 1);
        assert_eq!(index.line_range(0), Some(range(0, 0)));
        assert_eq!(index.line_range(1), None);
    }

    #[test]
    fn a_trailing_terminator_produces_an_empty_final_line() {
        let document = text("c d\n");
        let index = document.line_index();
        assert_eq!(index.line_count(), 2);
        assert_eq!(index.line_range(0), Some(range(0, 3)));
        assert_eq!(index.line_range(1), Some(range(4, 4)));
        assert_eq!(index.line_range_with_terminator(0), Some(range(0, 4)));
    }

    #[test]
    fn line_endings_are_detected_and_never_rewritten() {
        assert_eq!(text("a\nb\nc").line_ending(), LineEnding::Lf);
        assert_eq!(text("a\r\nb\r\nc").line_ending(), LineEnding::CrLf);
        assert_eq!(text("a\rb\rc").line_ending(), LineEnding::Cr);
        // No terminator at all: the documented default.
        assert_eq!(text("a").line_ending(), LineEnding::Lf);
        // Mixed, with CRLF in the majority.
        let mixed = text("a\r\nb\r\nc\nd");
        assert_eq!(mixed.line_ending(), LineEnding::CrLf);
        assert!(mixed.line_index().has_mixed_line_endings());
        assert!(!text("a\nb").line_index().has_mixed_line_endings());
    }

    #[test]
    fn a_crlf_document_keeps_its_endings_through_an_edit() {
        let before = text("c d e\r\nf g a\r\n");
        let edits = TextEdits::single(TextEdit::new(range(2, 3), "dis"));
        let (after, _) = before.apply(&edits).unwrap();
        assert_eq!(after.to_string(), "c dis e\r\nf g a\r\n");
        assert_eq!(after.line_ending(), LineEnding::CrLf);
        assert_eq!(after.line_index().line_count(), 3);
    }

    #[test]
    fn the_offset_between_cr_and_lf_is_not_a_position() {
        let document = text("ab\r\ncd");
        let index = document.line_index();
        // At the `\r`: the end of line 0.
        assert_eq!(
            index.offset_to_line_col(TextSize::new(2), PositionEncoding::Utf8),
            Some(LineCol::new(0, 2))
        );
        // At the `\n`: inside the terminator.
        assert_eq!(
            index.offset_to_line_col(TextSize::new(3), PositionEncoding::Utf8),
            None
        );
        // The start of line 1.
        assert_eq!(
            index.offset_to_line_col(TextSize::new(4), PositionEncoding::Utf8),
            Some(LineCol::new(1, 0))
        );
    }

    #[test]
    fn an_offset_inside_a_character_is_rejected_in_every_encoding() {
        let document = text("\u{1d11e}");
        let index = document.line_index();
        for encoding in [
            PositionEncoding::Utf8,
            PositionEncoding::Utf16,
            PositionEncoding::Utf32,
        ] {
            for offset in 1..4 {
                assert_eq!(
                    index.offset_to_line_col(TextSize::new(offset), encoding),
                    None,
                    "offset {offset} is inside the clef, in {encoding}"
                );
            }
            assert!(index
                .offset_to_line_col(TextSize::new(4), encoding)
                .is_some());
        }
    }

    #[test]
    fn astral_plane_characters_count_as_two_utf16_units() {
        // Two treble clefs, then an `x`.
        let document = text("\u{1d11e}\u{1d11e}x");
        let index = document.line_index();
        let at_x = TextSize::new(8);
        assert_eq!(
            index.offset_to_line_col(at_x, PositionEncoding::Utf8),
            Some(LineCol::new(0, 8))
        );
        assert_eq!(
            index.offset_to_line_col(at_x, PositionEncoding::Utf16),
            Some(LineCol::new(0, 4))
        );
        assert_eq!(
            index.offset_to_line_col(at_x, PositionEncoding::Utf32),
            Some(LineCol::new(0, 2))
        );

        assert_eq!(
            index.line_col_to_offset(LineCol::new(0, 4), PositionEncoding::Utf16),
            Some(at_x)
        );
        // Inside a surrogate pair.
        assert_eq!(
            index.line_col_to_offset(LineCol::new(0, 3), PositionEncoding::Utf16),
            None
        );
    }

    #[test]
    fn a_column_past_the_end_of_a_line_does_not_exist() {
        let document = text("ab\ncd");
        let index = document.line_index();
        assert_eq!(
            index.line_col_to_offset(LineCol::new(0, 2), PositionEncoding::Utf8),
            Some(TextSize::new(2))
        );
        assert_eq!(
            index.line_col_to_offset(LineCol::new(0, 3), PositionEncoding::Utf8),
            None
        );
        assert_eq!(
            index.line_col_to_offset(LineCol::new(9, 0), PositionEncoding::Utf8),
            None
        );
    }

    #[test]
    fn conversions_agree_with_the_reference_on_a_hand_written_corpus() {
        let corpus = [
            "",
            "a",
            "\n",
            "\r\n",
            "\r",
            "a\r\nb\nc\rd",
            "cänon\nlibertà",
            "\u{1d11e}",
            "x\u{1d11e}y\n\u{1d11e}",
            "\u{feff}mark",
            "ré\u{301}sumé\r\n\u{1d11e}\u{1d11e}\n",
            "𝄞𝄢𝄡\n♭♮♯\né\r\n",
        ];

        for source in corpus {
            let document = text(source);
            // `from_str` strips a byte order mark, so the reference must see the same content.
            let content = source.strip_prefix(Text::BOM).unwrap_or(source);
            let index = document.line_index();

            for encoding in [
                PositionEncoding::Utf8,
                PositionEncoding::Utf16,
                PositionEncoding::Utf32,
            ] {
                for offset in 0..=u32::try_from(content.len()).unwrap() {
                    let ours = index.offset_to_line_col(TextSize::new(offset), encoding);
                    let theirs = reference::offset_to_line_col(content, offset, encoding);
                    assert_eq!(ours, theirs, "offset {offset} of {content:?} in {encoding}");

                    if let Some(pos) = ours {
                        assert_eq!(
                            index.line_col_to_offset(pos, encoding),
                            Some(TextSize::new(offset)),
                            "round trip of offset {offset} of {content:?} in {encoding}"
                        );
                    }
                }

                for line in 0..index.line_count() {
                    for col in 0..40 {
                        let pos = LineCol::new(line, col);
                        assert_eq!(
                            index
                                .line_col_to_offset(pos, encoding)
                                .map(TextSize::to_u32),
                            reference::line_col_to_offset(content, pos, encoding),
                            "{pos:?} of {content:?} in {encoding}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_byte_order_mark_is_removed_from_the_content_and_reported() {
        let document = text("\u{feff}c d e");
        assert!(document.has_bom());
        assert_eq!(document.bom_len(), TextSize::new(3));
        assert_eq!(document.to_string(), "c d e");
        assert_eq!(document.len(), TextSize::new(5));

        let plain = text("c d e");
        assert!(!plain.has_bom());
        assert_eq!(plain.bom_len(), TextSize::ZERO);
        // A mark in the middle is content, not a mark.
        let interior = text("c\u{feff}d");
        assert!(!interior.has_bom());
        assert_eq!(interior.len(), TextSize::new(5));
    }

    #[test]
    fn invalid_utf8_names_the_file_and_the_offset() {
        let bytes = b"c d e \xff g";
        let error = Text::from_bytes(bytes, Utf8Path::new("/scores/latin1.ly")).unwrap_err();
        match error {
            CoreError::InvalidUtf8 {
                path, valid_up_to, ..
            } => {
                assert_eq!(path.as_str(), "/scores/latin1.ly");
                assert_eq!(valid_up_to, 6);
            }
            other => panic!("expected InvalidUtf8, got {other:?}"),
        }
    }

    #[test]
    fn from_bytes_handles_a_byte_order_mark() {
        let document =
            Text::from_bytes("\u{feff}c".as_bytes(), Utf8Path::new("/scores/bom.ly")).unwrap();
        assert!(document.has_bom());
        assert_eq!(document.to_string(), "c");
    }

    #[test]
    fn overlapping_edits_are_rejected_and_both_are_named() {
        let error = TextEdits::new(vec![
            TextEdit::new(range(0, 5), "x"),
            TextEdit::new(range(3, 8), "y"),
        ])
        .unwrap_err();
        match error {
            CoreError::OverlappingEdits { first, second } => {
                assert_eq!(first, (0, 5));
                assert_eq!(second, (3, 8));
            }
            other => panic!("expected OverlappingEdits, got {other:?}"),
        }
    }

    #[test]
    fn abutting_edits_are_allowed_and_ordered() {
        let edits = TextEdits::new(vec![
            TextEdit::new(range(3, 5), "second"),
            TextEdit::new(range(0, 3), "first"),
        ])
        .unwrap();
        assert_eq!(edits.as_slice()[0].new_text, "first");
        assert_eq!(edits.as_slice()[1].new_text, "second");

        let document = text("abcde");
        let (after, _) = document.apply(&edits).unwrap();
        assert_eq!(after.to_string(), "firstsecond");
    }

    #[test]
    fn two_insertions_at_one_point_keep_the_order_supplied() {
        let edits = TextEdits::new(vec![
            TextEdit::insertion(TextSize::new(1), "one"),
            TextEdit::insertion(TextSize::new(1), "two"),
        ])
        .unwrap();
        let (after, _) = text("ab").apply(&edits).unwrap();
        assert_eq!(after.to_string(), "aonetwob");
    }

    #[test]
    fn an_edit_out_of_bounds_is_rejected() {
        let error = text("abc").apply(&TextEdits::single(TextEdit::new(range(2, 9), "x")));
        assert!(matches!(
            error,
            Err(CoreError::EditOutOfBounds {
                range: (2, 9),
                len: 3
            })
        ));
    }

    #[test]
    fn an_edit_inside_a_character_is_rejected() {
        let document = text("\u{1d11e}");
        let error = document.apply(&TextEdits::single(TextEdit::new(range(1, 2), "x")));
        assert!(matches!(
            error,
            Err(CoreError::NotOnCharBoundary { offset: 1 })
        ));
    }

    #[test]
    fn the_offset_map_follows_its_documented_rule() {
        // "abcdef" -> replace 1..3 with "XYZ" (+1), delete 4..5 (-1)
        let document = text("abcdef");
        let edits = TextEdits::new(vec![
            TextEdit::new(range(1, 3), "XYZ"),
            TextEdit::deletion(range(4, 5)),
        ])
        .unwrap();
        let (after, map) = document.apply(&edits).unwrap();
        assert_eq!(after.to_string(), "aXYZdf");

        // Before everything.
        assert_eq!(map.map(TextSize::new(0)), TextSize::new(0));
        // At the start of a replacement: still the start.
        assert_eq!(map.map(TextSize::new(1)), TextSize::new(1));
        // Inside the replacement: the start of the replacement.
        assert_eq!(map.map(TextSize::new(2)), TextSize::new(1));
        // At its end: past the replacement.
        assert_eq!(map.map(TextSize::new(3)), TextSize::new(4));
        // Between the two edits.
        assert_eq!(map.map(TextSize::new(4)), TextSize::new(5));
        // At the end of the deletion.
        assert_eq!(map.map(TextSize::new(5)), TextSize::new(5));
        assert_eq!(map.map(TextSize::new(6)), TextSize::new(6));
    }

    #[test]
    fn an_offset_at_an_insertion_point_maps_past_the_insertion() {
        let document = text("ab");
        let edits = TextEdits::single(TextEdit::insertion(TextSize::new(1), "XX"));
        let (after, map) = document.apply(&edits).unwrap();
        assert_eq!(after.to_string(), "aXXb");
        assert_eq!(map.map(TextSize::new(0)), TextSize::new(0));
        assert_eq!(map.map(TextSize::new(1)), TextSize::new(3));
        assert_eq!(map.map(TextSize::new(2)), TextSize::new(4));
    }

    #[test]
    fn map_range_never_inverts() {
        let document = text("abcdef");
        let edits = TextEdits::single(TextEdit::new(range(1, 5), ""));
        let (_, map) = document.apply(&edits).unwrap();
        let collapsed = map.map_range(range(2, 4));
        assert!(collapsed.is_empty());
        assert_eq!(collapsed.start(), TextSize::new(1));
    }

    #[test]
    fn the_identity_map_changes_nothing() {
        let map = OffsetMap::identity();
        assert!(map.is_identity());
        assert_eq!(map.map(TextSize::new(17)), TextSize::new(17));
    }

    #[test]
    fn an_empty_edit_set_is_the_identity() {
        let document = text("c d e");
        let (after, map) = document.apply(&TextEdits::empty()).unwrap();
        assert_eq!(after, document);
        assert!(map.is_identity());
    }

    #[test]
    fn slice_and_line_extract_content() {
        let document = text("c d\nè f\n");
        assert_eq!(document.slice(range(0, 3)), Some("c d".to_owned()));
        assert_eq!(document.line(1), Some("è f".to_owned()));
        assert_eq!(document.line(2), Some(String::new()));
        assert_eq!(document.line(3), None);
        // Not a character boundary.
        assert_eq!(document.slice(range(4, 5)), None);
    }

    #[test]
    fn debug_does_not_print_the_content() {
        let rendered = format!("{:?}", text("secret motif c d e"));
        assert!(
            !rendered.contains("secret"),
            "Debug leaked the content: {rendered}"
        );
        assert!(rendered.contains("len"));
    }

    #[test]
    fn a_clone_is_equal_and_shares_nothing_observable() {
        let document = text("c d e");
        let clone = document.clone();
        assert_eq!(document, clone);
        let (edited, _) = document
            .apply(&TextEdits::single(TextEdit::new(range(0, 1), "d")))
            .unwrap();
        assert_eq!(clone.to_string(), "c d e");
        assert_eq!(edited.to_string(), "d d e");
    }

    #[test]
    fn line_cols_to_range_reports_absence_and_inversion_differently() {
        let document = text("abcdef");
        let index = document.line_index();
        assert_eq!(
            index
                .line_cols_to_range(
                    LineCol::new(0, 1),
                    LineCol::new(0, 4),
                    PositionEncoding::Utf8
                )
                .unwrap(),
            Some(range(1, 4))
        );
        // A position that does not exist: not an error.
        assert_eq!(
            index
                .line_cols_to_range(
                    LineCol::new(0, 1),
                    LineCol::new(9, 0),
                    PositionEncoding::Utf8
                )
                .unwrap(),
            None
        );
        // An inverted range: a caller defect.
        assert!(index
            .line_cols_to_range(
                LineCol::new(0, 4),
                LineCol::new(0, 1),
                PositionEncoding::Utf8
            )
            .is_err());
    }

    #[test]
    fn range_to_line_cols_is_the_lsp_shape() {
        let document = text("cänon\nlibertà");
        let index = document.line_index();
        let (start, end) = index
            .range_to_line_cols(range(0, 6), PositionEncoding::Utf16)
            .unwrap();
        assert_eq!(start, LineCol::new(0, 0));
        assert_eq!(end, LineCol::new(0, 5));
    }

    #[test]
    fn line_ending_lengths_are_right() {
        assert_eq!(LineEnding::Lf.len(), TextSize::new(1));
        assert_eq!(LineEnding::CrLf.len(), TextSize::new(2));
        assert_eq!(LineEnding::Cr.len(), TextSize::new(1));
        assert_eq!(LineEnding::CrLf.as_str(), "\r\n");
        assert_eq!(LineEnding::CrLf.to_string(), "CRLF");
    }

    #[test]
    fn encoding_names_match_the_lsp_capability() {
        assert_eq!(PositionEncoding::Utf8.lsp_name(), "utf-8");
        assert_eq!(PositionEncoding::Utf16.to_string(), "utf-16");
        assert_eq!(PositionEncoding::Utf32.lsp_name(), "utf-32");
    }

    #[test]
    fn a_large_document_is_indexed_correctly_across_rope_chunks() {
        // Well over one rope chunk, with non-ASCII characters and every line ending, so that the
        // chunk-straddling paths in the scanner are exercised.
        let mut source = String::new();
        for i in 0..4_000 {
            source.push_str("c d e f g a b \u{e9} \u{1d11e}");
            source.push_str(if i % 3 == 0 { "\r\n" } else { "\n" });
        }
        let document = text(&source);
        let index = document.line_index();
        assert_eq!(index.line_count(), 4_001);

        for line in [0u32, 1, 2, 3, 2_000, 3_999] {
            let start = index.line_start(line).unwrap();
            assert_eq!(
                index.offset_to_line_col(start, PositionEncoding::Utf16),
                Some(LineCol::new(line, 0))
            );
            let content = index.line_range(line).unwrap();
            let at_end = index
                .offset_to_line_col(content.end(), PositionEncoding::Utf16)
                .unwrap();
            assert_eq!(at_end.line, line);
            assert_eq!(
                index.line_col_to_offset(at_end, PositionEncoding::Utf16),
                Some(content.end())
            );
        }
    }

    #[cfg(feature = "serde")]
    #[test]
    fn text_edits_cannot_be_deserialised_into_an_overlapping_set() {
        let good: TextEdits = serde_json::from_str(
            r#"[{"range":{"start":0,"end":1},"new_text":"x"},{"range":{"start":2,"end":3},"new_text":"y"}]"#,
        )
        .unwrap();
        assert_eq!(good.len(), 2);

        assert!(serde_json::from_str::<TextEdits>(
            r#"[{"range":{"start":0,"end":4},"new_text":"x"},{"range":{"start":2,"end":3},"new_text":"y"}]"#
        )
        .is_err());
    }

    #[test]
    fn converting_line_endings_rewrites_every_terminator_and_leaves_content_alone() {
        let doc = text("c d e\nf g a\nh i j");
        let converted = convert_line_endings(&doc, LineEnding::CrLf).unwrap();
        assert_eq!(converted.to_string(), "c d e\r\nf g a\r\nh i j");
        assert_eq!(converted.line_ending(), LineEnding::CrLf);
        // The final line has no terminator to convert, and gains none.
        assert!(!converted.to_string().ends_with("\r\n\r\n"));
    }

    #[test]
    fn converting_to_the_already_dominant_ending_is_a_no_op() {
        let doc = text("a\nb\nc\n");
        let converted = convert_line_endings(&doc, LineEnding::Lf).unwrap();
        assert_eq!(converted, doc);
    }

    #[test]
    fn converting_mixed_line_endings_normalises_every_line() {
        let doc = text("a\nb\r\nc\rd");
        let converted = convert_line_endings(&doc, LineEnding::Lf).unwrap();
        assert_eq!(converted.to_string(), "a\nb\nc\nd");
        assert!(!converted.line_index().has_mixed_line_endings());
    }

    #[test]
    fn converting_line_endings_preserves_a_byte_order_mark() {
        let doc = text("\u{feff}a\nb\n");
        assert!(doc.has_bom());
        let converted = convert_line_endings(&doc, LineEnding::CrLf).unwrap();
        assert!(converted.has_bom());
        assert_eq!(converted.to_string(), "a\r\nb\r\n");
    }
}
