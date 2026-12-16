// SPDX-License-Identifier: MIT OR Apache-2.0

//! The relative <-> absolute conversion code action, against the fake-client harness.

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

/// Applies ASCII-only LSP text edits to `content` — safe here because every fixture in this file
/// is plain ASCII, so an LSP `character` offset and a byte offset coincide.
fn apply_edits(content: &str, mut edits: Vec<lsp_types::TextEdit>) -> String {
    edits.sort_by_key(|e| std::cmp::Reverse((e.range.start.line, e.range.start.character)));
    let lines: Vec<&str> = content.split_inclusive('\n').collect();
    let mut offsets = Vec::with_capacity(lines.len());
    let mut acc = 0usize;
    for line in &lines {
        offsets.push(acc);
        acc += line.len();
    }
    let to_offset =
        |pos: lsp_types::Position| -> usize { offsets[pos.line as usize] + pos.character as usize };

    let mut result = content.to_owned();
    for edit in edits {
        let start = to_offset(edit.range.start);
        let end = to_offset(edit.range.end);
        result.replace_range(start..end, &edit.new_text);
    }
    result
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

#[test]
fn relative_to_absolute_removes_the_wrapper_and_writes_octave_marks() {
    let content = "\\relative c' { c f b }\n";
    let (server, uri) = opened_server(content);

    let actions = code_actions_at(&server, &uri, 0, 16); // inside the body
    let action = actions
        .iter()
        .find(|a| a.title.contains("absolute"))
        .expect("the relative-to-absolute action is offered");
    let edit = action.edit.clone().expect("an edit");
    let edits = edit.changes.unwrap().remove(&uri).unwrap();
    let result = apply_edits(content, edits);
    assert_eq!(result, "{ c' f' b' }\n");
}

#[test]
fn absolute_to_relative_wraps_the_block_and_strips_redundant_marks() {
    // `c' f' b'` written in absolute notation — converting to relative should reproduce exactly
    // `\relative c' { c f b }`'s own nearest-octave placement in reverse: no marks needed on any
    // of the three notes once the reference is established.
    let content = "{ c' f' b' }\n";
    let (server, uri) = opened_server(content);

    let actions = code_actions_at(&server, &uri, 0, 5);
    let action = actions
        .iter()
        .find(|a| a.title.contains("\\relative"))
        .expect("the absolute-to-relative action is offered");
    let edit = action.edit.clone().expect("an edit");
    let edits = edit.changes.unwrap().remove(&uri).unwrap();
    let result = apply_edits(content, edits);
    assert_eq!(result, "\\relative c' { c f b }\n");
}

#[test]
fn relative_to_absolute_to_relative_round_trips_to_the_original() {
    // Converting relative -> absolute -> relative must leave every note's
    // resolved pitch unchanged — proven here by round-tripping back to the exact original text.
    let original = "\\relative c' { c f b e a d g c }\n";
    let (server, uri) = opened_server(original);
    let to_absolute = code_actions_at(&server, &uri, 0, 16)
        .into_iter()
        .find(|a| a.title.contains("absolute"))
        .expect("relative-to-absolute is offered");
    let edits = to_absolute
        .edit
        .unwrap()
        .changes
        .unwrap()
        .remove(&uri)
        .unwrap();
    let absolute_text = apply_edits(original, edits);

    let (server2, uri2) = opened_server(&absolute_text);
    let to_relative = code_actions_at(&server2, &uri2, 0, 2)
        .into_iter()
        .find(|a| a.title.contains("\\relative"))
        .expect("absolute-to-relative is offered");
    let edits2 = to_relative
        .edit
        .unwrap()
        .changes
        .unwrap()
        .remove(&uri2)
        .unwrap();
    let round_tripped = apply_edits(&absolute_text, edits2);
    assert_eq!(round_tripped, original);
}

#[test]
fn a_chord_converts_with_lilyponds_chord_rule() {
    // This action once declined any chord, because it did not model LilyPond's rule that each
    // chord pitch is read against the one before it and the chord's first pitch is the reference
    // after it. `lilyparse::transform` models it, verified against LilyPond 2.26.0
    // (`crates/lilyparse/tests/music_analysis_oracle.rs`), so the conversion is now offered.
    let content = "\\relative c' { c <e g c> f }\n";
    let (server, uri) = opened_server(content);
    let action = code_actions_at(&server, &uri, 0, 16)
        .into_iter()
        .find(|a| a.title.contains("absolute"))
        .expect("the conversion is offered");
    let edits = action.edit.unwrap().changes.unwrap().remove(&uri).unwrap();
    assert_eq!(apply_edits(content, edits), "{ c' <e' g' c''> f' }\n");
}

#[test]
fn a_variable_inside_relative_declines_the_conversion() {
    let content = "mel = { c d }\n\\relative c' { c \\mel }\n";
    let (server, uri) = opened_server(content);
    let actions = code_actions_at(&server, &uri, 1, 16);
    assert!(
        actions.iter().all(|a| !a.title.contains("absolute")),
        "a variable read in the octave mode around it must decline the conversion: {actions:?}"
    );
}
