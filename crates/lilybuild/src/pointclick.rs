// SPDX-License-Identifier: MIT OR Apache-2.0

//! Point and click — parsing `textedit:` URIs and building the bidirectional [`SourceMap`].
//!
//! # The two unit systems, confirmed empirically
//!
//! `docs/GLOSSARY.md`'s `textedit URI` entry describes `CHAR` as "an offset within the line in
//! bytes". Measured on this crate's own execution machine (GNU LilyPond 2.26.0) against
//! `{ c4^\markup "ééé" d }`, that description is **not what the emitted value is**: the `d` at byte
//! offset 22 within the line is reported as `char=19`, which is its 0-based **code-point** index,
//! not its byte offset. `column=20` is `char + 1` in every sample taken, including for the ASCII
//! tokens on the same line (`c` at `char=2`, `column=3`; `^` at `char=4`, `column=5`). This matches
//! `docs/POSITION-ENCODING.md` §6.1's finding for a **diagnostic's** column — also 1-based code
//! points — so the two cross-check each other: both channels are the same quantity, reached through
//! two different LilyPond code paths.
//!
//! So [`TexteditUri::to_span`] converts `char0` through [`PositionEncoding::Utf32`], exactly the
//! encoding `crate::parse`'s own diagnostic-column conversion already uses, and never treats it as
//! a byte count. This is the one conversion point; nothing downstream of this module ever sees a
//! raw `CHAR` or `COLUMN` again.
//!
//! # What an unattributed grob looks like in practice
//!
//! Also measured directly rather than assumed: a grob LilyPond did not derive from a source
//! position (an automatic bar line, a default clef) is not wrapped in an `<a>` element **at all** —
//! it is not wrapped in one pointing at the enclosing `\score` block either. [`SourceMap::build`]
//! therefore requires no special case for it: such a grob simply produces no [`SourceMapEntry`],
//! which is the correct, honest representation: a source map that claims a position for a grob
//! LilyPond did not attribute one to is worse than a gap.

use lilycore::id::FileId;
use lilycore::span::{Span, TextRange};
use lilycore::text::{LineCol, PositionEncoding};
use lilycore::vfs::{resolve_symlinks, Vfs, VfsPath};
use percent_encoding::percent_decode_str;

use crate::artifact::Artifact;

/// Why a string could not be parsed as a `textedit:` URI.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseFailure {
    /// The string does not start with `textedit://`.
    #[error("not a textedit: URI")]
    NotATexteditUri,
    /// Fewer than the four `FILE:LINE:CHAR:COLUMN` fields were present.
    #[error("a textedit: URI needs four fields, separated by `:`")]
    MissingField,
    /// The file path segment was not valid percent-encoded UTF-8.
    #[error("the file path is not valid percent-encoded UTF-8")]
    InvalidEncoding,
    /// The decoded path was not a valid, absolute [`VfsPath`].
    #[error("the file path is not a valid absolute path")]
    InvalidPath,
    /// `LINE`, `CHAR` or `COLUMN` was not a non-negative integer.
    #[error("`{field}` is not a non-negative integer")]
    InvalidInteger {
        /// Which field failed: `"line"`, `"char"` or `"column"`.
        field: &'static str,
    },
}

/// A parsed `textedit:` URI: `textedit://FILE:LINE:CHAR:COLUMN`.
///
/// See the module documentation for what `char0` and `column1` actually are — code points, not
/// bytes, in both cases — and why this type keeps both fields rather than only the one
/// [`TexteditUri::to_span`] uses: the SVG contract itself round-trips through the pair, and a
/// caller diffing a URI against a freshly re-emitted one needs both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TexteditUri {
    /// The source file, absolute. Percent-decoded; not yet resolved through symlinks — see
    /// [`TexteditUri::to_span`].
    pub file: VfsPath,
    /// The 1-based line, LilyPond's own convention (matches diagnostics, `docs/POSITION-ENCODING.md`
    /// §6.1).
    pub line: u32,
    /// The 0-based **code-point** column. Named `CHAR` in the wire format; not a byte offset. See
    /// the module documentation.
    pub char0: u32,
    /// `char0 + 1`, exactly as LilyPond emits it. Kept rather than recomputed so that a caller can
    /// assert the invariant against real output instead of trusting this type to preserve it.
    pub column1: u32,
}

