// SPDX-License-Identifier: MIT OR Apache-2.0

//! The `diagnostic` domain: [`DiagnosticDto`], a close projection of
//! [`lilycore::diagnostic::Diagnostic`] — that type was already designed with cross-boundary use
//! in mind (its own rustdoc discusses `--json` output), so most of its fields cross unchanged.
//! What does change is `Span`: a byte range naming an internal, session-scoped [`FileId`] means
//! nothing to a frontend with no [`Vfs`](lilycore::vfs::Vfs), so every span becomes a
//! [`LocationDto`] — a file **URI** plus a UTF-16 `line`/`character` range, matching the
//! convention `docs/ARCHITECTURE.md` §5.1 names for Monaco.

use std::collections::BTreeMap;

use lilycore::diagnostic::{
    Applicability, Diagnostic, DiagnosticCode, DiagnosticSource, DiagnosticTag, Severity,
    SuggestedFix,
};
use lilycore::id::FileId;
use lilycore::span::Span;
use lilycore::text::{PositionEncoding, Text};
use lilycore::vfs::VfsPath;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A zero-based line/character position, in UTF-16 code units — the encoding every LSP client
/// (and therefore Monaco) is guaranteed to support, per `lilycore::text::PositionEncoding`'s own
/// documentation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PositionDto {
    /// Zero-based line number.
    pub line: u32,
    /// Zero-based column, in UTF-16 code units.
    pub character: u32,
}

/// A half-open range between two [`PositionDto`]s.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct RangeDto {
    /// Inclusive.
    pub start: PositionDto,
    /// Exclusive.
    pub end: PositionDto,
}

impl RangeDto {
    /// A zero-width range at the very start of a document — the honest fallback when a file named
    /// by a [`FileId`] cannot be read to resolve a real position.
    pub(crate) const ZERO: Self = Self {
        start: PositionDto {
            line: 0,
            character: 0,
        },
        end: PositionDto {
            line: 0,
            character: 0,
        },
    };
}

/// A location in a file: its URI, plus the range within it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct LocationDto {
    /// The file, as a `file://` URI ([`VfsPath::to_uri`]) — never a bare path string, and never
    /// the internal [`FileId`], which means nothing outside the `Vfs` that issued it.
    pub uri: String,
    /// Where in the file.
    pub range: RangeDto,
}

/// A second place the reader needs to look, with its own message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct RelatedInformationDto {
    /// Where.
    pub location: LocationDto,
    /// Why.
    pub message: String,
}

/// One text replacement within a fix, at a location.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct FileEditDto {
    /// Which file.
    pub uri: String,
    /// The range being replaced.
    pub range: RangeDto,
    /// The replacement text. Empty for a pure deletion.
    pub new_text: String,
}

/// A concrete change that would resolve a diagnostic, possibly spanning several files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SuggestedFixDto {
    /// What the fix does, as an editor's code-action menu would show it.
    pub title: String,
    /// The edits. Order is not significant, matching
    /// [`lilycore::diagnostic::SuggestedFix::edits`].
    pub edits: Vec<FileEditDto>,
    /// Whether it is safe to apply without the user reading it.
    pub applicability: Applicability,
}

/// One problem, wherever it was found, with every location resolved to a URI a frontend with no
/// [`Vfs`](lilycore::vfs::Vfs) can actually use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct DiagnosticDto {
    /// How bad it is.
    pub severity: Severity,
    /// The stable, namespaced code — `LP0001` and the like.
    pub code: DiagnosticCode,
    /// What to tell the user.
    pub message: String,
    /// Where the problem is.
    pub primary: LocationDto,
    /// Other places the reader needs to look.
    pub related: Vec<RelatedInformationDto>,
    /// Which component found it.
    pub source: DiagnosticSource,
    /// Changes that would resolve it.
    pub fixes: Vec<SuggestedFixDto>,
    /// Rendering hints.
    pub tags: Vec<DiagnosticTag>,
}

impl DiagnosticDto {
    /// Project a [`Diagnostic`], resolving every [`FileId`] it names against `files`.
    ///
    /// A [`FileId`] absent from `files`, or a file that cannot be read from disk, degrades to a
    /// zero-width range at the start of the document rather than failing the whole projection —
    /// a diagnostic with an imprecise location is still far more useful to a client than no
    /// diagnostic at all (EH-5).
    #[must_use]
    pub fn project(diagnostic: &Diagnostic, files: &BTreeMap<FileId, VfsPath>) -> Self {
        Self {
            severity: diagnostic.severity,
            code: diagnostic.code,
            message: diagnostic.message.clone(),
            primary: resolve_location(files, diagnostic.primary),
            related: diagnostic
                .related
                .iter()
                .map(|related| RelatedInformationDto {
                    location: resolve_location(files, related.span),
                    message: related.message.clone(),
                })
                .collect(),
            source: diagnostic.source.clone(),
            fixes: diagnostic
                .fixes
                .iter()
                .map(|fix| project_fix(fix, files))
                .collect(),
            tags: diagnostic.tags.clone(),
        }
    }
}

