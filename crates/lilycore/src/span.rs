// SPDX-License-Identifier: MIT OR Apache-2.0

//! Source positions: byte offsets, byte ranges, and ranges that know which file they are in.
//!
//! **Owns**: [`TextSize`], [`TextRange`] and [`Span`].
//!
//! **Does not own**: line and column numbers, and the conversions to them. Those need a
//! [`LineIndex`](crate::text::LineIndex), which is derived from a particular document, and they
//! live in [`crate::text`] so that a conversion cannot be performed without naming both the index
//! and the encoding.
//!
//! # Everything here is a byte offset
//!
//! Offsets in this crate are **UTF-8 byte offsets from the start of a document**, and nothing else.
//! LSP clients speak UTF-16 code units, Monaco speaks UTF-16, and LilyPond reports byte offsets;
//! all three are converted at the boundary, once, by [`crate::text`]. See
//! [`docs/POSITION-ENCODING.md`][enc].
//!
//! [enc]: https://github.com/LilyForge/LilyForge/blob/main/docs/POSITION-ENCODING.md
//!
//! # Why `u32` and not `usize`
//!
//! A [`Span`] is carried by every node of the parser's trees and by every diagnostic. Halving its
//! size halves the memory the syntax tree of a 200-page score occupies. The cost is a 4 GiB ceiling
//! on a single file, reported as
//! [`CoreError::TextTooLarge`] rather than truncated.
//!
//! # Why the arithmetic is checked and the operators are absent
//!
//! `TextSize` implements neither `Add` nor `Sub`. Both would panic on overflow in a debug build and
//! wrap in a release build, and neither behaviour is acceptable in a crate whose contract is that
//! no input causes a panic ([`docs/CONVENTIONS.md`][conv] §1.4). Use
//! [`checked_add`](TextSize::checked_add) and decide what the failure means, or
//! [`saturating_sub`](TextSize::saturating_sub) where clamping is genuinely right.
//!
//! [conv]: https://github.com/LilyForge/LilyForge/blob/main/docs/CONVENTIONS.md

use std::fmt;

use crate::error::{CoreError, Result};
use crate::id::FileId;

/// A byte offset into a document, or the length of one.
///
/// # Invariants
///
/// - The value is a count of UTF-8 bytes. It is never a character count, a code-unit count or a
///   column.
/// - An offset produced by this crate always lies on a character boundary. An offset supplied to
///   this crate is checked, and one that does not is reported as
///   [`CoreError::NotOnCharBoundary`] or as `None`.
///
/// # Panics
///
/// None. There is no operation on `TextSize` that can panic; the fallible ones return `Option` or
/// [`Result`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[repr(transparent)]
pub struct TextSize(u32);

impl TextSize {
    /// The zero offset: the start of a document.
    pub const ZERO: Self = Self(0);

    /// The largest representable offset, and so the largest supported document length.
    pub const MAX: Self = Self(u32::MAX);

    /// An offset from a `u32`.
    #[must_use]
    pub const fn new(raw: u32) -> Self {
        Self(raw)
    }

    /// An offset from a `usize`, or `None` if it exceeds [`TextSize::MAX`].
    #[must_use]
    pub const fn from_usize(raw: usize) -> Option<Self> {
        if raw > u32::MAX as usize {
            None
        } else {
            #[allow(
                clippy::cast_possible_truncation,
                reason = "the branch above establishes that the value fits"
            )]
            Some(Self(raw as u32))
        }
    }

    /// The offset as a `u32`.
    #[must_use]
    pub const fn to_u32(self) -> u32 {
        self.0
    }

    /// The offset as a `usize`.
    ///
    /// Always exact: `u32` fits in `usize` on every platform LilyForge supports, all of which are
    /// 32-bit or wider.
    #[must_use]
    pub const fn to_usize(self) -> usize {
        self.0 as usize
    }

    /// Add `other`, or `None` on overflow.
    #[must_use]
    pub const fn checked_add(self, other: Self) -> Option<Self> {
        match self.0.checked_add(other.0) {
            Some(sum) => Some(Self(sum)),
            None => None,
        }
    }

    /// Subtract `other`, or `None` if the result would be negative.
    #[must_use]
    pub const fn checked_sub(self, other: Self) -> Option<Self> {
        match self.0.checked_sub(other.0) {
            Some(difference) => Some(Self(difference)),
            None => None,
        }
    }

    /// Add `other`, clamping at [`TextSize::MAX`].
    #[must_use]
    pub const fn saturating_add(self, other: Self) -> Self {
        Self(self.0.saturating_add(other.0))
    }

    /// Subtract `other`, clamping at [`TextSize::ZERO`].
    #[must_use]
    pub const fn saturating_sub(self, other: Self) -> Self {
        Self(self.0.saturating_sub(other.0))
    }
}

