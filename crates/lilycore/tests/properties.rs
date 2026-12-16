// SPDX-License-Identifier: MIT OR Apache-2.0

//! Property tests for the invariants `lilycore` claims.
//!
//! These are the tests the rest of the project's trust in position handling rests on. Each one states
//! a property from the invariant lists in [`lilycore::text`] and [`lilycore::vfs`] and checks it
//! against a **naive reference implementation written independently** — directly over `str` and
//! `char`, with no index, no rope and no fast path. An optimised conversion that agrees with a
//! straightforward one on a hundred thousand random Unicode inputs is a conversion one can build a
//! language server on; one that merely passes the examples its author thought of is not.
//!
//! The generators deliberately include, in every string: two-, three- and four-byte characters; every
//! line terminator, including a lone `CR` and a mixture; and **astral-plane characters**, which are two
//! UTF-16 code units and one UTF-32 unit. That last case is where encoding bugs live, so it is not left
//! to chance — [`astral_plane_round_trips_in_every_encoding`] pins it.

// Test code, per `docs/CONVENTIONS.md` §10.2: panicking constructs are how a test reports a failure.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lilycore::span::{TextRange, TextSize};
use lilycore::text::{LineCol, PositionEncoding, Text, TextEdit, TextEdits};
use lilycore::vfs::VfsPath;
use proptest::prelude::*;

/// The three encodings, so that every property is checked in all of them.
const ENCODINGS: [PositionEncoding; 3] = [
    PositionEncoding::Utf8,
    PositionEncoding::Utf16,
    PositionEncoding::Utf32,
];

// ---------------------------------------------------------------------------------------------
// The naive reference implementation
// ---------------------------------------------------------------------------------------------

/// Position conversion written the obvious way: scan the string.
mod reference {
    use super::{LineCol, PositionEncoding};

    /// The byte offset at which each line starts, treating `\n`, `\r\n` and `\r` as terminators.
    pub(super) fn line_starts(text: &str) -> Vec<u32> {
        let mut starts = vec![0_u32];
        let bytes = text.as_bytes();
        let mut index = 0;
        while index < bytes.len() {
            match bytes[index] {
                b'\n' => {
                    starts.push(u32::try_from(index + 1).unwrap());
                    index += 1;
                }
                b'\r' => {
                    let width = if bytes.get(index + 1) == Some(&b'\n') {
                        2
                    } else {
                        1
                    };
                    starts.push(u32::try_from(index + width).unwrap());
                    index += width;
                }
                _ => index += 1,
            }
        }
        starts
    }

    /// The offset at which a line's content ends, excluding its terminator.
    pub(super) fn content_end(text: &str, line: usize) -> u32 {
        let starts = line_starts(text);
        match starts.get(line + 1) {
            Some(&next) => {
                let bytes = text.as_bytes();
                let mut end = next - 1;
                if bytes.get(end as usize) == Some(&b'\n')
                    && end > starts[line]
                    && bytes.get(end as usize - 1) == Some(&b'\r')
                {
                    end -= 1;
                }
                end
            }
            None => u32::try_from(text.len()).unwrap(),
        }
    }

    /// How many code units `c` occupies in `encoding`.
    pub(super) fn units(c: char, encoding: PositionEncoding) -> u32 {
        match encoding {
            PositionEncoding::Utf8 => u32::try_from(c.len_utf8()).unwrap(),
            PositionEncoding::Utf16 => u32::try_from(c.len_utf16()).unwrap(),
            PositionEncoding::Utf32 => 1,
        }
    }

    /// Whether `offset` is a position: a character boundary that is not inside a line terminator.
    pub(super) fn is_valid_offset(text: &str, offset: u32) -> bool {
        if offset as usize > text.len() || !text.is_char_boundary(offset as usize) {
            return false;
        }
        let starts = line_starts(text);
        let line = starts.partition_point(|&start| start <= offset) - 1;
        offset <= content_end(text, line)
    }

