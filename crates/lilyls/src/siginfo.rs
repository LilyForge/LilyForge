// SPDX-License-Identifier: MIT OR Apache-2.0

//! Signature help, from [`BuiltinDb`](lilyparse::builtins::BuiltinDb)'s arity and predicate data —
//! degrading to nothing for a call `BuiltinDb` has no entry for, consistent with every other place
//! this crate draws that exact line (`hover.rs`, `completion.rs`).
//!
//! # A gap this module found, now fixed at the root
//!
//! `crate::db::queries::compute_parse` (`lilyparse`) used to always call the builtin-less
//! `lilyparse::parser::parse`, never `parse_with_builtins` — `AnalysisHost`/`Snapshot` construction
//! had no seam for a `BuiltinDb` at all. `MusicFunctionCall`'s arity handling never depended on
//! this (`\clef "treble"` attaches `"treble"` as a real child, verified empirically), but
//! `MarkupCommandCall`'s does: every markup command parsed with **zero** arguments attached
//! (`crate::parser::markup::Parser::markup_arity`'s fallback with no `BuiltinDb`), so a cursor
//! positioned *inside* a markup command's argument never found that command as an ancestor at all —
//! no structural link to walk up through. Found while building this module; fixed by
//! `lilyparse::db::AnalysisHost::set_builtin_db_version` (`crate::server::new_analysis_host` calls
//! it with [`crate::server::builtin_db`]'s version for every `LanguageServer`), which this module's
//! own `tests::a_known_markup_command_reports_its_signature_inside_its_own_argument` test proves
//! directly.
//!
//! That fix has its own documented limits — `AnalysisHost::set_builtin_db_version`'s own rustdoc
//! covers exactly which of this crate's parses stay builtin-aware and which can still revert —
//! but they apply to every query this crate answers alike, not specifically to signature help, so
//! they are not restated here.

use lilycore::cancel::CancellationToken;
use lilyparse::ast::{AstNode, MarkupCommandCall, MusicFunctionCall};
use lilyparse::syntax::{SyntaxElement, SyntaxNode};

use crate::cst::token_at_offset;
use crate::negotiate;
use crate::server::LanguageServer;

impl LanguageServer {
    /// `None` for a document that is not open, a position outside any music-function or markup-
    /// command call, or a call whose name `BuiltinDb` has no entry for.
    #[must_use]
    #[allow(clippy::needless_pass_by_value)]
    pub fn signature_help(
        &self,
        params: lsp_types::SignatureHelpParams,
    ) -> Option<lsp_types::SignatureHelp> {
        let encoding = self.position_encoding()?;
        let tdp = &params.text_document_position_params;
        let path = negotiate::uri_to_vfs_path(&tdp.text_document.uri).ok()?;
        let file = self.workspace.vfs().existing_file_id(&path)?;
        if !self.documents.contains_key(&file) {
            return None;
        }

        let text = self.workspace.vfs().contents(file).ok()?;
        let offset = negotiate::lsp_position_to_offset(&text, tdp.position, encoding)?;
        let token = CancellationToken::new();
        let snapshot = self.host.snapshot();
        let parse = snapshot.parse(file, &token)?;
        let root = parse.syntax();
        let hovered = token_at_offset(&root, offset)?;
        let db = crate::server::builtin_db_for_text(&text);

        let mut current = hovered.parent();
        while let Some(node) = current {
            if let Some(help) = call_signature_help(&node, offset, db) {
                return Some(help);
            }
            current = node.parent();
        }
        None
    }
}

fn call_signature_help(
    node: &SyntaxNode,
    offset: lilycore::span::TextSize,
    db: &lilyparse::builtins::BuiltinDb,
) -> Option<lsp_types::SignatureHelp> {
    if let Some(call) = MarkupCommandCall::cast(node.clone()) {
        let name = call.name()?;
        let info = db.markup_command(name.text().trim_start_matches('\\'))?;
        let active = active_argument_index(call.arguments(), offset);
        return Some(build_signature_help(
            name.text(),
            &info.argument_predicates,
            active,
            db.version(),
            &crate::help::HelpTarget::docs_symbol(name.text()),
        ));
    }
    if let Some(call) = MusicFunctionCall::cast(node.clone()) {
        let name = call.name()?;
        let info = db.music_function(name.text().trim_start_matches('\\'))?;
        let active = active_argument_index(call.arguments(), offset);
        return Some(build_signature_help(
            name.text(),
            &info.argument_predicates,
            active,
            db.version(),
            &crate::help::HelpTarget::docs_symbol(name.text()),
        ));
    }
    None
}

/// The index of whichever argument `offset` falls in — the first one that has not yet ended —
/// or the last argument's index if `offset` is past all of them (still "inside" the call, in its
/// trailing position), or `0` for a call with no arguments at all.
fn active_argument_index(
    arguments: impl Iterator<Item = SyntaxElement>,
    offset: lilycore::span::TextSize,
) -> u32 {
    let mut last_index = 0u32;
    for (index, element) in arguments.enumerate() {
        last_index = u32::try_from(index).unwrap_or(u32::MAX);
        if offset <= element.text_range().end() {
            return last_index;
        }
    }
    last_index
}