impl TexteditUri {
    /// Parse a `textedit:` URI captured from real SVG output.
    ///
    /// # Errors
    ///
    /// A [`ParseFailure`] naming which part of the four-field contract was not met.
    pub fn parse(raw: &str) -> Result<Self, ParseFailure> {
        let rest = raw
            .strip_prefix("textedit://")
            .ok_or(ParseFailure::NotATexteditUri)?;

        // Split from the right: `COLUMN`, then `CHAR`, then `LINE` are never anything but decimal
        // digits, so scanning from the end is what lets `FILE` itself contain a `:` — a Windows
        // drive letter — without being mistaken for a field separator. This mirrors
        // `crate::parse::located_diagnostic`'s reasoning for the same shape of ambiguity.
        let mut fields = rest.rsplitn(4, ':');
        let column_raw = fields.next().ok_or(ParseFailure::MissingField)?;
        let char_raw = fields.next().ok_or(ParseFailure::MissingField)?;
        let line_raw = fields.next().ok_or(ParseFailure::MissingField)?;
        let file_raw = fields.next().ok_or(ParseFailure::MissingField)?;

        let line: u32 = line_raw
            .parse()
            .map_err(|_| ParseFailure::InvalidInteger { field: "line" })?;
        let char0: u32 = char_raw
            .parse()
            .map_err(|_| ParseFailure::InvalidInteger { field: "char" })?;
        let column1: u32 = column_raw
            .parse()
            .map_err(|_| ParseFailure::InvalidInteger { field: "column" })?;

        let decoded = percent_decode_str(file_raw)
            .decode_utf8()
            .map_err(|_| ParseFailure::InvalidEncoding)?;
        // `textedit:///C:/scores/x.ly` decodes its path segment to `/C:/scores/x.ly` — the leading
        // separator is the URI's own authority-then-path structure, not part of a POSIX root, the
        // same distinction `lilycore::vfs::VfsPath::from_uri` already draws for `file://` URIs.
        let unprefixed = decoded
            .strip_prefix('/')
            .filter(|rest| is_drive_letter_root(rest))
            .unwrap_or(&decoded);
        let file = VfsPath::new(unprefixed).map_err(|_| ParseFailure::InvalidPath)?;

        Ok(Self {
            file,
            line,
            char0,
            column1,
        })
    }

    /// Convert this URI to a byte-offset [`Span`], through `vfs`.
    ///
    /// # Why `&mut Vfs`, not `&Vfs`
    ///
    /// A URI naming a file **outside** the compilation unit — a data-tree include — must be
    /// represented rather than dropped, which means interning a [`lilycore::id::FileId`] for a path
    /// that may not already be known to `vfs`. `Vfs::file_id` — the only way to do that — takes
    /// `&mut self`. `crate::parse::parse_output` already documents an identical deviation, for an
    /// identical reason, in `ParseContext::known`'s field documentation; this is the same tradeoff
    /// made the same way.
    ///
    /// Resolves symlinks before interning, exactly as `crate::process::resolve_known_paths`
    /// resolves the compilation unit's own paths before a build, so that the two sides can be
    /// matched later by plain [`VfsPath`] equality rather than a second `stat`.
    ///
    /// # Errors
    ///
    /// [`PointClickError::PositionOutOfRange`] if `line`/`char0` do not name a real position in the
    /// file's *current* content — which happens when the file has changed since the build that
    /// produced this URI ran. [`PointClickError::Core`] if the file cannot be read at all.
    pub fn to_span(&self, vfs: &mut Vfs) -> Result<Span, PointClickError> {
        let resolved = resolve_symlinks(&self.file).unwrap_or_else(|_| self.file.clone());
        let id = vfs.file_id(&resolved);
        let text = vfs.contents(id)?;
        let index = text.line_index();
        let line0 = self.line.saturating_sub(1);

        let offset = index
            .line_col_to_offset(LineCol::new(line0, self.char0), PositionEncoding::Utf32)
            .ok_or_else(|| PointClickError::PositionOutOfRange {
                file: resolved.clone(),
                line: self.line,
                char0: self.char0,
            })?;

        Ok(Span::empty(id, offset))
    }
}

