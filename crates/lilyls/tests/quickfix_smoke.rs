// SPDX-License-Identifier: MIT OR Apache-2.0

//! Quick-fix code actions, against the fake-client harness.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::str::FromStr;

use lilycore::cancel::CancellationToken;
use lilycore::vfs::Vfs;
use lilyls::test_support::{fake_did_open, fake_initialize_params};
use lilyls::{LanguageServer, ServerConfig};

#[test]
fn missing_version_offers_a_machine_applicable_quick_fix() {
    let (vfs, _fs) = Vfs::in_memory();
    let mut server = LanguageServer::new(vfs, ServerConfig::default());
    server.initialize(fake_initialize_params()).unwrap();
    server.initialized();

    let content = "{ c4 }\n";
    let uri = lsp_types::Uri::from_str("file:///score.ly").unwrap();
    server.did_open(fake_did_open(uri.as_str(), content));

    let token = CancellationToken::new();
    let actions = server
        .code_action(
            lsp_types::CodeActionParams {
                text_document: lsp_types::TextDocumentIdentifier { uri },
                range: lsp_types::Range {
                    start: lsp_types::Position {
                        line: 0,
                        character: 0,
                    },
                    end: lsp_types::Position {
                        line: 0,
                        character: 0,
                    },
                },
                context: lsp_types::CodeActionContext {
                    diagnostics: Vec::new(),
                    only: None,
                    trigger_kind: None,
                },
                work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
                partial_result_params: lsp_types::PartialResultParams::default(),
            },
            &token,
        )
        .expect("an open document always answers");

    let quickfixes: Vec<_> = actions
        .into_iter()
        .filter_map(|a| match a {
            lsp_types::CodeActionOrCommand::CodeAction(action) => Some(action),
            lsp_types::CodeActionOrCommand::Command(_) => None,
        })
        .collect();
    assert!(
        !quickfixes.is_empty(),
        "expected at least the missing-\\version quick fix"
    );
    let version_fix = quickfixes
        .iter()
        .find(|a| a.title.contains("version"))
        .expect("a missing-version quick fix");
    assert_eq!(version_fix.is_preferred, Some(true));
    assert!(version_fix.edit.is_some());
}

#[test]
fn an_outdated_version_offers_a_convert_ly_command() {
    let (vfs, _fs) = Vfs::in_memory();
    let mut server = LanguageServer::new(vfs, ServerConfig::default());
    server.initialize(fake_initialize_params()).unwrap();
    server.initialized();

    let content = "\\version \"2.20.0\"\n{ c4 }\n";
    let uri = lsp_types::Uri::from_str("file:///score.ly").unwrap();
    server.did_open(fake_did_open(uri.as_str(), content));

    let token = CancellationToken::new();
    let actions = server
        .code_action(
            lsp_types::CodeActionParams {
                text_document: lsp_types::TextDocumentIdentifier { uri },
                range: lsp_types::Range {
                    start: lsp_types::Position {
                        line: 0,
                        character: 10,
                    },
                    end: lsp_types::Position {
                        line: 0,
                        character: 10,
                    },
                },
                context: lsp_types::CodeActionContext {
                    diagnostics: Vec::new(),
                    only: None,
                    trigger_kind: None,
                },
                work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
                partial_result_params: lsp_types::PartialResultParams::default(),
            },
            &token,
        )
        .expect("an open document always answers");

    let commands: Vec<_> = actions
        .into_iter()
        .filter_map(|a| match a {
            lsp_types::CodeActionOrCommand::CodeAction(action) => Some(action),
            lsp_types::CodeActionOrCommand::Command(_) => None,
        })
        .filter(|action| {
            action
                .command
                .as_ref()
                .is_some_and(|c| c.command == lilyls::CONVERT_LY_COMMAND)
        })
        .collect();
    assert_eq!(commands.len(), 1, "expected exactly one convert-ly action");
}
