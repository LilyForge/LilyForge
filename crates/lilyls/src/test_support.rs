// SPDX-License-Identifier: MIT OR Apache-2.0

//! Fake-client construction helpers, shared by this crate's own doctest and its `tests/` suite.
//!
//! Nothing here is part of this crate's public contract — it is `#[doc(hidden)]` and exists only so
//! the doctest in `lib.rs` and the integration tests under `tests/` do not each hand-roll the same
//! `lsp_types` boilerplate. A real client (`apps/lilyls-server`) constructs these values from the
//! wire, not from these functions.
//!
//! Every literal `uri` argument here is a constant string a caller wrote by hand — a malformed one
//! is a bug in the test that wrote it, not a runtime failure mode this crate must handle, so
//! `.expect()` on parsing it is the correct behaviour, not a policy this module apologises for.

#![allow(clippy::expect_used, clippy::missing_panics_doc)]

use std::str::FromStr;

/// A minimal `initialize` request: no workspace folders, no stated position-encoding preference
/// (so negotiation falls back to the mandatory `utf-16`).
#[must_use]
pub fn fake_initialize_params() -> lsp_types::InitializeParams {
    #[allow(deprecated)]
    lsp_types::InitializeParams {
        process_id: None,
        root_path: None,
        root_uri: None,
        initialization_options: None,
        capabilities: lsp_types::ClientCapabilities::default(),
        trace: None,
        workspace_folders: None,
        client_info: None,
        locale: None,
        work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
    }
}

/// An `initialize` request naming `root` as the (only) workspace folder, and declaring `encodings`
/// as the client's `positionEncodings` preference in that order.
#[must_use]
pub fn fake_initialize_params_with_root(
    root: &str,
    encodings: &[lsp_types::PositionEncodingKind],
) -> lsp_types::InitializeParams {
    let mut params = fake_initialize_params();
    let uri = lsp_types::Uri::from_str(root).expect("valid file:// URI");
    params.workspace_folders = Some(vec![lsp_types::WorkspaceFolder {
        uri,
        name: "root".to_owned(),
    }]);
    params.capabilities.general = Some(lsp_types::GeneralClientCapabilities {
        position_encodings: (!encodings.is_empty()).then(|| encodings.to_vec()),
        ..Default::default()
    });
    params
}

/// A `textDocument/didOpen` notification opening `uri` with `text` as its full content.
#[must_use]
pub fn fake_did_open(uri: &str, text: &str) -> lsp_types::DidOpenTextDocumentParams {
    lsp_types::DidOpenTextDocumentParams {
        text_document: lsp_types::TextDocumentItem {
            uri: lsp_types::Uri::from_str(uri).expect("valid file:// URI"),
            language_id: "lilypond".to_owned(),
            version: 1,
            text: text.to_owned(),
        },
    }
}

/// A `textDocument/didChange` notification replacing `uri`'s whole content with `text`, at
/// `version`.
#[must_use]
pub fn fake_did_change_whole(
    uri: &str,
    version: i32,
    text: &str,
) -> lsp_types::DidChangeTextDocumentParams {
    lsp_types::DidChangeTextDocumentParams {
        text_document: lsp_types::VersionedTextDocumentIdentifier {
            uri: lsp_types::Uri::from_str(uri).expect("valid file:// URI"),
            version,
        },
        content_changes: vec![lsp_types::TextDocumentContentChangeEvent {
            range: None,
            range_length: None,
            text: text.to_owned(),
        }],
    }
}

/// A `textDocument/didChange` notification with one range-based (incremental) edit.
#[must_use]
pub fn fake_did_change_range(
    uri: &str,
    version: i32,
    range: lsp_types::Range,
    text: &str,
) -> lsp_types::DidChangeTextDocumentParams {
    lsp_types::DidChangeTextDocumentParams {
        text_document: lsp_types::VersionedTextDocumentIdentifier {
            uri: lsp_types::Uri::from_str(uri).expect("valid file:// URI"),
            version,
        },
        content_changes: vec![lsp_types::TextDocumentContentChangeEvent {
            range: Some(range),
            range_length: None,
            text: text.to_owned(),
        }],
    }
}