/// What can go wrong turning a [`TexteditUri`] into a [`Span`], or building a [`SourceMap`].
#[derive(Debug, thiserror::Error)]
pub enum PointClickError {
    /// A `lilycore` failure: the path could not be read or is not valid UTF-8.
    #[error(transparent)]
    Core(#[from] lilycore::error::CoreError),
    /// The line/column named a position past the end of the file's current content.
    #[error("{file}:{line}:{char0} is not a position in the file's current content")]
    PositionOutOfRange {
        /// The file named by the URI.
        file: VfsPath,
        /// Its 1-based line.
        line: u32,
        /// Its 0-based code-point column.
        char0: u32,
    },
}

/// One `<a>` element's position within an SVG artifact — which artifact (page), and which link
/// within it, in document order.
///
/// Opaque to callers outside this crate, by design: the IDE's preview draws a highlight from this
/// without knowing anything about SVG structure. The fields are `pub(crate)` — not private outright
/// — solely so that [`crate::cache::ArtifactStore`] can persist and restore a [`SourceMap`] across
/// a cache hit without this module growing a public serialisation API of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SvgRegion {
    pub(crate) artifact_index: usize,
    pub(crate) element_index: usize,
}

impl SvgRegion {
    /// Which SVG artifact this region belongs to — the position within the slice
    /// [`SourceMap::build`] was given, which is the same position `BuildOutcomeDto.artifacts`
    /// (`lilybridge::dto::build`) enumerates for the same build, since both are projections of the
    /// same `outcome.artifacts` order. Not a handle id or a path: `lilybridge`'s `SvgRegionDto`
    /// names it this way precisely so the frontend, which already holds `BuildOutcomeDto.artifacts`
    /// from the Build Manager's history, needs no separate lookup to find which fetched page a
    /// region belongs to.
    ///
    /// The IDE's preview draws a highlight from a region without knowing anything about SVG
    /// structure, which requires a caller *outside* this crate to be able to read the two numbers
    /// back out, even though the fields themselves stay `pub(crate)`.
    #[must_use]
    pub const fn artifact_index(&self) -> usize {
        self.artifact_index
    }

    /// Which anchor element within that artifact's SVG this region is — the position of its
    /// `<a xlink:href="textedit:…">` element among every such anchor in the document, in document
    /// order (the same order [`SourceMap::build`]'s `textedit_hrefs` enumerates them in). Not a
    /// DOM id: LilyPond's SVG output does not assign point-and-click anchors one, so an index into
    /// document order is the only stable, order-preserving handle there is — see this type's own
    /// module doc for why that is enough for a caller to identify a rendered element without
    /// knowing anything about SVG structure (count the same kind of anchor in the same order on
    /// the frontend's own inlined copy of the SVG, and the two indices agree by construction).
    #[must_use]
    pub const fn element_index(&self) -> usize {
        self.element_index
    }
}

/// One correspondence between a source position and a rendered region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceMapEntry {
    /// The source position, as a byte-offset span in whichever file actually contains it — the
    /// included file, not the entry point, when the note came from an `\include`.
    pub span: Span,
    /// The rendered region it produced.
    pub region: SvgRegion,
}

/// The bidirectional map between source positions and rendered SVG regions for one build.
///
/// Built once, from every SVG-format [`Artifact`] a build produced; a score with no page breaks has
/// one, a paginated one has several, and every one of them is scanned so that a click anywhere in
/// the score resolves.
#[derive(Debug, Clone, Default)]
pub struct SourceMap {
    entries: Vec<SourceMapEntry>,
}

