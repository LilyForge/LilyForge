// SPDX-License-Identifier: MIT OR Apache-2.0

//! A document rewrite that remembers where every byte of the result came from.
//!
//! A transformation edits in stages — structure first (insert `\relative c'`, move a definition),
//! then the octave marks and durations that the new structure needs — and each later stage works
//! on the text the earlier one produced. To say what an octave mark in the *draft* must be, the
//! later stage has to know which *original* note it belongs to; and to hand the editor edits
//! against the text it actually holds, the stages have to compose back into edits on the
//! original. [`Rewrite`] is both: the result as a sequence of copied and literal segments.

use lilycore::span::{TextRange, TextSize};
use lilycore::text::TextEdit;

/// Where a piece of the rewritten text came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Segment {
    /// A range of an original document, copied verbatim.
    Copy {
        /// The original document.
        doc: usize,
        /// The range copied.
        range: TextRange,
    },
    /// New text. `origin` names the original text it was copied from, when it is a copy that was
    /// then changed only by later stages (a split note repeating its pitch word).
    Literal {
        /// The text.
        text: String,
        /// The original document and offset its first byte corresponds to, if any.
        origin: Option<(usize, TextSize)>,
    },
}

/// One document's rewrite.
#[derive(Debug, Clone)]
pub(crate) struct Rewrite {
    /// The document being rewritten, or `None` for a document the transformation creates.
    pub(crate) doc: Option<usize>,
    pub(crate) segments: Vec<Segment>,
}

impl Rewrite {
    /// The identity rewrite of a document of `len` bytes.
    pub(crate) fn identity(doc: usize, len: TextSize) -> Self {
        Self {
            doc: Some(doc),
            segments: vec![Segment::Copy {
                doc,
                range: TextRange::new(TextSize::from(0), len)
                    .unwrap_or_else(|_| TextRange::empty(TextSize::from(0))),
            }],
        }
    }

    /// A rewrite producing a new document.
    pub(crate) fn created(text: String) -> Self {
        Self {
            doc: None,
            segments: vec![Segment::Literal { text, origin: None }],
        }
    }

    /// The rewritten text, given every original document's text.
    pub(crate) fn render(&self, originals: &[&str]) -> String {
        let mut out = String::new();
        for segment in &self.segments {
            match segment {
                Segment::Copy { doc, range } => {
                    if let Some(text) = originals.get(*doc) {
                        out.push_str(
                            text.get(range.start().to_usize()..range.end().to_usize())
                                .unwrap_or(""),
                        );
                    }
                }
                Segment::Literal { text, .. } => out.push_str(text),
            }
        }
        out
    }

    fn segment_len(segment: &Segment) -> usize {
        match segment {
            Segment::Copy { range, .. } => range.len().to_usize(),
            Segment::Literal { text, .. } => text.len(),
        }
    }

    /// The original document and offset the rewritten byte at `offset` came from.
    pub(crate) fn origin(&self, offset: TextSize) -> Option<(usize, TextSize)> {
        let mut start = 0usize;
        let target = offset.to_usize();
        for segment in &self.segments {
            let len = Self::segment_len(segment);
            if target >= start && target < start + len {
                let delta = u32::try_from(target - start).ok()?;
                return match segment {
                    Segment::Copy { doc, range } => {
                        Some((*doc, range.start().saturating_add(TextSize::from(delta))))
                    }
                    Segment::Literal { origin, .. } => {
                        origin.map(|(doc, at)| (doc, at.saturating_add(TextSize::from(delta))))
                    }
                };
            }
            start += len;
        }
        None
    }