fn build_signature_help(
    name: &str,
    argument_predicates: &[String],
    active_parameter: u32,
    version: lilyparse::builtins::BuiltinDbVersion,
    target: &crate::help::HelpTarget,
) -> lsp_types::SignatureHelp {
    let parameters: Vec<lsp_types::ParameterInformation> = argument_predicates
        .iter()
        .map(|predicate| lsp_types::ParameterInformation {
            label: lsp_types::ParameterLabel::Simple(predicate.clone()),
            documentation: None,
        })
        .collect();
    let label = format!(
        "{name} {}",
        argument_predicates
            .iter()
            .map(|predicate| format!("<{predicate}>"))
            .collect::<Vec<_>>()
            .join(" ")
    );
    let link = target.markdown_link("Open full documentation");
    let documentation = if link.is_empty() {
        format!("LilyPond {version}")
    } else {
        format!("{link} · LilyPond {version}")
    };
    lsp_types::SignatureHelp {
        signatures: vec![lsp_types::SignatureInformation {
            label,
            documentation: Some(lsp_types::Documentation::MarkupContent(
                lsp_types::MarkupContent {
                    kind: lsp_types::MarkupKind::Markdown,
                    value: documentation,
                },
            )),
            parameters: (!parameters.is_empty()).then_some(parameters),
            active_parameter: Some(
                active_parameter
                    .min(u32::try_from(argument_predicates.len().saturating_sub(1)).unwrap_or(0)),
            ),
        }],
        active_signature: Some(0),
        active_parameter: Some(active_parameter),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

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

    fn help_at(
        server: &LanguageServer,
        uri: &lsp_types::Uri,
        line: u32,
        character: u32,
    ) -> Option<lsp_types::SignatureHelp> {
        server.signature_help(lsp_types::SignatureHelpParams {
            context: None,
            text_document_position_params: lsp_types::TextDocumentPositionParams {
                text_document: lsp_types::TextDocumentIdentifier { uri: uri.clone() },
                position: lsp_types::Position { line, character },
            },
            work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
        })
    }

    #[test]
    fn a_known_music_function_reports_its_signature_at_its_argument() {
        let content = "{ c4 \\clef \"treble\" d4 }\n";
        let (server, uri) = opened_server(content);
        // Position inside `\clef`'s argument (`"treble"`) — a real child of the call, since
        // `MusicFunctionCall` arity handling does not depend on `BuiltinDb` (see this module's
        // own documentation).
        let offset = u32::try_from(content.find("\"treble\"").unwrap()).unwrap() + 1;
        let help = help_at(&server, &uri, 0, offset).expect("\\clef is a known music function");
        assert!(help.signatures[0].label.contains("clef"));
        assert_eq!(help.active_parameter, Some(0));
        let Some(lsp_types::Documentation::MarkupContent(documentation)) =
            &help.signatures[0].documentation
        else {
            panic!("signature help must link to the full documentation");
        };
        assert!(documentation
            .value
            .contains("lilyforge-help://docs/symbol/clef"));
        assert!(documentation.value.contains("LilyPond 2.26.0"));
    }

    #[test]
    fn a_known_markup_command_reports_its_signature_at_its_own_name() {
        let content = "{ c4^\\markup \\bold \"hi\" }\n";
        let (server, uri) = opened_server(content);
        let offset = u32::try_from(content.find("\\bold").unwrap()).unwrap() + 2;
        let help = help_at(&server, &uri, 0, offset).expect("\\bold is a known markup command");
        assert!(help.signatures[0].label.contains("bold"));
    }

    #[test]
    fn a_known_markup_command_reports_its_signature_inside_its_own_argument() {
        // Proves this module's own documentation's claim directly: `AnalysisHost::set_builtin_db_version`
        // (which `LanguageServer::new` calls) makes the query engine's parse attach `\bold`'s
        // `"hi"` as a real child, so a cursor *inside* the argument — not just on the command name
        // — finds `\bold` as an ancestor.
        let content = "{ c4^\\markup \\bold \"hi\" }\n";
        let (server, uri) = opened_server(content);
        let offset = u32::try_from(content.find("\"hi\"").unwrap()).unwrap() + 1;
        let help = help_at(&server, &uri, 0, offset)
            .expect("\\bold's argument is a real child of the call");
        assert!(help.signatures[0].label.contains("bold"));
    }

    #[test]
    fn an_unknown_command_reports_no_signature_help() {
        let content = "{ c4 \\definitelyNotARealCommand \"hi\" }\n";
        let (server, uri) = opened_server(content);
        let offset = u32::try_from(content.find("\"hi\"").unwrap()).unwrap() + 1;
        assert!(help_at(&server, &uri, 0, offset).is_none());
    }

    #[test]
    fn a_position_outside_any_call_reports_nothing() {
        let content = "{ c4 d4 }\n";
        let (server, uri) = opened_server(content);
        assert!(help_at(&server, &uri, 0, 2).is_none());
    }
}