impl SourceMap {
    /// Build a source map from `svg_artifacts`, reading each file and extracting its `textedit:`
    /// links in document order.
    ///
    /// Non-SVG artifacts (a MIDI file, a separate log) are skipped by format, not by kind, so a
    /// caller does not have to pre-filter. A link this build's *current* file content can no
    /// longer resolve — [`PointClickError::PositionOutOfRange`] from
    /// [`TexteditUri::to_span`] — is skipped rather than failing the whole map: one stale grob must
    /// not hide every other one. An unparseable `<a>` (should not happen against LilyPond's own
    /// output) is skipped the same way.
    ///
    /// **Blocks** on filesystem I/O reading each artifact (contract AC-5).
    ///
    /// # Errors
    ///
    /// [`PointClickError::Core`] only if an artifact claimed to exist cannot be opened at all.
    pub fn build(svg_artifacts: &[Artifact], vfs: &mut Vfs) -> Result<Self, PointClickError> {
        let mut entries = Vec::new();

        for (artifact_index, artifact) in svg_artifacts.iter().enumerate() {
            if artifact.format != "svg" {
                continue;
            }
            let bytes = std::fs::read(artifact.path.as_std_path()).map_err(|source| {
                lilycore::error::CoreError::Io {
                    operation: lilycore::error::IoOperation::Read,
                    path: artifact.path.as_utf8_path().to_owned(),
                    source,
                }
            })?;
            let svg = String::from_utf8_lossy(&bytes);

            for (element_index, href) in textedit_hrefs(&svg).enumerate() {
                let Ok(uri) = TexteditUri::parse(href) else {
                    continue;
                };
                let Ok(span) = uri.to_span(vfs) else {
                    continue;
                };
                entries.push(SourceMapEntry {
                    span,
                    region: SvgRegion {
                        artifact_index,
                        element_index,
                    },
                });
            }
        }

        Ok(Self { entries })
    }

    /// Every rendered region whose recorded source position is exactly `span` — one-to-many, since
    /// several grobs (a note split across a page break; a notehead and its accidental) can share
    /// one origin.
    pub fn at(&self, span: Span) -> impl Iterator<Item = &SvgRegion> {
        self.entries
            .iter()
            .filter(move |entry| entry.span == span)
            .map(|entry| &entry.region)
    }

    /// Every rendered region whose recorded source position falls within `range`, in `file` —
    /// the range counterpart of [`SourceMap::at`] for an editor *selection*, which is a span, not
    /// a point: `at`'s exact-offset equality would answer nothing for a note that merely lies
    /// somewhere inside a selected phrase rather than exactly at one of the selection's own
    /// endpoints. `range` is half-open, `[start, end)`, matching `lilybridge::dto::diagnostic::
    /// RangeDto`'s own documented convention and Monaco/LSP selection semantics: a note whose
    /// anchor sits exactly at `range.end()` — one past the last selected character — is excluded,
    /// the same as the character there would be.
    pub fn at_range(&self, file: FileId, range: TextRange) -> impl Iterator<Item = &SvgRegion> {
        self.entries
            .iter()
            .filter(move |entry| {
                entry.span.file == file && range.contains(entry.span.range.start())
            })
            .map(|entry| &entry.region)
    }

    /// The source position that produced `region`, if this map has one.
    #[must_use]
    pub fn at_region(&self, region: &SvgRegion) -> Option<Span> {
        self.entries
            .iter()
            .find(|entry| &entry.region == region)
            .map(|entry| entry.span)
    }

    /// The source position whose SVG region is exactly `(artifact_index, element_index)` — an
    /// index-based counterpart to [`SourceMap::at_region`] for callers outside this crate that
    /// only ever see [`SvgRegion`] opaquely and therefore cannot construct one to pass to
    /// `at_region` directly (its fields are `pub(crate)`; see that type's own doc for why).
    ///
    /// `apps/lilyforge`'s pointclick bridge domain (`lilybridge::dto::pointclick::SvgRegionDto`)
    /// crosses the wire as the two plain indices `SvgRegion` wraps, never as the opaque type itself
    /// — a `serde`/`schemars`-friendly DTO cannot carry a private-field Rust struct across the
    /// boundary. This is the projection point: `lilybridge` reconstructs a `SvgRegion` from the two
    /// indices it received and asks this crate to resolve it, rather than reimplementing
    /// `at_region`'s linear scan itself, which would duplicate real `SourceMap` logic outside the
    /// crate that owns it (ADR-0004).
    #[must_use]
    pub fn at_indices(&self, artifact_index: usize, element_index: usize) -> Option<Span> {
        self.at_region(&SvgRegion {
            artifact_index,
            element_index,
        })
    }

    /// Every entry, for [`crate::cache::ArtifactStore`]'s serialisation.
    pub(crate) fn entries(&self) -> &[SourceMapEntry] {
        &self.entries
    }

    /// Build a map directly from entries recovered from the cache, without re-parsing any SVG.
    pub(crate) fn from_entries(entries: Vec<SourceMapEntry>) -> Self {
        Self { entries }
    }
}