impl From<u32> for TextSize {
    fn from(raw: u32) -> Self {
        Self(raw)
    }
}

impl TryFrom<usize> for TextSize {
    type Error = CoreError;

    /// # Errors
    ///
    /// [`CoreError::TextTooLarge`] if `raw` exceeds [`TextSize::MAX`].
    fn try_from(raw: usize) -> Result<Self> {
        Self::from_usize(raw).ok_or(CoreError::TextTooLarge {
            path: None,
            len: raw,
            max: u32::MAX,
        })
    }
}

impl fmt::Display for TextSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// A half-open range of byte offsets: `start..end`.
///
/// # Invariants
///
/// - `start <= end`, enforced at construction. There is no way to build an inverted range, and no
///   consumer needs to check for one.
/// - The range is half-open. `end` is one past the last byte, so an empty range and a
///   one-byte range are distinguishable, which is what makes insertions expressible as edits.
///
/// # Panics
///
/// None.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "RawTextRange"))]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct TextRange {
    start: TextSize,
    end: TextSize,
}

/// The wire form of a [`TextRange`], so that deserialisation cannot bypass the `start <= end`
/// invariant.
#[cfg(feature = "serde")]
#[derive(Debug, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
struct RawTextRange {
    start: TextSize,
    end: TextSize,
}

#[cfg(feature = "serde")]
impl TryFrom<RawTextRange> for TextRange {
    type Error = CoreError;

    fn try_from(raw: RawTextRange) -> Result<Self> {
        Self::new(raw.start, raw.end)
    }
}

impl TextRange {
    /// The range `start..end`.
    ///
    /// # Errors
    ///
    /// [`CoreError::InvalidRange`] if `end` precedes `start`. An inverted range is a bug in the
    /// caller, but it arrives from deserialised input and from arithmetic on user-supplied
    /// positions, so it is rejected rather than asserted.
    pub fn new(start: TextSize, end: TextSize) -> Result<Self> {
        if start > end {
            return Err(CoreError::InvalidRange {
                start: start.to_u32(),
                end: end.to_u32(),
            });
        }
        Ok(Self { start, end })
    }

    /// The empty range at `offset`, which is where an insertion goes.
    #[must_use]
    pub const fn empty(offset: TextSize) -> Self {
        Self {
            start: offset,
            end: offset,
        }
    }

    /// The range of `len` bytes beginning at `start`.
    ///
    /// # Errors
    ///
    /// [`CoreError::InvalidRange`] if `start + len` overflows [`TextSize::MAX`]. The reported end is
    /// the saturated one, because the true end is unrepresentable.
    pub fn at(start: TextSize, len: TextSize) -> Result<Self> {
        let end = start.checked_add(len).ok_or(CoreError::InvalidRange {
            start: start.to_u32(),
            end: u32::MAX,
        })?;
        Ok(Self { start, end })
    }

    /// The first byte in the range.
    #[must_use]
    pub const fn start(self) -> TextSize {
        self.start
    }

    /// One past the last byte in the range.
    #[must_use]
    pub const fn end(self) -> TextSize {
        self.end
    }

    /// The range's length in bytes.
    #[must_use]
    pub const fn len(self) -> TextSize {
        // Cannot underflow: `start <= end` is an invariant.
        TextSize(self.end.0 - self.start.0)
    }