    pub(super) fn offset_to_line_col(
        text: &str,
        offset: u32,
        encoding: PositionEncoding,
    ) -> Option<LineCol> {
        if !is_valid_offset(text, offset) {
            return None;
        }
        let starts = line_starts(text);
        let line = starts.partition_point(|&start| start <= offset) - 1;
        let col = text[starts[line] as usize..offset as usize]
            .chars()
            .map(|c| units(c, encoding))
            .sum();
        Some(LineCol {
            line: u32::try_from(line).unwrap(),
            col,
        })
    }

    pub(super) fn line_col_to_offset(
        text: &str,
        pos: LineCol,
        encoding: PositionEncoding,
    ) -> Option<u32> {
        let starts = line_starts(text);
        let start = *starts.get(pos.line as usize)?;
        let end = content_end(text, pos.line as usize);
        let line_text = &text[start as usize..end as usize];

        let mut seen = 0_u32;
        for (byte, c) in line_text.char_indices() {
            if seen == pos.col {
                return Some(start + u32::try_from(byte).unwrap());
            }
            seen += units(c, encoding);
            if seen > pos.col {
                // The column landed inside this character.
                return None;
            }
        }
        (seen == pos.col).then_some(end)
    }

    /// Apply sorted, non-overlapping edits to a `String` the obvious way: from the back.
    pub(super) fn apply(text: &str, edits: &[(u32, u32, String)]) -> String {
        let mut result = text.to_owned();
        for (start, end, replacement) in edits.iter().rev() {
            result.replace_range(*start as usize..*end as usize, replacement);
        }
        result
    }

    /// Where `offset` ends up, by the rule documented on `OffsetMap`.
    pub(super) fn map_offset(offset: u32, edits: &[(u32, u32, String)]) -> u32 {
        let mut delta: i64 = 0;
        for (start, end, replacement) in edits {
            if offset >= *end {
                delta += i64::try_from(replacement.len()).unwrap() - i64::from(*end - *start);
            } else if offset > *start {
                // Strictly inside a replaced range: the start of the replacement.
                return u32::try_from(i64::from(*start) + delta).unwrap();
            } else {
                break;
            }
        }
        u32::try_from(i64::from(offset) + delta).unwrap()
    }
}

// ---------------------------------------------------------------------------------------------
// Generators
// ---------------------------------------------------------------------------------------------

/// Text built from fragments chosen to hit every case a position conversion has to get right.
///
/// U+FEFF is absent on purpose: a leading one is a byte order mark, which [`Text::from_str`] strips,
/// and the reference implementation works on the content rather than on the file.
fn interesting_text() -> impl Strategy<Value = String> {
    let fragment = prop_oneof![
        // ASCII, so that the fast path is exercised and so that most lines look like real source.
        6 => "[a-z ]{1,6}",
        2 => Just("\n".to_owned()),
        1 => Just("\r\n".to_owned()),
        1 => Just("\r".to_owned()),
        // Two bytes.
        2 => Just("é".to_owned()),
        2 => Just("à".to_owned()),
        // Three bytes.
        2 => Just("€".to_owned()),
        2 => Just("♭".to_owned()),
        // Four bytes: two UTF-16 code units, one UTF-32 unit. Where encoding bugs live.
        3 => Just("𝄞".to_owned()),
        2 => Just("\u{1d11e}\u{1d122}".to_owned()),
        // A combining sequence, so that a "character" is not always one scalar value.
        1 => Just("e\u{301}".to_owned()),
    ];
    prop::collection::vec(fragment, 0..30).prop_map(|parts| parts.concat())
}