/// Whether `path` begins with a Windows drive letter root: an ASCII letter, then `:`, then `/` or
/// end of string.
fn is_drive_letter_root(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.first().is_some_and(u8::is_ascii_alphabetic)
        && bytes.get(1) == Some(&b':')
        && bytes.get(2).is_none_or(|&byte| byte == b'/')
}

/// Extract the value of every `textedit://…` `href` in `svg`, in document order.
///
/// Deliberately not a full XML parse: LilyPond's SVG backend always double-quotes attribute
/// values, so scanning for the marker and then for the closing `"` is exact for this one
/// well-defined producer and adds no dependency on a general-purpose XML crate.
fn textedit_hrefs(svg: &str) -> impl Iterator<Item = &str> {
    const MARKER: &str = "textedit://";
    let mut rest = svg;
    std::iter::from_fn(move || {
        let start = rest.find(MARKER)?;
        let after_start = &rest[start..];
        let end = after_start.find('"')?;
        let href = &after_start[..end];
        rest = &after_start[end..];
        Some(href)
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::fmt::Write as _;

    use lilycore::vfs::{CaseSensitivity, Vfs};

    use super::*;

    #[test]
    fn a_real_svg_style_uri_parses_with_the_measured_shape() {
        // Captured from a real `lilypond -dbackend=svg -dpoint-and-click` run on
        // `{ c4^\markup "ééé" d }` (line 2): `char` is the 0-based *code point* index of `d`, not
        // its byte offset (22), and `column` is `char + 1`.
        let uri = TexteditUri::parse("textedit:///scores/score.ly:2:19:20").unwrap();
        assert_eq!(uri.file, VfsPath::new("/scores/score.ly").unwrap());
        assert_eq!(uri.line, 2);
        assert_eq!(uri.char0, 19);
        assert_eq!(uri.column1, 20);
        assert_eq!(uri.column1, uri.char0 + 1);
    }

    #[test]
    fn a_windows_path_with_its_own_colon_is_not_mistaken_for_a_field_separator() {
        let uri = TexteditUri::parse("textedit:///C:/scores/score.ly:2:19:20").unwrap();
        assert_eq!(uri.file, VfsPath::new("C:/scores/score.ly").unwrap());
        assert_eq!(uri.line, 2);
        assert_eq!(uri.char0, 19);
    }

    #[test]
    fn percent_encoded_characters_in_the_path_are_decoded() {
        let uri = TexteditUri::parse("textedit:///scores/na%C3%AFve.ly:1:0:1").unwrap();
        assert_eq!(uri.file, VfsPath::new("/scores/naïve.ly").unwrap());
    }

    #[test]
    fn a_string_with_no_textedit_prefix_is_refused() {
        assert_eq!(
            TexteditUri::parse("file:///scores/score.ly:1:0:1"),
            Err(ParseFailure::NotATexteditUri)
        );
    }

    #[test]
    fn too_few_fields_is_refused() {
        assert_eq!(
            TexteditUri::parse("textedit:///scores/score.ly:1:0"),
            Err(ParseFailure::MissingField)
        );
    }

    #[test]
    fn a_column_after_an_astral_plane_character_converts_correctly() {
        // A treble clef, U+1D11E, is one code point (two UTF-16 units, four UTF-8 bytes). `char0`
        // is a code-point count, so it advances by exactly one across it, matching
        // `crate::parse::convert_position`'s own `PositionEncoding::Utf32` treatment.
        let (mut vfs, fs) = Vfs::in_memory();
        let path = VfsPath::new("/scores/score.ly").unwrap();
        fs.insert_str(path.clone(), "\u{1d11e}x\n");

        let uri = TexteditUri {
            file: path,
            line: 1,
            char0: 1,
            column1: 2,
        };
        let span = uri.to_span(&mut vfs).unwrap();
        // The clef is 4 UTF-8 bytes; code point 1 (`x`) starts at byte offset 4.
        assert_eq!(span.range.start(), lilycore::span::TextSize::new(4));
    }

    #[test]
    fn a_position_past_the_end_of_the_line_is_reported_not_panicked() {
        let (mut vfs, fs) = Vfs::in_memory();
        let path = VfsPath::new("/scores/score.ly").unwrap();
        fs.insert_str(path.clone(), "x\n");

        let uri = TexteditUri {
            file: path.clone(),
            line: 1,
            char0: 99,
            column1: 100,
        };
        let error = uri.to_span(&mut vfs).unwrap_err();
        assert!(matches!(
            error,
            PointClickError::PositionOutOfRange { char0: 99, .. }
        ));
    }

    #[test]
    fn extracting_hrefs_finds_every_link_in_document_order() {
        let svg = r#"<svg><a xlink:href="textedit:///s.ly:1:0:1"><g/></a><a xlink:href="textedit:///s.ly:2:0:1"><g/></a></svg>"#;
        let hrefs: Vec<&str> = textedit_hrefs(svg).collect();
        assert_eq!(
            hrefs,
            vec!["textedit:///s.ly:1:0:1", "textedit:///s.ly:2:0:1"]
        );
    }

    #[test]
    fn a_source_map_built_from_two_pages_resolves_one_span_to_two_regions() {
        let (mut vfs, fs) = Vfs::in_memory();
        let score_path = VfsPath::new("/scores/score.ly").unwrap();
        fs.insert_str(score_path.clone(), "{ c4 d4 }\n");

        let dir = tempfile::tempdir().unwrap();
        let page1 = dir.path().join("score-page1.svg");
        let page2 = dir.path().join("score-page2.svg");
        let href = "textedit:///scores/score.ly:1:2:3";
        std::fs::write(
            &page1,
            format!(r#"<svg><a xlink:href="{href}"><g/></a></svg>"#),
        )
        .unwrap();
        std::fs::write(
            &page2,
            format!(r#"<svg><a xlink:href="{href}"><g/></a></svg>"#),
        )
        .unwrap();

        let fingerprint = {
            let memfs = lilycore::vfs::MemoryFileSystem::new();
            let bin = VfsPath::new("/opt/lily/bin/lilypond").unwrap();
            memfs.insert_str(bin.clone(), "binary");
            lilytool::BinaryFingerprint::of(&memfs, &bin).unwrap()
        };
        let artifacts = vec![
            Artifact {
                path: VfsPath::new(camino::Utf8Path::from_path(&page1).unwrap()).unwrap(),
                kind: crate::artifact::ArtifactKind::Page(1),
                format: "svg".to_owned(),
                size: 0,
                modified: None,
                toolchain_fingerprint: fingerprint.clone(),
            },
            Artifact {
                path: VfsPath::new(camino::Utf8Path::from_path(&page2).unwrap()).unwrap(),
                kind: crate::artifact::ArtifactKind::Page(2),
                format: "svg".to_owned(),
                size: 0,
                modified: None,
                toolchain_fingerprint: fingerprint,
            },
        ];

        let map = SourceMap::build(&artifacts, &mut vfs).unwrap();
        let span = TexteditUri::parse(href).unwrap().to_span(&mut vfs).unwrap();
        let regions: Vec<&SvgRegion> = map.at(span).collect();
        assert_eq!(regions.len(), 2);
        assert_eq!(map.at_region(regions[0]), Some(span));

        // The index-based accessors and `at_indices` round-trip through exactly the
        // same information `at_region`/`at_region`'s fields already carry — a caller outside this
        // crate (`lilybridge`) sees only the two plain `usize`s, never the opaque `SvgRegion`
        // itself.
        for region in &regions {
            assert_eq!(
                map.at_indices(region.artifact_index(), region.element_index()),
                map.at_region(region)
            );
        }
        assert_eq!(regions[0].artifact_index(), 0);
        assert_eq!(regions[1].artifact_index(), 1);
        assert_eq!(regions[0].element_index(), 0);
        assert_eq!(regions[1].element_index(), 0);

        let _ = CaseSensitivity::default_for_platform();
    }

    #[test]
    fn at_indices_agrees_with_at_region_including_for_an_unknown_pair() {
        let (mut vfs, fs) = Vfs::in_memory();
        let score_path = VfsPath::new("/scores/score.ly").unwrap();
        fs.insert_str(score_path.clone(), "{ c4 }\n");

        let dir = tempfile::tempdir().unwrap();
        let page1 = dir.path().join("score.svg");
        let href = "textedit:///scores/score.ly:1:2:3";
        std::fs::write(
            &page1,
            format!(r#"<svg><a xlink:href="{href}"><g/></a></svg>"#),
        )
        .unwrap();

        let fingerprint = {
            let memfs = lilycore::vfs::MemoryFileSystem::new();
            let bin = VfsPath::new("/opt/lily/bin/lilypond").unwrap();
            memfs.insert_str(bin.clone(), "binary");
            lilytool::BinaryFingerprint::of(&memfs, &bin).unwrap()
        };
        let artifacts = vec![Artifact {
            path: VfsPath::new(camino::Utf8Path::from_path(&page1).unwrap()).unwrap(),
            kind: crate::artifact::ArtifactKind::Score,
            format: "svg".to_owned(),
            size: 0,
            modified: None,
            toolchain_fingerprint: fingerprint,
        }];

        let map = SourceMap::build(&artifacts, &mut vfs).unwrap();
        let span = TexteditUri::parse(href).unwrap().to_span(&mut vfs).unwrap();

        // The real region: index-based lookup matches direct construction exactly.
        assert_eq!(map.at_indices(0, 0), Some(span));
        // A pair naming no region in this map: `None`, honestly, not a panic or a guess — the
        // same "an absent correspondence is data, not an error" discipline `at_region` already
        // documents.
        assert_eq!(map.at_indices(0, 1), None);
        assert_eq!(map.at_indices(1, 0), None);
    }

    #[test]
    fn at_range_finds_every_region_strictly_inside_and_excludes_the_end_boundary() {
        let (mut vfs, fs) = Vfs::in_memory();
        let score_path = VfsPath::new("/scores/score.ly").unwrap();
        // Three one-char notes on line 1: `c` at char 2, `d` at char 4, `e` at char 6.
        fs.insert_str(score_path.clone(), "{ c d e }\n");

        let dir = tempfile::tempdir().unwrap();
        let page = dir.path().join("score.svg");
        let hrefs = [
            "textedit:///scores/score.ly:1:2:3",
            "textedit:///scores/score.ly:1:4:5",
            "textedit:///scores/score.ly:1:6:7",
        ];
        let mut svg = "<svg>".to_owned();
        for href in hrefs {
            write!(svg, r#"<a xlink:href="{href}"><g/></a>"#).unwrap();
        }
        svg.push_str("</svg>");
        std::fs::write(&page, svg).unwrap();

        let fingerprint = {
            let memfs = lilycore::vfs::MemoryFileSystem::new();
            let bin = VfsPath::new("/opt/lily/bin/lilypond").unwrap();
            memfs.insert_str(bin.clone(), "binary");
            lilytool::BinaryFingerprint::of(&memfs, &bin).unwrap()
        };
        let artifacts = vec![Artifact {
            path: VfsPath::new(camino::Utf8Path::from_path(&page).unwrap()).unwrap(),
            kind: crate::artifact::ArtifactKind::Score,
            format: "svg".to_owned(),
            size: 0,
            modified: None,
            toolchain_fingerprint: fingerprint,
        }];

        let map = SourceMap::build(&artifacts, &mut vfs).unwrap();
        let mut span_at = |char0: u32| -> Span {
            TexteditUri::parse(&format!("textedit:///scores/score.ly:1:{char0}:0"))
                .unwrap()
                .to_span(&mut vfs)
                .unwrap()
        };
        let c = span_at(2);
        let d = span_at(4);
        let e = span_at(6);
        let file = c.file;

        // `[c, e)`: covers `c` and `d`, excludes `e` — the boundary case this method exists to
        // get right (`RangeDto`'s own "end: Exclusive" convention).
        let range = TextRange::new(c.range.start(), e.range.start()).unwrap();
        let found: Vec<Span> = map
            .at_range(file, range)
            .map(|region| map.at_region(region).unwrap())
            .collect();
        assert_eq!(found.len(), 2);
        assert!(found.contains(&c));
        assert!(found.contains(&d));
        assert!(!found.contains(&e));

        // A range covering nothing finds nothing — not every entry by accident.
        let empty_range = TextRange::new(d.range.start(), d.range.start()).unwrap();
        assert_eq!(map.at_range(file, empty_range).count(), 0);

        // A different file entirely finds nothing, even for the identical byte range.
        let other_file = FileId::from_raw(file.as_raw().wrapping_add(1));
        assert_eq!(map.at_range(other_file, range).count(), 0);
    }
}
