// SPDX-License-Identifier: MIT OR Apache-2.0

//! Folding ranges and selection ranges — both read straight off the CST, never computed any other
//! way.

use lilycore::cancel::CancellationToken;
use lilyparse::syntax::{SyntaxKind, SyntaxNode};

use crate::negotiate;
use crate::server::LanguageServer;

impl LanguageServer {
    /// Every block-shaped construct — `lilyparse::fmt::is_breakable_container`'s own list, which
    /// covers every foldable block (`{ }`, `<< >>`, `\score`/`\book`/`\header`/`\layout`/ `\paper`,
    /// a markup's own braces) — plus every multi-line comment. A construct that fits on one line is
    /// not returned: folding a single line hides nothing.
    #[must_use]
    #[allow(clippy::needless_pass_by_value)]
    pub fn folding_range(
        &self,
        params: lsp_types::FoldingRangeParams,
    ) -> Option<Vec<lsp_types::FoldingRange>> {
        let encoding = self.position_encoding()?;
        let path = negotiate::uri_to_vfs_path(&params.text_document.uri).ok()?;
        let file = self.workspace.vfs().existing_file_id(&path)?;
        if !self.documents.contains_key(&file) {
            return None;
        }

        let text = self.workspace.vfs().contents(file).ok()?;
        let token = CancellationToken::new();
        let snapshot = self.host.snapshot();
        let parse = snapshot.parse(file, &token)?;
        let root = parse.syntax();

        let mut ranges = Vec::new();
        collect_folding_ranges(&root, &text, encoding, &mut ranges);
        Some(ranges)
    }

    /// The ancestor chain from each requested position's own token up to the document root, via
    /// repeated [`lilyparse::syntax::SyntaxNode::parent`] — the CST already provides exactly this
    /// chain, so this is close to free and computed no other way.
    #[must_use]
    #[allow(clippy::needless_pass_by_value)]
    pub fn selection_range(
        &self,
        params: lsp_types::SelectionRangeParams,
    ) -> Option<Vec<lsp_types::SelectionRange>> {
        let encoding = self.position_encoding()?;
        let path = negotiate::uri_to_vfs_path(&params.text_document.uri).ok()?;
        let file = self.workspace.vfs().existing_file_id(&path)?;
        if !self.documents.contains_key(&file) {
            return None;
        }

        let text = self.workspace.vfs().contents(file).ok()?;
        let token = CancellationToken::new();
        let snapshot = self.host.snapshot();
        let parse = snapshot.parse(file, &token)?;
        let root = parse.syntax();

        params
            .positions
            .into_iter()
            .map(|position| {
                let offset = negotiate::lsp_position_to_offset(&text, position, encoding)?;
                let hovered = crate::cst::token_at_offset(&root, offset)?;
                selection_chain(hovered.parent()?, &text, encoding, hovered.text_range())
            })
            .collect()
    }
}

/// Every block-shaped construct and multi-line comment under `node`, in document order,
/// depth-first — `descendants()` is already depth-first pre-order, so no separate sort is needed.
fn collect_folding_ranges(
    node: &SyntaxNode,
    text: &lilycore::text::Text,
    encoding: lilycore::text::PositionEncoding,
    out: &mut Vec<lsp_types::FoldingRange>,
) {
    for descendant in node.descendants() {
        let kind = descendant.kind();
        let is_comment = matches!(
            kind,
            SyntaxKind::BlockComment
                | SyntaxKind::UnterminatedBlockComment
                | SyntaxKind::SchemeBlockComment
                | SyntaxKind::UnterminatedSchemeBlockComment
        );
        if !lilyparse::fmt::is_breakable_container(kind) && !is_comment {
            continue;
        }
        let Some(range) =
            negotiate::text_range_to_lsp_range(text, descendant.text_range(), encoding)
        else {
            continue;
        };
        if range.start.line == range.end.line {
            continue;
        }
        out.push(lsp_types::FoldingRange {
            start_line: range.start.line,
            start_character: Some(range.start.character),
            end_line: range.end.line,
            end_character: Some(range.end.character),
            kind: is_comment.then_some(lsp_types::FoldingRangeKind::Comment),
            collapsed_text: None,
        });
    }
}