/// A set of non-overlapping edits against `text`, derived deterministically from random seeds.
///
/// Seeds rather than offsets, because a randomly chosen byte offset is usually not a character
/// boundary and filtering would reject nearly every case. The mapping onto boundaries, and the greedy
/// pruning of overlaps, are the *test's* job — `TextEdits::new` rejecting overlap is itself under test
/// elsewhere.
fn edits_for(text: &str, seeds: &[(u16, u16, String)]) -> Vec<(u32, u32, String)> {
    let boundaries: Vec<u32> = (0..=text.len())
        .filter(|&index| text.is_char_boundary(index))
        .map(|index| u32::try_from(index).unwrap())
        .collect();

    let mut candidates: Vec<(u32, u32, String)> = seeds
        .iter()
        .map(|(start_seed, len_seed, replacement)| {
            let start_index = usize::from(*start_seed) % boundaries.len();
            let span = usize::from(*len_seed) % 4;
            let end_index = (start_index + span).min(boundaries.len() - 1);
            (
                boundaries[start_index],
                boundaries[end_index],
                replacement.clone(),
            )
        })
        .collect();

    candidates.sort_by_key(|(start, end, _)| (*start, *end));

    let mut kept: Vec<(u32, u32, String)> = Vec::new();
    for candidate in candidates {
        let overlaps = kept.last().is_some_and(|(_, previous_end, _)| {
            // Abutting is allowed; sharing a byte is not. Two empty edits at one offset are allowed
            // and apply in order.
            candidate.0 < *previous_end
        });
        if !overlaps {
            kept.push(candidate);
        }
    }
    kept
}

/// Replacements built from the same fragments as the documents, so that an edit can introduce a line
/// terminator or an astral-plane character.
fn replacement() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => "[a-z]{0,4}",
        1 => Just(String::new()),
        1 => Just("\n".to_owned()),
        1 => Just("\r\n".to_owned()),
        1 => Just("𝄞".to_owned()),
        1 => Just("é".to_owned()),
    ]
}

/// Up to five edit seeds.
fn edit_seeds() -> impl Strategy<Value = Vec<(u16, u16, String)>> {
    prop::collection::vec((any::<u16>(), any::<u16>(), replacement()), 0..5)
}