    /// Replace `range` of the *rewritten* text with `text`. Offsets are in the current rewritten
    /// text; the replacement keeps whatever origin its position had, so a later stage can still
    /// tell which original note a changed word belongs to.
    pub(crate) fn replace(&mut self, range: TextRange, text: &str) {
        let (from, to) = (range.start().to_usize(), range.end().to_usize());
        let origin = self.origin(range.start());
        let mut result = Vec::with_capacity(self.segments.len() + 2);
        let mut start = 0usize;
        let mut inserted = false;
        for segment in std::mem::take(&mut self.segments) {
            let len = Self::segment_len(&segment);
            let end = start + len;
            // The part of this segment before `from`.
            if start < from {
                let keep = from.min(end) - start;
                push_prefix(&mut result, &segment, keep);
            }
            // The replacement, once, at the first segment that reaches `from`.
            if !inserted && start <= from && from <= end {
                if !text.is_empty() {
                    result.push(Segment::Literal {
                        text: text.to_owned(),
                        origin,
                    });
                }
                inserted = true;
            }
            // The part of this segment after `to`.
            if end > to {
                let skip = to.max(start) - start;
                push_suffix(&mut result, &segment, skip);
            }
            start = end;
        }
        if !inserted && !text.is_empty() {
            result.push(Segment::Literal {
                text: text.to_owned(),
                origin,
            });
        }
        self.segments = merge_literals(result);
    }

    /// Insert `text` at `offset` of the rewritten text, recording that it is a copy of the original
    /// text at `origin`.
    pub(crate) fn insert_copy(&mut self, offset: TextSize, text: &str, origin: (usize, TextSize)) {
        self.replace(TextRange::empty(offset), text);
        let mut start = 0usize;
        for segment in &mut self.segments {
            let len = Self::segment_len(segment);
            if start == offset.to_usize() {
                if let Segment::Literal {
                    text: literal,
                    origin: slot,
                } = segment
                {
                    if literal == text {
                        *slot = Some(origin);
                        return;
                    }
                }
            }
            start += len;
        }
    }

    /// Edits turning the original document into this rewrite: every copied range that appears in
    /// order is kept, and everything else — including a copy moved earlier or later — becomes
    /// inserted text.
    pub(crate) fn to_edits(&self, originals: &[&str]) -> Vec<TextEdit> {
        let Some(doc) = self.doc else {
            return Vec::new();
        };
        let original_len = originals.get(doc).map_or(0, |text| text.len());
        let mut edits = Vec::new();
        let mut old_pos = 0usize;
        let mut pending = String::new();
        for segment in &self.segments {
            match segment {
                Segment::Copy {
                    doc: from_doc,
                    range,
                } if *from_doc == doc && range.start().to_usize() >= old_pos => {
                    let gap_end = range.start().to_usize();
                    push_edit(&mut edits, old_pos, gap_end, &mut pending);
                    old_pos = range.end().to_usize();
                }
                Segment::Copy {
                    doc: from_doc,
                    range,
                } => {
                    if let Some(text) = originals.get(*from_doc) {
                        pending.push_str(
                            text.get(range.start().to_usize()..range.end().to_usize())
                                .unwrap_or(""),
                        );
                    }
                }
                Segment::Literal { text, .. } => pending.push_str(text),
            }
        }
        push_edit(&mut edits, old_pos, original_len, &mut pending);
        edits
    }
}

fn push_edit(edits: &mut Vec<TextEdit>, from: usize, to: usize, pending: &mut String) {
    if from == to && pending.is_empty() {
        return;
    }
    let (Ok(from), Ok(to)) = (u32::try_from(from), u32::try_from(to)) else {
        return;
    };
    let range = TextRange::new(TextSize::from(from), TextSize::from(to))
        .unwrap_or_else(|_| TextRange::empty(TextSize::from(from)));
    edits.push(TextEdit::new(range, std::mem::take(pending)));
}

fn push_prefix(result: &mut Vec<Segment>, segment: &Segment, keep: usize) {
    if keep == 0 {
        return;
    }
    match segment {
        Segment::Copy { doc, range } => {
            if let Ok(keep) = u32::try_from(keep) {
                if let Ok(prefix) = TextRange::new(
                    range.start(),
                    range.start().saturating_add(TextSize::from(keep)),
                ) {
                    result.push(Segment::Copy {
                        doc: *doc,
                        range: prefix,
                    });
                }
            }
        }
        Segment::Literal { text, origin } => result.push(Segment::Literal {
            text: text.get(..keep).unwrap_or(text).to_owned(),
            origin: *origin,
        }),
    }
}