/// The [`lsp_types::SelectionRange`] chain from `innermost` (already known, the requested
/// position's own token range) up through every ancestor of `start`, ending at the document root.
fn selection_chain(
    start: SyntaxNode,
    text: &lilycore::text::Text,
    encoding: lilycore::text::PositionEncoding,
    innermost: lilycore::span::TextRange,
) -> Option<lsp_types::SelectionRange> {
    let mut ranges: Vec<lilycore::span::TextRange> = vec![innermost];
    let mut current = Some(start);
    while let Some(node) = current {
        let range = node.text_range();
        if ranges.last() != Some(&range) {
            ranges.push(range);
        }
        current = node.parent();
    }

    // Build from the outermost ancestor inward, so each step's `parent` is already constructed.
    let mut chain: Option<lsp_types::SelectionRange> = None;
    for range in ranges.into_iter().rev() {
        let lsp_range = negotiate::text_range_to_lsp_range(text, range, encoding)?;
        chain = Some(lsp_types::SelectionRange {
            range: lsp_range,
            parent: chain.map(Box::new),
        });
    }
    chain
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use lilycore::vfs::{Vfs, VfsPath};

    use super::*;
    use crate::server::ServerConfig;
    use crate::test_support;

    fn opened_server(content: &str) -> (LanguageServer, lsp_types::Uri) {
        let (vfs, fs) = Vfs::in_memory();
        let path = VfsPath::new("/score.ly").unwrap();
        fs.insert_str(path.clone(), content);
        let mut server = LanguageServer::new(vfs, ServerConfig::default());
        server
            .initialize(test_support::fake_initialize_params())
            .unwrap();
        server.initialized();
        let uri = negotiate::vfs_path_to_uri(&path).unwrap();
        server.did_open(test_support::fake_did_open(uri.as_str(), content));
        (server, uri)
    }

    #[test]
    fn a_multiline_score_block_is_foldable() {
        let content = "\\score {\n  { c4 d4 }\n}\n";
        let (server, uri) = opened_server(content);
        let ranges = server
            .folding_range(lsp_types::FoldingRangeParams {
                text_document: lsp_types::TextDocumentIdentifier { uri },
                work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
                partial_result_params: lsp_types::PartialResultParams::default(),
            })
            .expect("an open document always answers");
        assert!(
            ranges.iter().any(|r| r.start_line == 0 && r.end_line == 2),
            "the \\score block itself should fold: {ranges:?}"
        );
    }

    #[test]
    fn a_single_line_block_does_not_fold() {
        let content = "{ c4 d4 }\n";
        let (server, uri) = opened_server(content);
        let ranges = server
            .folding_range(lsp_types::FoldingRangeParams {
                text_document: lsp_types::TextDocumentIdentifier { uri },
                work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
                partial_result_params: lsp_types::PartialResultParams::default(),
            })
            .expect("an open document always answers");
        assert!(ranges.is_empty());
    }

    #[test]
    fn selection_range_grows_from_the_note_outward() {
        let content = "{ c4 d4 }\n";
        let (server, uri) = opened_server(content);
        let ranges = server
            .selection_range(lsp_types::SelectionRangeParams {
                text_document: lsp_types::TextDocumentIdentifier { uri },
                positions: vec![lsp_types::Position {
                    line: 0,
                    character: 2,
                }],
                work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
                partial_result_params: lsp_types::PartialResultParams::default(),
            })
            .expect("an open document always answers");
        assert_eq!(ranges.len(), 1);
        let innermost = &ranges[0];
        // The chain must grow: the innermost token's range is contained in its parent's.
        let parent = innermost.parent.as_ref().expect("a token has a parent");
        assert!(parent.range.start <= innermost.range.start);
        assert!(parent.range.end >= innermost.range.end);
        assert!(
            parent.range.start < innermost.range.start || parent.range.end > innermost.range.end
        );
    }
}