    /// Whether the range is empty, that is, whether it denotes a position rather than a span of
    /// text.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.start.0 == self.end.0
    }

    /// Whether `offset` is one of the bytes in the range.
    ///
    /// An empty range contains nothing, including the offset it sits at. Use
    /// [`contains_inclusive`](Self::contains_inclusive) for the "is the cursor in this node"
    /// question, where the position one past the end counts.
    #[must_use]
    pub const fn contains(self, offset: TextSize) -> bool {
        self.start.0 <= offset.0 && offset.0 < self.end.0
    }

    /// Whether `offset` is in the range or exactly at its end.
    #[must_use]
    pub const fn contains_inclusive(self, offset: TextSize) -> bool {
        self.start.0 <= offset.0 && offset.0 <= self.end.0
    }

    /// Whether `other` lies entirely within this range.
    ///
    /// An empty range is contained wherever it is
    /// [inclusively contained](Self::contains_inclusive).
    #[must_use]
    pub const fn contains_range(self, other: Self) -> bool {
        self.start.0 <= other.start.0 && other.end.0 <= self.end.0
    }

    /// Whether the two ranges share at least one byte.
    ///
    /// Empty ranges intersect nothing, and two ranges that merely touch — `0..3` and `3..5` — do
    /// not intersect. This is the notion [`TextEdits`](crate::text::TextEdits) rejects: two edits
    /// may abut, but may not overlap.
    #[must_use]
    pub const fn intersects(self, other: Self) -> bool {
        let latest_start = if self.start.0 > other.start.0 {
            self.start.0
        } else {
            other.start.0
        };
        let earliest_end = if self.end.0 < other.end.0 {
            self.end.0
        } else {
            other.end.0
        };
        latest_start < earliest_end
    }

    /// The smallest range containing both.
    #[must_use]
    pub const fn cover(self, other: Self) -> Self {
        Self {
            start: TextSize(if self.start.0 < other.start.0 {
                self.start.0
            } else {
                other.start.0
            }),
            end: TextSize(if self.end.0 > other.end.0 {
                self.end.0
            } else {
                other.end.0
            }),
        }
    }
}

impl fmt::Display for TextRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}..{}", self.start.0, self.end.0)
    }
}

impl From<TextRange> for std::ops::Range<usize> {
    fn from(range: TextRange) -> Self {
        range.start.to_usize()..range.end.to_usize()
    }
}

/// A range of bytes in a named file: the position type that crosses `\include` boundaries.
///
/// A diagnostic raised while analysing an included file carries the [`FileId`] of *that* file, not
/// of the entry point, and not an offset into a conceptually concatenated
/// [compilation unit][glossary]. That is the whole reason this type pairs a file with a range
/// rather than the parser carrying a bare [`TextRange`] and hoping the caller remembers which
/// document it came from.
///
/// [glossary]: https://github.com/LilyForge/LilyForge/blob/main/docs/GLOSSARY.md
///
/// # Invariants
///
/// - The [`FileId`] is meaningful only within the [`Vfs`](crate::vfs::Vfs) that issued it; see
///   [`FileId`]'s own invariants.
/// - The range's invariants hold: `start <= end`.
/// - A `Span` is a value. It holds no reference into a document and survives that document being
///   edited — after which it may of course denote different text, which is why a
///   [`Diagnostic`](crate::diagnostic::Diagnostic) also carries the document version it was
///   computed against wherever that matters.
///
/// # Panics
///
/// None.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Span {
    /// The file the range is in.
    pub file: FileId,
    /// The byte range within that file.
    pub range: TextRange,
}

impl Span {
    /// A span from a file and a range.
    #[must_use]
    pub const fn new(file: FileId, range: TextRange) -> Self {
        Self { file, range }
    }

    /// The empty span at `offset` in `file`, which is where an insertion goes.
    #[must_use]
    pub const fn empty(file: FileId, offset: TextSize) -> Self {
        Self {
            file,
            range: TextRange::empty(offset),
        }
    }