fn push_suffix(result: &mut Vec<Segment>, segment: &Segment, skip: usize) {
    match segment {
        Segment::Copy { doc, range } => {
            if let Ok(skip) = u32::try_from(skip) {
                if let Ok(suffix) = TextRange::new(
                    range.start().saturating_add(TextSize::from(skip)),
                    range.end(),
                ) {
                    if !suffix.is_empty() {
                        result.push(Segment::Copy {
                            doc: *doc,
                            range: suffix,
                        });
                    }
                }
            }
        }
        Segment::Literal { text, origin } => {
            let rest = text.get(skip..).unwrap_or("");
            if !rest.is_empty() {
                let skipped = u32::try_from(skip).unwrap_or(0);
                result.push(Segment::Literal {
                    text: rest.to_owned(),
                    origin: origin
                        .map(|(doc, at)| (doc, at.saturating_add(TextSize::from(skipped)))),
                });
            }
        }
    }
}

fn merge_literals(segments: Vec<Segment>) -> Vec<Segment> {
    let mut out: Vec<Segment> = Vec::with_capacity(segments.len());
    for segment in segments {
        if let (
            Some(Segment::Copy {
                doc: a,
                range: previous,
            }),
            Segment::Copy { doc: b, range },
        ) = (out.last_mut(), &segment)
        {
            if *a == *b && previous.end() == range.start() {
                if let Ok(joined) = TextRange::new(previous.start(), range.end()) {
                    *previous = joined;
                    continue;
                }
            }
        }
        out.push(segment);
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn range(start: u32, end: u32) -> TextRange {
        TextRange::new(TextSize::from(start), TextSize::from(end)).unwrap()
    }

    fn apply(original: &str, edits: &[TextEdit]) -> String {
        let mut out = original.to_owned();
        for edit in edits.iter().rev() {
            out.replace_range(
                edit.range.start().to_usize()..edit.range.end().to_usize(),
                &edit.new_text,
            );
        }
        out
    }

    #[test]
    fn replacements_compose_and_remember_their_origin() {
        let original = "{ c d e }";
        let mut rewrite = Rewrite::identity(0, TextSize::from(9));
        rewrite.replace(range(0, 0), "\\relative c' ");
        let draft = rewrite.render(&[original]);
        assert_eq!(draft, "\\relative c' { c d e }");
        // `d` in the draft is at 17; it came from 4.
        assert_eq!(
            rewrite.origin(TextSize::from(17)),
            Some((0, TextSize::from(4)))
        );
        rewrite.replace(range(18, 18), "'");
        rewrite.replace(range(15, 16), "es");
        let final_text = rewrite.render(&[original]);
        assert_eq!(final_text, "\\relative c' { es d' e }");
        let edits = rewrite.to_edits(&[original]);
        assert_eq!(apply(original, &edits), final_text);
        assert_eq!(edits.len(), 3, "{edits:?}");
    }

    #[test]
    fn a_moved_range_becomes_an_insertion_and_a_deletion() {
        let original = "x = 1\n{ c d e }\n";
        let mut rewrite = Rewrite {
            doc: Some(0),
            segments: vec![
                Segment::Literal {
                    text: "m = { ".to_owned(),
                    origin: None,
                },
                Segment::Copy {
                    doc: 0,
                    range: range(10, 13),
                },
                Segment::Literal {
                    text: " }\n".to_owned(),
                    origin: None,
                },
                Segment::Copy {
                    doc: 0,
                    range: range(0, 10),
                },
                Segment::Literal {
                    text: "\\m".to_owned(),
                    origin: None,
                },
                Segment::Copy {
                    doc: 0,
                    range: range(13, 16),
                },
            ],
        };
        let expected = "m = { d e }\nx = 1\n{ c \\m }\n";
        assert_eq!(rewrite.render(&[original]), expected);
        assert_eq!(apply(original, &rewrite.to_edits(&[original])), expected);
        assert_eq!(
            rewrite.origin(TextSize::from(6)),
            Some((0, TextSize::from(10)))
        );
        rewrite.replace(range(7, 7), "8");
        assert_eq!(
            rewrite.render(&[original]),
            "m = { d8 e }\nx = 1\n{ c \\m }\n"
        );
    }
}
