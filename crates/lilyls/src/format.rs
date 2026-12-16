// SPDX-License-Identifier: MIT OR Apache-2.0

//! Formatting — thin wrappers over `lilyparse::fmt`, never a second formatting engine.
//!
//! Every method here does exactly three things: resolve the document and its current parse, ask
//! `lilyparse::fmt::format`/`format_range` for the answer, and translate the result through
//! [`crate::negotiate`]'s position-encoding boundary. None of the actual formatting *decisions*
//! (what is breakable, how width wrapping works, what idempotence means) belong here — see
//! `docs/FORMATTING.md`.
//!
//! # Merging `FormattingOptions` with a config layer
//!
//! The request's `FormattingOptions` are merged with a configuration layer, and the request wins.
//! `lilycore::config::CoreConfig` carries only what `lilycore` itself needs, and `LanguageServer`
//! holds no config-file state of its own. Wiring a full per-workspace `lilyforge.toml` `[format]`
//! section through `LanguageServer` is a real, additive follow-up (a new `FormatConfig` resolved
//! via `lilycore::config::resolve`, and a place on `LanguageServer` to hold the resolution) that
//! has not been done, since it would mean growing `LanguageServer`'s own state for every feature
//! this crate might eventually want a config layer for, not just formatting. The "config layer"
//! implemented here is therefore [`FormatOptions::default`] — request options always win over it,
//! satisfying the precedence rule even though the default side of it is not yet file-configurable.

use lilycore::cancel::CancellationToken;
use lilycore::span::TextRange;
use lilyparse::fmt::{format, format_range, FormatOptions};

use crate::negotiate;
use crate::server::LanguageServer;

impl LanguageServer {
    /// The whole document, canonically reformatted, as a single edit — or `None` for a document
    /// that is not open or an already-cancelled `token`. Never fails on a malformed document:
    /// `lilyparse::fmt::format` renders error nodes verbatim, so even a file with parse errors gets
    /// a best-effort formatting response, independent of whatever diagnostics the server already
    /// surfaces for the same file.
    #[must_use]
    #[allow(clippy::needless_pass_by_value)] // matches `lilyls`'s established API shape.
    pub fn formatting(
        &self,
        params: lsp_types::DocumentFormattingParams,
        token: &CancellationToken,
    ) -> Option<Vec<lsp_types::TextEdit>> {
        let encoding = self.position_encoding()?;
        let path = negotiate::uri_to_vfs_path(&params.text_document.uri).ok()?;
        let file = self.workspace.vfs().existing_file_id(&path)?;
        if !self.documents.contains_key(&file) {
            return None;
        }
        token.check().ok()?;

        let text = self.workspace.vfs().contents(file).ok()?;
        let snapshot = self.host.snapshot();
        let parse = snapshot.parse(file, token)?;
        token.check().ok()?;

        let options = merge_format_options(&params.options);
        let formatted = format(&parse, &options);
        let document_range = whole_document(&text);
        let current = text.slice(document_range)?;
        if formatted == current {
            return Some(Vec::new());
        }

        let whole_range = negotiate::text_range_to_lsp_range(&text, document_range, encoding)?;
        Some(vec![lsp_types::TextEdit {
            range: whole_range,
            new_text: formatted,
        }])
    }

    /// Reformats only `params.range`, extended to the smallest enclosing renderable unit —
    /// exactly `lilyparse::fmt::format_range`'s own contract, unchanged.
    #[must_use]
    #[allow(clippy::needless_pass_by_value)]
    pub fn range_formatting(
        &self,
        params: lsp_types::DocumentRangeFormattingParams,
        token: &CancellationToken,
    ) -> Option<Vec<lsp_types::TextEdit>> {
        let encoding = self.position_encoding()?;
        let path = negotiate::uri_to_vfs_path(&params.text_document.uri).ok()?;
        let file = self.workspace.vfs().existing_file_id(&path)?;
        if !self.documents.contains_key(&file) {
            return None;
        }
        token.check().ok()?;

        let text = self.workspace.vfs().contents(file).ok()?;
        let requested_range = negotiate::lsp_range_to_text_range(&text, params.range, encoding)?;
        let snapshot = self.host.snapshot();
        let parse = snapshot.parse(file, token)?;
        token.check().ok()?;

        let options = merge_format_options(&params.options);
        let edits = format_range(&parse, requested_range, &options);
        edits_to_lsp(&text, &edits, encoding)
    }