fn project_fix(fix: &SuggestedFix, files: &BTreeMap<FileId, VfsPath>) -> SuggestedFixDto {
    SuggestedFixDto {
        title: fix.title.clone(),
        edits: fix
            .edits
            .iter()
            .map(|(file, edit)| FileEditDto {
                uri: uri_of(files, *file),
                range: resolve_range(files, *file, edit.range),
                new_text: edit.new_text.clone(),
            })
            .collect(),
        applicability: fix.applicability,
    }
}

pub(crate) fn uri_of(files: &BTreeMap<FileId, VfsPath>, file: FileId) -> String {
    files.get(&file).map_or_else(
        || format!("lilybridge:unresolved-file/{}", file.as_raw()),
        VfsPath::to_uri,
    )
}

pub(crate) fn resolve_location(files: &BTreeMap<FileId, VfsPath>, span: Span) -> LocationDto {
    LocationDto {
        uri: uri_of(files, span.file),
        range: resolve_range(files, span.file, span.range),
    }
}

/// Read `file` fresh from disk to convert `range`'s byte offsets to UTF-16 line/character
/// positions. Mirrors `apps/lilyforge-cli`'s own `diagnostic_response` helper — this crate, like
/// that one, does not keep a line index around once parsing is done, so both resolve it the same
/// way, on demand. `pub(crate)` so `crate::dto::trace` can resolve a
/// `grobtrace::provenance::EvidenceRef::Source`/`ProvenanceContribution::source_span` the same
/// way, rather than keeping a second copy of this logic.
pub(crate) fn resolve_range(
    files: &BTreeMap<FileId, VfsPath>,
    file: FileId,
    range: lilycore::span::TextRange,
) -> RangeDto {
    let Some(path) = files.get(&file) else {
        return RangeDto::ZERO;
    };
    let Ok(bytes) = std::fs::read(path.as_std_path()) else {
        return RangeDto::ZERO;
    };
    let Ok(text) = Text::from_bytes(&bytes, path.as_utf8_path()) else {
        return RangeDto::ZERO;
    };
    resolve_text_range(&text, range)
}

/// Resolve an edit against its captured source, without rereading mutable disk content.
pub(crate) fn resolve_text_range(text: &Text, range: lilycore::span::TextRange) -> RangeDto {
    let index = text.line_index();
    let (Some(start), Some(end)) = (
        index.offset_to_line_col(range.start(), PositionEncoding::Utf16),
        index.offset_to_line_col(range.end(), PositionEncoding::Utf16),
    ) else {
        return RangeDto::ZERO;
    };
    RangeDto {
        start: PositionDto {
            line: start.line,
            character: start.col,
        },
        end: PositionDto {
            line: end.line,
            character: end.col,
        },
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use lilycore::diagnostic::CodeProducer;
    use lilycore::span::{TextRange, TextSize};
    use tempfile::NamedTempFile;

    use super::*;

    fn diagnostic(file: FileId) -> Diagnostic {
        Diagnostic::builder(
            DiagnosticCode::new(CodeProducer::LilyParse, 1),
            Severity::Warning,
        )
        .message("no \\version statement")
        .primary(Span::new(
            file,
            TextRange::new(TextSize::new(0), TextSize::new(4)).unwrap(),
        ))
        .source(DiagnosticSource::LilyParse)
        .build()
        .unwrap()
    }

    #[test]
    fn an_unresolvable_file_degrades_to_a_zero_range_rather_than_failing() {
        let files = BTreeMap::new();
        let dto = DiagnosticDto::project(&diagnostic(FileId::from_raw(0)), &files);
        assert_eq!(dto.primary.range, RangeDto::ZERO);
        assert!(dto.primary.uri.contains("unresolved-file"));
    }

    #[test]
    fn a_readable_file_resolves_a_real_utf16_position() {
        let mut file = NamedTempFile::new().unwrap();
        std::io::Write::write_all(&mut file, b"abcd\nnext line\n").unwrap();
        let path = VfsPath::new(camino::Utf8Path::from_path(file.path()).unwrap()).unwrap();
        let mut files = BTreeMap::new();
        files.insert(FileId::from_raw(0), path);

        let dto = DiagnosticDto::project(&diagnostic(FileId::from_raw(0)), &files);
        assert_eq!(
            dto.primary.range.start,
            PositionDto {
                line: 0,
                character: 0
            }
        );
        assert_eq!(
            dto.primary.range.end,
            PositionDto {
                line: 0,
                character: 4
            }
        );
        assert_eq!(dto.severity, Severity::Warning);
        assert_eq!(dto.code.to_string(), "LP0001");
    }
}