// ---------------------------------------------------------------------------------------------
// text: position encoding
// ---------------------------------------------------------------------------------------------

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, ..ProptestConfig::default() })]

    /// Invariant 1 of [`lilycore::text`]: the two conversions are inverse for every valid offset, in
    /// every encoding.
    #[test]
    fn offset_to_line_col_then_back_is_the_identity(source in interesting_text()) {
        let document = Text::from_str(&source).unwrap();
        let index = document.line_index();

        for encoding in ENCODINGS {
            for offset in 0..=u32::try_from(source.len()).unwrap() {
                let Some(position) = index.offset_to_line_col(TextSize::new(offset), encoding)
                else {
                    continue;
                };
                prop_assert_eq!(
                    index.line_col_to_offset(position, encoding),
                    Some(TextSize::new(offset)),
                    "encoding {:?}, offset {}, source {:?}",
                    encoding,
                    offset,
                    source
                );
            }
        }
    }

    /// The other direction: every position the index produces converts back to itself.
    #[test]
    fn line_col_to_offset_then_back_is_the_identity(source in interesting_text()) {
        let document = Text::from_str(&source).unwrap();
        let index = document.line_index();

        for encoding in ENCODINGS {
            for line in 0..index.line_count() {
                for col in 0..24_u32 {
                    let position = LineCol::new(line, col);
                    let Some(offset) = index.line_col_to_offset(position, encoding) else {
                        continue;
                    };
                    prop_assert_eq!(
                        index.offset_to_line_col(offset, encoding),
                        Some(position),
                        "encoding {:?}, position {:?}, source {:?}",
                        encoding,
                        position,
                        source
                    );
                }
            }
        }
    }

    /// Invariant 3: the indexed implementation agrees with the naive one, offset by offset, in every
    /// encoding — including on offsets that are not positions, where both must say so.
    #[test]
    fn offset_conversion_agrees_with_the_reference(source in interesting_text()) {
        let document = Text::from_str(&source).unwrap();
        let index = document.line_index();

        prop_assert_eq!(
            index.line_count() as usize,
            reference::line_starts(&source).len(),
            "line count of {:?}",
            source
        );

        for encoding in ENCODINGS {
            for offset in 0..=u32::try_from(source.len().saturating_add(2)).unwrap() {
                prop_assert_eq!(
                    index.offset_to_line_col(TextSize::new(offset), encoding),
                    reference::offset_to_line_col(&source, offset, encoding),
                    "encoding {:?}, offset {}, source {:?}",
                    encoding,
                    offset,
                    source
                );
            }
        }
    }

    /// And in the other direction, over a range of columns that reaches past the end of every line.
    #[test]
    fn column_conversion_agrees_with_the_reference(source in interesting_text()) {
        let document = Text::from_str(&source).unwrap();
        let index = document.line_index();

        for encoding in ENCODINGS {
            for line in 0..index.line_count().saturating_add(1) {
                for col in 0..24_u32 {
                    let position = LineCol::new(line, col);
                    prop_assert_eq!(
                        index.line_col_to_offset(position, encoding).map(TextSize::to_u32),
                        reference::line_col_to_offset(&source, position, encoding),
                        "encoding {:?}, position {:?}, source {:?}",
                        encoding,
                        position,
                        source
                    );
                }
            }
        }
    }

    /// Invariant 2: every offset the index returns is a character boundary, and no offset inside a
    /// character is ever accepted.
    #[test]
    fn conversions_never_land_inside_a_character(
        source in interesting_text(),
        offset in any::<u16>(),
    ) {
        let document = Text::from_str(&source).unwrap();
        let index = document.line_index();
        let offset = u32::from(offset) % u32::try_from(source.len().saturating_add(3)).unwrap();

        for encoding in ENCODINGS {
            if let Some(position) = index.offset_to_line_col(TextSize::new(offset), encoding) {
                prop_assert!(
                    source.is_char_boundary(offset as usize),
                    "accepted offset {} inside a character of {:?}",
                    offset,
                    source
                );
                let back = index.line_col_to_offset(position, encoding).unwrap();
                prop_assert!(source.is_char_boundary(back.to_usize()));
            }
        }
    }

    /// Line ranges partition the document: line `n`'s range with its terminator ends exactly where
    /// line `n + 1` begins, and the last one ends at the document's end.
    #[test]
    fn line_ranges_partition_the_document(source in interesting_text()) {
        let document = Text::from_str(&source).unwrap();
        let index = document.line_index();

        for line in 0..index.line_count() {
            let content = index.line_range(line).unwrap();
            let whole = index.line_range_with_terminator(line).unwrap();
            prop_assert_eq!(content.start(), whole.start());
            prop_assert!(content.end() <= whole.end());

            let expected = index.line_start(line + 1).unwrap_or_else(|| document.len());
            prop_assert_eq!(whole.end(), expected);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// text: editing
// ---------------------------------------------------------------------------------------------

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, ..ProptestConfig::default() })]

    /// Invariant 4: applying edits to a [`Text`] gives what applying them to a `String` gives.
    #[test]
    fn applying_edits_agrees_with_the_reference(
        source in interesting_text(),
        seeds in edit_seeds(),
    ) {
        let expected_edits = edits_for(&source, &seeds);
        let document = Text::from_str(&source).unwrap();

        let edits = TextEdits::new(
            expected_edits
                .iter()
                .map(|(start, end, replacement)| {
                    TextEdit::new(
                        TextRange::new(TextSize::new(*start), TextSize::new(*end)).unwrap(),
                        replacement.clone(),
                    )
                })
                .collect(),
        )
        .unwrap();

        let (after, _) = document.apply(&edits).unwrap();
        prop_assert_eq!(
            after.to_string(),
            reference::apply(&source, &expected_edits),
            "source {:?}, edits {:?}",
            source,
            expected_edits
        );
    }

    /// The same edits supplied in any order produce the same document, because [`TextEdits`] orders
    /// them. This is what makes an edit set from a code action independent of the order it happened
    /// to collect its edits in.
    ///
    /// The one documented exception is excluded: two edits with the **same** range — necessarily two
    /// insertions at one offset — apply in the order they were supplied, because that is the only
    /// meaning a caller writing them could have intended, and `TextEdits`'s ordering is stable in
    /// order to preserve it.
    #[test]
    fn the_order_edits_are_supplied_in_does_not_matter(
        source in interesting_text(),
        seeds in edit_seeds(),
        rotation in 0_usize..5,
    ) {
        let expected_edits = edits_for(&source, &seeds);
        prop_assume!(expected_edits.len() > 1);
        let mut ranges: Vec<(u32, u32)> =
            expected_edits.iter().map(|(start, end, _)| (*start, *end)).collect();
        ranges.dedup();
        prop_assume!(ranges.len() == expected_edits.len());

        let document = Text::from_str(&source).unwrap();
        let build = |edits: &[(u32, u32, String)]| {
            TextEdits::new(
                edits
                    .iter()
                    .map(|(start, end, replacement)| {
                        TextEdit::new(
                            TextRange::new(TextSize::new(*start), TextSize::new(*end)).unwrap(),
                            replacement.clone(),
                        )
                    })
                    .collect(),
            )
            .unwrap()
        };

        let mut rotated = expected_edits.clone();
        let steps = rotation % rotated.len();
        rotated.rotate_left(steps);

        let (one, _) = document.apply(&build(&expected_edits)).unwrap();
        let (other, _) = document.apply(&build(&rotated)).unwrap();
        prop_assert_eq!(one.to_string(), other.to_string());
    }

    /// The offset map agrees with the naive implementation for **every** pre-edit offset.
    #[test]
    fn the_offset_map_agrees_with_the_reference(
        source in interesting_text(),
        seeds in edit_seeds(),
    ) {
        let expected_edits = edits_for(&source, &seeds);
        let document = Text::from_str(&source).unwrap();

        let edits = TextEdits::new(
            expected_edits
                .iter()
                .map(|(start, end, replacement)| {
                    TextEdit::new(
                        TextRange::new(TextSize::new(*start), TextSize::new(*end)).unwrap(),
                        replacement.clone(),
                    )
                })
                .collect(),
        )
        .unwrap();

        let (after, map) = document.apply(&edits).unwrap();

        for offset in 0..=u32::try_from(source.len()).unwrap() {
            prop_assert_eq!(
                map.map(TextSize::new(offset)).to_u32(),
                reference::map_offset(offset, &expected_edits),
                "offset {}, source {:?}, edits {:?}",
                offset,
                source,
                expected_edits
            );
        }

        // Every mapped offset must be inside the document it maps into, which is what makes the map
        // usable for moving spans forward.
        for offset in 0..=u32::try_from(source.len()).unwrap() {
            prop_assert!(map.map(TextSize::new(offset)) <= after.len());
        }

        // The map is monotone, which is what `map_range` relies on.
        let mut previous = TextSize::ZERO;
        for offset in 0..=u32::try_from(source.len()).unwrap() {
            let mapped = map.map(TextSize::new(offset));
            prop_assert!(mapped >= previous);
            previous = mapped;
        }
    }

    /// An edited document is still a valid document, with a consistent index: invariant 4's other
    /// half.
    #[test]
    fn an_edited_document_is_still_consistent(
        source in interesting_text(),
        seeds in edit_seeds(),
    ) {
        let expected_edits = edits_for(&source, &seeds);
        let document = Text::from_str(&source).unwrap();
        let edits = TextEdits::new(
            expected_edits
                .iter()
                .map(|(start, end, replacement)| {
                    TextEdit::new(
                        TextRange::new(TextSize::new(*start), TextSize::new(*end)).unwrap(),
                        replacement.clone(),
                    )
                })
                .collect(),
        )
        .unwrap();

        let (after, _) = document.apply(&edits).unwrap();
        let rendered = after.to_string();
        prop_assert_eq!(after.len().to_usize(), rendered.len());

        let index = after.line_index();
        prop_assert_eq!(index.line_count() as usize, reference::line_starts(&rendered).len());
        for encoding in ENCODINGS {
            for offset in 0..=u32::try_from(rendered.len()).unwrap() {
                prop_assert_eq!(
                    index.offset_to_line_col(TextSize::new(offset), encoding),
                    reference::offset_to_line_col(&rendered, offset, encoding)
                );
            }
        }
    }

    /// The whole document round-trips through the rope byte for byte: nothing is normalised.
    #[test]
    fn a_document_round_trips_byte_for_byte(source in interesting_text()) {
        let document = Text::from_str(&source).unwrap();
        prop_assert_eq!(document.to_string(), source.clone());
        prop_assert_eq!(document.len().to_usize(), source.len());
    }
}

