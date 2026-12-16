// SPDX-License-Identifier: MIT OR Apache-2.0

//! The move-`\override`-into-`\layout` code action, against the fake-client harness.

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

fn code_actions_at(
    server: &LanguageServer,
    uri: &lsp_types::Uri,
    line: u32,
    character: u32,
) -> Vec<lsp_types::CodeAction> {
    let token = CancellationToken::new();
    server
        .code_action(
            lsp_types::CodeActionParams {
                text_document: lsp_types::TextDocumentIdentifier { uri: uri.clone() },
                range: lsp_types::Range {
                    start: lsp_types::Position { line, character },
                    end: lsp_types::Position { line, character },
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

#[test]
fn a_single_instance_override_moves_into_a_new_layout_block() {
    let content =
        "\\score {\n  \\new Staff {\n    \\override NoteHead.color = #red\n    c4\n  }\n}\n";
    let (server, uri) = opened_server(content);

    let offset = content.find("\\override").unwrap() + 2;
    let (line, character) = line_col_of(content, offset);
    let actions = code_actions_at(&server, &uri, line, character);
    let action = actions
        .iter()
        .find(|a| a.title.starts_with("Move \\override"))
        .expect("move-override is offered for a single-instance context type");

    let edit = action.edit.clone().expect("an edit");
    let edits = edit.changes.unwrap().remove(&uri).unwrap();
    // One edit removes the original statement (empty replacement), one inserts the \layout block.
    assert_eq!(edits.len(), 2);
    assert!(edits.iter().any(|e| e.new_text.is_empty()));
    let inserted = edits
        .iter()
        .find(|e| !e.new_text.is_empty())
        .expect("the insertion edit");
    assert!(inserted.new_text.contains("\\layout"));
    assert!(inserted.new_text.contains("\\context"));
    assert!(inserted.new_text.contains("\\Staff"));
    assert!(inserted
        .new_text
        .contains("\\override NoteHead.color = #red"));
}

#[test]
fn an_ambiguous_context_type_declines() {
    let content = "\\score {\n  <<\n  \\new Staff {\n    \\override NoteHead.color = #red\n    c4\n  }\n  \\new Staff { d4 }\n  >>\n}\n";
    let (server, uri) = opened_server(content);
    let offset = content.find("\\override").unwrap() + 2;
    let (line, character) = line_col_of(content, offset);
    let actions = code_actions_at(&server, &uri, line, character);
    assert!(
        actions
            .iter()
            .all(|a| !a.title.starts_with("Move \\override")),
        "two Staff instances makes the move ambiguous: {actions:?}"
    );
}

#[test]
fn an_existing_layout_block_declines() {
    let content = "\\score {\n  \\new Staff {\n    \\override NoteHead.color = #red\n    c4\n  }\n  \\layout { }\n}\n";
    let (server, uri) = opened_server(content);
    let offset = content.find("\\override").unwrap() + 2;
    let (line, character) = line_col_of(content, offset);
    let actions = code_actions_at(&server, &uri, line, character);
    assert!(
        actions
            .iter()
            .all(|a| !a.title.starts_with("Move \\override")),
        "an existing \\layout block needs real merging, not a guess: {actions:?}"
    );
}
