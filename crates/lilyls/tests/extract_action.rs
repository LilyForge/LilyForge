// SPDX-License-Identifier: MIT OR Apache-2.0

//! Extract/inline variable code actions, against the fake-client harness.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::str::FromStr;

use lilycore::cancel::CancellationToken;
use lilycore::vfs::Vfs;
use lilyls::test_support::{fake_did_open, fake_initialize_params};
use lilyls::{LanguageServer, ServerConfig};

fn opened_server(content: &str) -> (LanguageServer, lsp_types::Uri) {
    let (vfs, fs) = Vfs::in_memory();
    let path = lilycore::vfs::VfsPath::new("/score.ly").unwrap();
    fs.insert_str(path, content);
    let mut server = LanguageServer::new(vfs, ServerConfig::default());
    server.initialize(fake_initialize_params()).unwrap();
    server.initialized();
    let uri = lsp_types::Uri::from_str("file:///score.ly").unwrap();
    server.did_open(fake_did_open(uri.as_str(), content));
    (server, uri)
}

fn code_actions_for(
    server: &LanguageServer,
    uri: &lsp_types::Uri,
    start: (u32, u32),
    end: (u32, u32),
) -> Vec<lsp_types::CodeAction> {
    let token = CancellationToken::new();
    server
        .code_action(
            lsp_types::CodeActionParams {
                text_document: lsp_types::TextDocumentIdentifier { uri: uri.clone() },
                range: lsp_types::Range {
                    start: lsp_types::Position {
                        line: start.0,
                        character: start.1,
                    },
                    end: lsp_types::Position {
                        line: end.0,
                        character: end.1,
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
        .expect("an open document always answers")
        .into_iter()
        .filter_map(|a| match a {
            lsp_types::CodeActionOrCommand::CodeAction(action) => Some(action),
            lsp_types::CodeActionOrCommand::Command(_) => None,
        })
        .collect()
}

#[test]
fn extract_variable_introduces_a_top_level_assignment_and_a_reference() {
    let content = "\\version \"2.24.0\"\n{ c4 d4 }\n";
    let (server, uri) = opened_server(content);

    // Select the whole `{ c4 d4 }` block (line 1, chars 0..9).
    let actions = code_actions_for(&server, &uri, (1, 0), (1, 9));
    let action = actions
        .iter()
        .find(|a| a.title == "Extract variable")
        .expect("extract variable is offered for a real selection");
    let edit = action.edit.clone().expect("an edit");
    let edits = edit.changes.unwrap().remove(&uri).unwrap();
    // The new assignment goes right before the item it came from, which here is the selection
    // itself: the definition and the reference replacing the selection are one edit.
    let written: String = edits.iter().map(|e| e.new_text.as_str()).collect();
    assert_eq!(written, "extracted = { c4 d4 }\n\n\\extracted");
}

#[test]
fn extract_variable_is_not_offered_for_an_empty_selection() {
    let content = "{ c4 d4 }\n";
    let (server, uri) = opened_server(content);
    let actions = code_actions_for(&server, &uri, (0, 2), (0, 2));
    assert!(actions.iter().all(|a| a.title != "Extract variable"));
}

#[test]
fn inline_variable_replaces_the_reference_and_removes_the_definition() {
    let content = "melody = { c4 d4 }\n{ \\melody }\n";
    let (server, uri) = opened_server(content);

    // Cursor on the reference `\melody`.
    let offset = content.find("\\melody").unwrap();
    let (line, character) = line_col_of(content, offset + 2);
    let actions = code_actions_for(&server, &uri, (line, character), (line, character));
    let action = actions
        .iter()
        .find(|a| a.title.contains("Inline variable"))
        .expect("inline variable is offered on a reference to a delimited value");
    assert!(
        action.disabled.is_none(),
        "should not be disabled: {action:?}"
    );
    let edit = action.edit.clone().expect("an edit");
    let edits = edit.changes.unwrap().remove(&uri).unwrap();
    // The reference is replaced with the value, and the definition statement is removed.
    assert!(edits.iter().any(|e| e.new_text == "{ c4 d4 }"));
    assert!(edits.iter().any(|e| e.new_text.is_empty()));
}

fn line_col_of(text: &str, offset: usize) -> (u32, u32) {
    let mut line = 0u32;
    let mut col = 0u32;
    for (index, ch) in text.char_indices() {
        if index == offset {
            break;
        }
        if ch == '\n' {
            line += 1;
            col = 0;
        } else {
            col += 1;
        }
    }
    (line, col)
}