    /// The smallest span covering both, or `None` if they are in different files.
    ///
    /// Returning `None` rather than picking one file is deliberate: two positions in different files
    /// have no common range, and a type that pretended otherwise would produce diagnostics
    /// attributed to the wrong file — the exact failure this type exists to prevent.
    #[must_use]
    pub fn cover(self, other: Self) -> Option<Self> {
        (self.file == other.file).then(|| Self {
            file: self.file,
            range: self.range.cover(other.range),
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn size(raw: u32) -> TextSize {
        TextSize::new(raw)
    }

    fn range(start: u32, end: u32) -> TextRange {
        TextRange::new(size(start), size(end)).unwrap()
    }

    #[test]
    fn arithmetic_is_checked_in_both_directions() {
        assert_eq!(size(3).checked_add(size(4)), Some(size(7)));
        assert_eq!(TextSize::MAX.checked_add(size(1)), None);
        assert_eq!(size(4).checked_sub(size(3)), Some(size(1)));
        assert_eq!(size(3).checked_sub(size(4)), None);
        assert_eq!(TextSize::MAX.saturating_add(size(9)), TextSize::MAX);
        assert_eq!(size(3).saturating_sub(size(4)), TextSize::ZERO);
    }

    #[test]
    fn from_usize_rejects_what_does_not_fit() {
        assert_eq!(TextSize::from_usize(0), Some(TextSize::ZERO));
        assert_eq!(TextSize::from_usize(u32::MAX as usize), Some(TextSize::MAX));
        assert_eq!(TextSize::from_usize(u32::MAX as usize + 1), None);
        let error = TextSize::try_from(u32::MAX as usize + 1).unwrap_err();
        assert!(matches!(error, CoreError::TextTooLarge { .. }));
    }

    #[test]
    fn an_inverted_range_is_rejected_at_construction() {
        let error = TextRange::new(size(9), size(4)).unwrap_err();
        match error {
            CoreError::InvalidRange { start, end } => {
                assert_eq!((start, end), (9, 4));
            }
            other => panic!("expected InvalidRange, got {other:?}"),
        }
    }

    #[test]
    fn at_reports_an_overflowing_length() {
        assert_eq!(TextRange::at(size(2), size(3)).unwrap(), range(2, 5));
        assert!(TextRange::at(TextSize::MAX, size(1)).is_err());
    }

    #[test]
    fn containment_distinguishes_the_end_from_the_interior() {
        let r = range(2, 5);
        assert!(!r.contains(size(1)));
        assert!(r.contains(size(2)));
        assert!(r.contains(size(4)));
        assert!(!r.contains(size(5)));
        assert!(r.contains_inclusive(size(5)));

        let empty = TextRange::empty(size(3));
        assert!(!empty.contains(size(3)));
        assert!(empty.contains_inclusive(size(3)));
        assert!(empty.is_empty());
        assert_eq!(empty.len(), TextSize::ZERO);
    }

    #[test]
    fn abutting_ranges_do_not_intersect_but_overlapping_ones_do() {
        assert!(!range(0, 3).intersects(range(3, 5)));
        assert!(range(0, 4).intersects(range(3, 5)));
        assert!(!TextRange::empty(size(3)).intersects(range(0, 6)));
        assert!(range(0, 6).contains_range(range(2, 4)));
        assert!(!range(0, 6).contains_range(range(2, 7)));
    }

    #[test]
    fn cover_takes_the_outer_bounds() {
        assert_eq!(range(2, 4).cover(range(8, 9)), range(2, 9));
        assert_eq!(range(8, 9).cover(range(2, 4)), range(2, 9));
    }

    #[test]
    fn spans_only_cover_within_one_file() {
        let a = Span::new(FileId::from_raw(0), range(2, 4));
        let b = Span::new(FileId::from_raw(0), range(8, 9));
        let elsewhere = Span::new(FileId::from_raw(1), range(0, 1));

        assert_eq!(
            a.cover(b),
            Some(Span::new(FileId::from_raw(0), range(2, 9)))
        );
        assert_eq!(a.cover(elsewhere), None);
    }

    #[test]
    fn display_is_the_conventional_range_form() {
        assert_eq!(range(2, 9).to_string(), "2..9");
        assert_eq!(size(7).to_string(), "7");
    }

    #[cfg(feature = "serde")]
    #[test]
    fn deserialising_cannot_bypass_the_range_invariant() {
        let good: TextRange = serde_json::from_str(r#"{"start":2,"end":5}"#).unwrap();
        assert_eq!(good, range(2, 5));
        assert!(serde_json::from_str::<TextRange>(r#"{"start":5,"end":2}"#).is_err());
    }
}
