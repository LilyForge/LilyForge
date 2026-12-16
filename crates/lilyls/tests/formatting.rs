// SPDX-License-Identifier: MIT OR Apache-2.0

//! Formatting, against the fake-client harness — no transport, the same discipline
//! (`tests/fake_client.rs`'s own header comment applies here too).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::str::FromStr;

use lilycore::cancel::CancellationToken;
use lilycore::vfs::Vfs;
use lilyls::test_support::{fake_did_open, fake_initialize_params};
use lilyls::{LanguageServer, ServerConfig};

fn new_server() -> LanguageServer {
    let (vfs, _fs) = Vfs::in_memory();
    let mut server = LanguageServer::new(vfs, ServerConfig::default());
    server.initialize(fake_initialize_params()).unwrap();
    server.initialized();
    server
}

fn open(server: &mut LanguageServer, uri: &str, text: &str) {
    server.did_open(fake_did_open(uri, text));
}

fn uri(raw: &str) -> lsp_types::Uri {
    lsp_types::Uri::from_str(raw).unwrap()
}

fn document_formatting_params(raw_uri: &str) -> lsp_types::DocumentFormattingParams {
    lsp_types::DocumentFormattingParams {
        text_document: lsp_types::TextDocumentIdentifier { uri: uri(raw_uri) },
        options: lsp_types::FormattingOptions {
            tab_size: 2,
            insert_spaces: true,
            properties: std::collections::HashMap::new(),
            trim_trailing_whitespace: None,
            insert_final_newline: None,
            trim_final_newlines: None,
        },
        work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
    }
}

#[test]
fn formatting_a_malformed_document_still_reflows_whitespace() {
    let mut server = new_server();
    let source = "\\version \"2.24.0\"\n{   c'4    d'4  e'4   f'4 }\n";
    open(&mut server, "file:///score.ly", source);

    let token = CancellationToken::new();
    let edits = server
        .formatting(document_formatting_params("file:///score.ly"), &token)
        .expect("an open document always has a formatting result");
    assert_eq!(edits.len(), 1, "whole-document formatting is one edit");

    // AC-1: identical to calling `lilyparse::fmt::format` directly.
    let text = lilycore::text::Text::from_str(source).unwrap();
    let parsed = lilyparse::parser::parse(&text);
    let expected = lilyparse::fmt::format(&parsed, &lilyparse::fmt::FormatOptions::default());
    assert_eq!(edits[0].new_text, expected);
}

#[test]
fn an_already_canonical_document_produces_no_edits() {
    let mut server = new_server();
    let source = "\\version \"2.24.0\"\n{ c'4 d'4 e'4 f'4 }\n";
    let canonical = {
        let text = lilycore::text::Text::from_str(source).unwrap();
        let parsed = lilyparse::parser::parse(&text);
        lilyparse::fmt::format(&parsed, &lilyparse::fmt::FormatOptions::default())
    };
    open(&mut server, "file:///score.ly", &canonical);

    let token = CancellationToken::new();
    let edits = server
        .formatting(document_formatting_params("file:///score.ly"), &token)
        .expect("an open document always has a formatting result");
    assert!(edits.is_empty(), "no edits when already canonical");
}

#[test]
fn formatting_a_document_that_was_never_opened_is_none() {
    let server = new_server();
    let token = CancellationToken::new();
    assert!(server
        .formatting(
            document_formatting_params("file:///never-opened.ly"),
            &token
        )
        .is_none());
}

#[test]
fn range_formatting_extends_to_the_smallest_enclosing_unit() {
    let mut server = new_server();
    let source = "\\version \"2.24.0\"\n{ c'4     d'4 }\n";
    open(&mut server, "file:///score.ly", source);

    // A zero-width range in the middle of the excess whitespace.
    let params = lsp_types::DocumentRangeFormattingParams {
        text_document: lsp_types::TextDocumentIdentifier {
            uri: uri("file:///score.ly"),
        },
        range: lsp_types::Range {
            start: lsp_types::Position {
                line: 1,
                character: 8,
            },
            end: lsp_types::Position {
                line: 1,
                character: 8,
            },
        },
        options: lsp_types::FormattingOptions {
            tab_size: 2,
            insert_spaces: true,
            properties: std::collections::HashMap::new(),
            trim_trailing_whitespace: None,
            insert_final_newline: None,
            trim_final_newlines: None,
        },
        work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
    };

    let token = CancellationToken::new();
    let edits = server
        .range_formatting(params, &token)
        .expect("an open document always has a range-formatting result");
    assert!(
        !edits.is_empty(),
        "the excess whitespace must be rewritten by at least one edit"
    );
    for edit in &edits {
        assert!(
            !edit.new_text.contains("    "),
            "the rewritten unit must not still contain the original excess whitespace"
        );
    }
}

#[test]
fn on_type_formatting_after_a_closing_brace_reformats_only_that_block() {
    let mut server = new_server();
    let source = "\\version \"2.24.0\"\n{   c'4 }\n";
    open(&mut server, "file:///score.ly", source);

    let params = lsp_types::DocumentOnTypeFormattingParams {
        text_document_position: lsp_types::TextDocumentPositionParams {
            text_document: lsp_types::TextDocumentIdentifier {
                uri: uri("file:///score.ly"),
            },
            position: lsp_types::Position {
                line: 1,
                character: 8,
            },
        },
        ch: "}".to_owned(),
        options: lsp_types::FormattingOptions {
            tab_size: 2,
            insert_spaces: true,
            properties: std::collections::HashMap::new(),
            trim_trailing_whitespace: None,
            insert_final_newline: None,
            trim_final_newlines: None,
        },
    };

    let token = CancellationToken::new();
    let edits = server
        .on_type_formatting(params, &token)
        .expect("an open document always has an on-type-formatting result");
    assert!(!edits.is_empty());
}
