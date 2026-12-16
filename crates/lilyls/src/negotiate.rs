// SPDX-License-Identifier: MIT OR Apache-2.0

//! Position-encoding negotiation and the URI/position boundary conversions.
//!
//! `docs/POSITION-ENCODING.md` §3 names this crate as one of exactly two places in the ecosystem
//! where a UTF-16-or-negotiated-encoding LSP position is converted to or from
//! `lilycore`'s internal UTF-8 byte offsets. Every conversion in this crate goes through the
//! functions in this module; nowhere else in `lilyls` calls `LineIndex` directly.

use std::str::FromStr;

use lilycore::text::{LineCol, PositionEncoding, Text};
use lilycore::vfs::VfsPath;
use lsp_types::{Position, Range};

use crate::server::ServerError;

/// The first position encoding, preferring the client's stated order, that both this server and
/// the client support.
///
/// Per the LSP 3.17 specification: a client that states no preference (`positionEncodings` is
/// absent) is assumed to support only the mandatory `utf-16`. A client that states a preference
/// but none of its entries is one this server recognises also falls back to `utf-16` — logged as
/// a warning, per this crate's *Logging* policy, since it means the negotiation could not do what
/// it was asked.
pub(crate) fn negotiate_position_encoding(
    params: &lsp_types::InitializeParams,
) -> PositionEncoding {
    let offered = params
        .capabilities
        .general
        .as_ref()
        .and_then(|general| general.position_encodings.as_ref());

    let Some(offered) = offered else {
        return PositionEncoding::Utf16;
    };

    for kind in offered {
        if *kind == lsp_types::PositionEncodingKind::UTF8 {
            return PositionEncoding::Utf8;
        }
        if *kind == lsp_types::PositionEncodingKind::UTF16 {
            return PositionEncoding::Utf16;
        }
        if *kind == lsp_types::PositionEncodingKind::UTF32 {
            return PositionEncoding::Utf32;
        }
    }

    tracing::warn!(
        offered = ?offered.iter().map(lsp_types::PositionEncodingKind::as_str).collect::<Vec<_>>(),
        "no mutually supported position encoding; falling back to the mandatory utf-16",
    );
    PositionEncoding::Utf16
}

/// The negotiated encoding, as the LSP wire value advertised back to the client in
/// `InitializeResult.capabilities.position_encoding`.
pub(crate) const fn to_lsp_kind(encoding: PositionEncoding) -> lsp_types::PositionEncodingKind {
    match encoding {
        PositionEncoding::Utf8 => lsp_types::PositionEncodingKind::UTF8,
        PositionEncoding::Utf16 => lsp_types::PositionEncodingKind::UTF16,
        PositionEncoding::Utf32 => lsp_types::PositionEncodingKind::UTF32,
    }
}

/// An LSP document URI, converted to the internal `VfsPath` every `Vfs`/`AnalysisHost` call needs.
pub(crate) fn uri_to_vfs_path(uri: &lsp_types::Uri) -> Result<VfsPath, ServerError> {
    VfsPath::from_uri(uri.as_str()).map_err(|_| ServerError::InvalidUri(uri.as_str().to_owned()))
}

/// The reverse of [`uri_to_vfs_path`], for constructing `Location`s and `Url`s in a response.
pub(crate) fn vfs_path_to_uri(path: &VfsPath) -> Result<lsp_types::Uri, ServerError> {
    lsp_types::Uri::from_str(&path.to_uri())
        .map_err(|_| ServerError::InvalidUri(path.as_str().to_owned()))
}

const fn lsp_position_to_line_col(position: Position) -> LineCol {
    LineCol::new(position.line, position.character)
}

const fn line_col_to_lsp_position(line_col: LineCol) -> Position {
    Position {
        line: line_col.line,
        character: line_col.col,
    }
}

/// An LSP `Range`, converted to an internal `TextRange` against `text`, in the negotiated
/// `encoding`. `None` when either endpoint does not exist in `text` (past end of file, or not a
/// valid position) — routine, not an error, per `LineIndex::line_cols_to_range`'s own contract.
pub(crate) fn lsp_range_to_text_range(
    text: &Text,
    range: Range,
    encoding: PositionEncoding,
) -> Option<lilycore::span::TextRange> {
    text.line_index()
        .line_cols_to_range(
            lsp_position_to_line_col(range.start),
            lsp_position_to_line_col(range.end),
            encoding,
        )
        .ok()
        .flatten()
}

/// The reverse of [`lsp_range_to_text_range`]: an internal `TextRange`, converted to an LSP
/// `Range` against `text`, in the negotiated `encoding`.
pub(crate) fn text_range_to_lsp_range(
    text: &Text,
    range: lilycore::span::TextRange,
    encoding: PositionEncoding,
) -> Option<Range> {
    let (start, end) = text.line_index().range_to_line_cols(range, encoding)?;
    Some(Range {
        start: line_col_to_lsp_position(start),
        end: line_col_to_lsp_position(end),
    })
}

/// A single LSP `Position`, converted to an internal `TextSize` against `text`.
pub(crate) fn lsp_position_to_offset(
    text: &Text,
    position: Position,
    encoding: PositionEncoding,
) -> Option<lilycore::span::TextSize> {
    text.line_index()
        .line_col_to_offset(lsp_position_to_line_col(position), encoding)
}