/// Pinned rather than left to the generator: a string containing an astral-plane character
/// round-trips in all three encodings, and the columns differ between them in exactly the way that
/// makes this the interesting case.
#[test]
fn astral_plane_round_trips_in_every_encoding() {
    // A treble clef and a C clef: U+1D11E and U+1D121, four UTF-8 bytes and two UTF-16 units each.
    let source = "x\u{1d11e}y\n\u{1d11e}\u{1d121}z\r\né\u{1d11e}";
    let document = Text::from_str(source).expect("a small document");
    let index = document.line_index();

    for offset in 0..=u32::try_from(source.len()).expect("a small document") {
        for encoding in ENCODINGS {
            let ours = index.offset_to_line_col(TextSize::new(offset), encoding);
            assert_eq!(
                ours,
                reference::offset_to_line_col(source, offset, encoding),
                "offset {offset} in {encoding}"
            );
            if let Some(position) = ours {
                assert_eq!(
                    index.line_col_to_offset(position, encoding),
                    Some(TextSize::new(offset)),
                    "round trip of offset {offset} in {encoding}"
                );
            }
        }
    }

    // The end of the second line: `𝄞𝄡z` is nine bytes, five UTF-16 units, three UTF-32 units.
    let end_of_second_line = index.line_range(1).expect("there is a second line").end();
    let columns: Vec<u32> = ENCODINGS
        .iter()
        .map(|&encoding| {
            index
                .offset_to_line_col(end_of_second_line, encoding)
                .expect("the end of a line is a position")
                .col
        })
        .collect();
    assert_eq!(columns, vec![9, 5, 3]);
}