    /// Reformats only the smallest enclosing construct just completed at the edit position —
    /// `format_range` given an empty range at that position, which its own "extend to the
    /// smallest enclosing renderable unit" rule turns into exactly the right scope. Never
    /// reformats the whole document on a single keystroke.
    #[must_use]
    #[allow(clippy::needless_pass_by_value)]
    pub fn on_type_formatting(
        &self,
        params: lsp_types::DocumentOnTypeFormattingParams,
        token: &CancellationToken,
    ) -> Option<Vec<lsp_types::TextEdit>> {
        let encoding = self.position_encoding()?;
        let tdp = &params.text_document_position;
        let path = negotiate::uri_to_vfs_path(&tdp.text_document.uri).ok()?;
        let file = self.workspace.vfs().existing_file_id(&path)?;
        if !self.documents.contains_key(&file) {
            return None;
        }
        token.check().ok()?;

        let text = self.workspace.vfs().contents(file).ok()?;
        let offset = negotiate::lsp_position_to_offset(&text, tdp.position, encoding)?;
        let snapshot = self.host.snapshot();
        let parse = snapshot.parse(file, token)?;
        token.check().ok()?;

        let options = merge_format_options(&params.options);
        let edits = format_range(&parse, TextRange::empty(offset), &options);
        edits_to_lsp(&text, &edits, encoding)
    }
}

/// The trigger characters `apps/lilyls-server` should register `onTypeFormattingProvider` with:
/// the closing brace of a block (the point at which a just-completed construct is worth
/// reformatting), and a newline — `docs/FORMATTING.md`'s intentional-break rule makes line breaks
/// meaningful to this formatter's output, so re-running it right after one is inserted keeps a
/// user's in-progress line canonical without waiting for a whole-document format.
pub(crate) const ON_TYPE_FORMATTING_TRIGGERS: (&str, &[&str]) = ("}", &["\n"]);

/// The request's own [`lsp_types::FormattingOptions`], merged with the default `FormatOptions` —
/// see this module's own documentation for what "the config layer" means today. Only `tab_size`
/// maps onto anything `FormatOptions` has (`indent_width`); `insert_spaces` has no corresponding
/// knob, since `lilyparse::fmt` always renders indentation as spaces (`docs/FORMATTING.md` §3).
fn merge_format_options(options: &lsp_types::FormattingOptions) -> FormatOptions {
    let mut merged = FormatOptions::default();
    if options.tab_size > 0 {
        merged.indent_width = options.tab_size;
    }
    merged
}

/// The full span of `text`, `0..len`. `TextRange::new` only fails when `start > end`, which
/// cannot happen here since both endpoints come from the same document.
#[allow(clippy::expect_used)]
fn whole_document(text: &lilycore::text::Text) -> TextRange {
    TextRange::new(0.into(), text.len()).expect("0 <= text.len() always holds")
}

/// [`lilycore::text::TextEdits`], converted through the negotiated position encoding — the one
/// conversion every formatting method that calls `format_range` shares.
fn edits_to_lsp(
    text: &lilycore::text::Text,
    edits: &lilycore::text::TextEdits,
    encoding: lilycore::text::PositionEncoding,
) -> Option<Vec<lsp_types::TextEdit>> {
    edits
        .iter()
        .map(|edit| {
            let range = negotiate::text_range_to_lsp_range(text, edit.range, encoding)?;
            Some(lsp_types::TextEdit {
                range,
                new_text: edit.new_text.clone(),
            })
        })
        .collect()
}