/// Every offset inside an astral-plane character is refused, in every encoding.
#[test]
fn no_offset_inside_a_surrogate_pair_is_accepted() {
    let document = Text::from_str("\u{1d11e}").expect("a small document");
    let index = document.line_index();
    for encoding in ENCODINGS {
        for offset in 1..4 {
            assert_eq!(
                index.offset_to_line_col(TextSize::new(offset), encoding),
                None,
                "offset {offset} in {encoding}"
            );
        }
        // And the column between the two UTF-16 units of the pair.
        assert_eq!(
            index.line_col_to_offset(LineCol::new(0, 1), PositionEncoding::Utf16),
            None
        );
    }
}

// ---------------------------------------------------------------------------------------------
// vfs: paths and URIs
// ---------------------------------------------------------------------------------------------

/// A path component chosen to exercise normalisation, percent-encoding and case handling.
fn component() -> impl Strategy<Value = String> {
    prop_oneof![
        6 => "[a-zA-Z0-9_-]{1,8}",
        2 => Just(".".to_owned()),
        2 => Just("..".to_owned()),
        2 => Just("My Scores".to_owned()),
        2 => Just("Träumerei".to_owned()),
        1 => Just("100% done".to_owned()),
        1 => Just("a+b&c=d".to_owned()),
        1 => Just("a'b(c)".to_owned()),
        1 => Just("𝄞".to_owned()),
        1 => Just("hymn.ly".to_owned()),
        1 => Just("#hash?query".to_owned()),
    ]
}

/// One of the three roots, so that the Windows and UNC forms are exercised on every platform.
fn root() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => Just("/".to_owned()),
        2 => Just("C:/".to_owned()),
        1 => Just("c:/".to_owned()),
        2 => Just("//studio/scores/".to_owned()),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, ..ProptestConfig::default() })]

    /// Normalisation is idempotent: normalising an already-normalised path changes nothing.
    #[test]
    fn normalisation_is_idempotent(
        root in root(),
        components in prop::collection::vec(component(), 0..6),
    ) {
        let raw = format!("{root}{}", components.join("/"));
        // A `..` that climbs above the root is a refusal, not a normalisation; those inputs are the
        // subject of a different test.
        prop_assume!(VfsPath::new(&raw).is_ok());

        let once = VfsPath::new(&raw).unwrap();
        let twice = VfsPath::new(once.as_utf8_path()).unwrap();
        prop_assert_eq!(&once, &twice, "normalising {:?} twice changed it", raw);

        // And it really is normal: no `.`, no `..`, no empty component, no backslash.
        let text = once.as_str();
        prop_assert!(!text.contains('\\'), "{}", text);
        prop_assert!(!text.contains("//") || text.starts_with("//"), "{}", text);
        for part in text.trim_start_matches('/').split('/') {
            prop_assert_ne!(part, ".");
            prop_assert_ne!(part, "..");
        }
    }

    /// A URI round-trips: `from_uri` after `to_uri` is the identity for every path.
    #[test]
    fn uris_round_trip(
        root in root(),
        components in prop::collection::vec(component(), 0..6),
    ) {
        let raw = format!("{root}{}", components.join("/"));
        prop_assume!(VfsPath::new(&raw).is_ok());

        let path = VfsPath::new(&raw).unwrap();
        let uri = path.to_uri();
        prop_assert!(uri.starts_with("file://"), "{}", uri);

        let restored = VfsPath::from_uri(&uri)
            .map_err(|error| TestCaseError::fail(format!("{uri} did not parse back: {error}")))?;
        prop_assert_eq!(&restored, &path, "via {}", uri);
    }

    /// A URI contains no character that would need escaping again: everything outside the unreserved
    /// set plus `/` and `:` is percent-encoded.
    #[test]
    fn a_uri_contains_only_safe_characters(
        root in root(),
        components in prop::collection::vec(component(), 0..6),
    ) {
        let raw = format!("{root}{}", components.join("/"));
        prop_assume!(VfsPath::new(&raw).is_ok());

        let uri = VfsPath::new(&raw).unwrap().to_uri();
        for byte in uri.bytes() {
            prop_assert!(
                byte.is_ascii_alphanumeric() || b"-._~/:%".contains(&byte),
                "{} contains the byte {:#04x}",
                uri,
                byte
            );
        }
    }

    /// `parent` walks up to the root and stops, in a bounded number of steps.
    #[test]
    fn parent_terminates_at_the_root(
        root in root(),
        components in prop::collection::vec(component(), 0..6),
    ) {
        let raw = format!("{root}{}", components.join("/"));
        prop_assume!(VfsPath::new(&raw).is_ok());

        let mut path = VfsPath::new(&raw).unwrap();
        let mut steps = 0;
        while let Some(parent) = path.parent() {
            prop_assert!(parent.as_str().len() < path.as_str().len() || parent.is_root());
            path = parent;
            steps += 1;
            prop_assert!(steps <= 32, "parent did not terminate for {:?}", raw);
        }
        prop_assert!(path.is_root(), "{} is not a root", path);
    }

    /// Joining a relative path and then stripping the base is the identity, for paths that stay
    /// inside the base.
    #[test]
    fn join_and_strip_prefix_are_inverse(
        components in prop::collection::vec("[a-zA-Z0-9_-]{1,8}", 1..5),
    ) {
        let base = VfsPath::new("/scores").unwrap();
        let relative = components.join("/");
        let joined = base.join(&relative).unwrap();
        prop_assert!(joined.starts_with(&base));
        prop_assert_eq!(
            joined.strip_prefix(&base).map(|path| path.to_string()),
            Some(relative)
        );
    }
}

/// Pinned rather than left to the generator: a Windows URI with a space and a non-ASCII character
/// round-trips, and this must hold on Windows, macOS and Linux alike.
#[test]
fn a_windows_uri_with_a_space_and_a_non_ascii_character_round_trips() {
    let path = VfsPath::new("C:/My Scores/Träumerei.ly").expect("a Windows path is absolute");
    let uri = path.to_uri();
    assert_eq!(uri, "file:///C:/My%20Scores/Tr%C3%A4umerei.ly");
    assert_eq!(VfsPath::from_uri(&uri).expect("it must parse back"), path);

    let unc = VfsPath::new("//studio/My Scores/Träumerei.ly").expect("a UNC path is absolute");
    assert_eq!(unc.to_uri(), "file://studio/My%20Scores/Tr%C3%A4umerei.ly");
    assert_eq!(
        VfsPath::from_uri(&unc.to_uri()).expect("it must parse back"),
        unc
    );

    let posix = VfsPath::new("/home/mus/My Scores/Träumerei.ly").expect("a POSIX path is absolute");
    assert_eq!(
        VfsPath::from_uri(&posix.to_uri()).expect("it must parse back"),
        posix
    );
}
