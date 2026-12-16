// SPDX-License-Identifier: MIT OR Apache-2.0

//! Cross-file rename with conflict detection, built entirely on the same
//! [`Index`](lilyparse::index::Index) and compilation-unit machinery `navigation.rs`'s
//! `goto_definition`/`references` already use — no separate resolution pass invented for rename
//! alone.
//!
//! A renameable symbol is a user-defined identifier: an assignment or a context alias `Index`
//! already tracks, unless a Scheme expression reads it — see `symbol_at`. A builtin command, grob or markup command is never in `Index` at all (it is
//! not something anyone assigned), so [`LanguageServer::prepare_rename`] refuses one without any
//! special-casing — there is simply nothing to find.

use std::collections::HashMap;

use lilycore::cancel::CancellationToken;
use lilycore::id::FileId;
use lilycore::span::Span;
use lilyparse::index::{Definition, Index, Reference, ReferenceKind};

use crate::navigation::compilation_root_for;
use crate::negotiate;
use crate::server::LanguageServer;

fn definition_at(
    index: &Index,
    file: FileId,
    offset: lilycore::span::TextSize,
) -> Option<&Definition> {
    index
        .definitions()
        .iter()
        .find(|d| d.span.file == file && d.span.range.contains(offset))
}

fn resolved_reference_at(
    index: &Index,
    file: FileId,
    offset: lilycore::span::TextSize,
) -> Option<&Reference> {
    index
        .references()
        .iter()
        .find(|r| r.span.file == file && r.span.range.contains(offset) && r.resolved.is_some())
}

/// The definition span and current name for whatever renameable symbol is at `file`:`offset` in
/// `index`, or `None` if there is none.
fn symbol_at(
    index: &Index,
    file: FileId,
    offset: lilycore::span::TextSize,
) -> Option<(Span, String)> {
    let (span, name) = if let Some(definition) = definition_at(index, file, offset) {
        (definition.span, definition.name.clone())
    } else {
        let reference = resolved_reference_at(index, file, offset)?;
        (reference.resolved?, reference.name.clone())
    };
    // A rename that would leave a use behind is refused whole. Scheme definitions, and symbols
    // read inside Scheme expressions, are recognised well enough to navigate to, not to rewrite.
    let read_inside_scheme = index.references().iter().any(|reference| {
        reference.kind == ReferenceKind::SchemeSymbol && reference.resolved == Some(span)
    });
    let defined_by_scheme = index
        .scheme_definitions()
        .iter()
        .any(|definition| definition.span == span);
    (!read_inside_scheme && !defined_by_scheme).then_some((span, name))
}

impl LanguageServer {
    /// Validates that `params` names a renameable symbol and returns its current range plus
    /// current spelling as the placeholder. `None` for a document that is not open, a position
    /// with nothing renameable under it (including every builtin — see this module's own
    /// documentation), or an already-cancelled position-encoding negotiation.
    #[must_use]
    #[allow(clippy::needless_pass_by_value)]
    pub fn prepare_rename(
        &self,
        params: lsp_types::TextDocumentPositionParams,
    ) -> Option<lsp_types::PrepareRenameResponse> {
        let encoding = self.position_encoding()?;
        let path = negotiate::uri_to_vfs_path(&params.text_document.uri).ok()?;
        let file = self.workspace.vfs().existing_file_id(&path)?;
        if !self.documents.contains_key(&file) {
            return None;
        }

        let text = self.workspace.vfs().contents(file).ok()?;
        let offset = negotiate::lsp_position_to_offset(&text, params.position, encoding)?;
        let token = CancellationToken::new();
        let root = compilation_root_for(self, file, &path, &token);
        let snapshot = self.host.snapshot();
        let index = snapshot.index(root, &token)?;

        let (_, name) = symbol_at(&index, file, offset)?;
        let source_range = definition_at(&index, file, offset)
            .map(|d| d.span.range)
            .or_else(|| {
                resolved_reference_at(&index, file, offset).map(|reference| reference.span.range)
            })?;
        let range = negotiate::text_range_to_lsp_range(&text, source_range, encoding)?;
        Some(lsp_types::PrepareRenameResponse::RangeWithPlaceholder {
            range,
            placeholder: name,
        })
    }

    /// Renames every reference to the symbol at `params`'s position, across every file in its
    /// compilation unit, into one [`lsp_types::WorkspaceEdit`]. Refuses — returning `None`, this
    /// crate's established convention for "no answer", logged at `debug` with the reason since the
    /// `Option`-shaped API here carries no message string of its own — a rename that would collide
    /// with an existing definition of `new_name` already in the same compilation unit: `Index`'s
    /// own resolution is unit-wide and order-insensitive (its own documented rule), so any
    /// existing definition of that name is a genuine, checkable conflict, not a false positive
    /// from an overly narrow scope check.
    #[must_use]
    #[allow(clippy::needless_pass_by_value)]
    pub fn rename(
        &self,
        params: lsp_types::RenameParams,
        token: &CancellationToken,
    ) -> Option<lsp_types::WorkspaceEdit> {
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
        let root = compilation_root_for(self, file, &path, token);
        let snapshot = self.host.snapshot();
        let index = snapshot.index(root, token)?;

        let (definition_span, _) = symbol_at(&index, file, offset)?;

        if index.definitions_named(&params.new_name).next().is_some() {
            tracing::debug!(
                new_name = %params.new_name,
                "rename refused: a definition with that name already exists in this compilation unit",
            );
            return None;
        }

        // `lsp_types::Uri` carries an interior-mutability cell for internal parse-state caching
        // that never affects its `Hash`/`Eq` (both are computed from the URI string only) — the
        // same field shape `WorkspaceEdit.changes` itself specifies, so this is the correct key
        // type, not a real hazard `clippy::mutable_key_type` is warning about.
        #[allow(clippy::mutable_key_type)]
        let mut by_file: HashMap<lsp_types::Uri, Vec<lsp_types::TextEdit>> = HashMap::new();
        let mut push_edit = |span: Span| -> Option<()> {
            let span_text = self.workspace.vfs().contents(span.file).ok()?;
            let range = negotiate::text_range_to_lsp_range(&span_text, span.range, encoding)?;
            let span_path = self.workspace.vfs().path(span.file)?;
            let uri = negotiate::vfs_path_to_uri(span_path).ok()?;
            by_file.entry(uri).or_default().push(lsp_types::TextEdit {
                range,
                new_text: params.new_name.clone(),
            });
            Some(())
        };

        push_edit(definition_span)?;
        for reference in index.references() {
            if reference.resolved == Some(definition_span) {
                push_edit(reference.span);
            }
        }

        Some(lsp_types::WorkspaceEdit {
            changes: Some(by_file),
            document_changes: None,
            change_annotations: None,
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::mutable_key_type
    )]

    use lilycore::vfs::{Vfs, VfsPath};
    use lilyproject::model::OpenOptions;

    use super::*;
    use crate::server::ServerConfig;
    use crate::test_support;

    fn server_with_project(files: &[(&str, &str)]) -> (LanguageServer, VfsPath) {
        let (vfs, fs) = Vfs::in_memory();
        let root = VfsPath::new("/proj").unwrap();
        for (name, content) in files {
            fs.insert_str(VfsPath::new(format!("/proj/{name}")).unwrap(), content);
        }
        let mut server = LanguageServer::new(vfs, ServerConfig::default());
        server
            .initialize(test_support::fake_initialize_params())
            .unwrap();
        server.initialized();
        let token = CancellationToken::new();
        server
            .workspace
            .add_project_with_options(
                &root,
                &OpenOptions {
                    scan_content: true,
                    ..OpenOptions::default()
                },
                &token,
            )
            .unwrap();
        (server, root)
    }

    #[test]
    fn prepare_rename_refuses_a_builtin() {
        let (mut server, _root) = server_with_project(&[("main.ly", "{ c4 }\n")]);
        let path = VfsPath::new("/proj/main.ly").unwrap();
        let uri = negotiate::vfs_path_to_uri(&path).unwrap();
        server.did_open(test_support::fake_did_open(uri.as_str(), "{ c4 }\n"));

        let result = server.prepare_rename(lsp_types::TextDocumentPositionParams {
            text_document: lsp_types::TextDocumentIdentifier { uri },
            position: lsp_types::Position {
                line: 0,
                character: 2,
            },
        });
        assert!(result.is_none());
    }

    #[test]
    fn prepare_rename_succeeds_on_a_user_defined_symbol() {
        let content = "melody = { c4 }\n{ \\melody }\n";
        let (mut server, _root) = server_with_project(&[("main.ly", content)]);
        let path = VfsPath::new("/proj/main.ly").unwrap();
        let uri = negotiate::vfs_path_to_uri(&path).unwrap();
        server.did_open(test_support::fake_did_open(uri.as_str(), content));

        let offset = content.find("melody").unwrap();
        let (line, character) = line_col_of(content, offset);
        let result = server
            .prepare_rename(lsp_types::TextDocumentPositionParams {
                text_document: lsp_types::TextDocumentIdentifier { uri },
                position: lsp_types::Position { line, character },
            })
            .expect("a user-defined identifier is renameable");
        match result {
            lsp_types::PrepareRenameResponse::RangeWithPlaceholder { placeholder, .. } => {
                assert_eq!(placeholder, "melody");
            }
            other => panic!("expected RangeWithPlaceholder, got {other:?}"),
        }
    }

    #[test]
    fn rename_updates_every_reference_across_files_in_one_workspace_edit() {
        let main_content = "\\include \"part.ly\"\nmelody = { c4 d4 }\n{ \\melody }\n";
        let part_content = "otherMelody = { e4 f4 }\n";
        let (mut server, _root) =
            server_with_project(&[("main.ly", main_content), ("part.ly", part_content)]);

        let main_path = VfsPath::new("/proj/main.ly").unwrap();
        let main_uri = negotiate::vfs_path_to_uri(&main_path).unwrap();
        server.did_open(test_support::fake_did_open(main_uri.as_str(), main_content));
        let part_path = VfsPath::new("/proj/part.ly").unwrap();
        let part_uri = negotiate::vfs_path_to_uri(&part_path).unwrap();
        server.did_open(test_support::fake_did_open(part_uri.as_str(), part_content));

        let token = CancellationToken::new();
        // Position on the `\melody` reference.
        let offset = main_content.find("\\melody").unwrap() + 2;
        let (line, character) = line_col_of(main_content, offset);

        let edit = server
            .rename(
                lsp_types::RenameParams {
                    text_document_position: lsp_types::TextDocumentPositionParams {
                        text_document: lsp_types::TextDocumentIdentifier {
                            uri: main_uri.clone(),
                        },
                        position: lsp_types::Position { line, character },
                    },
                    new_name: "tune".to_owned(),
                    work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
                },
                &token,
            )
            .expect("a resolvable reference always renames");

        let changes = edit.changes.expect("changes map");
        let main_edits = changes.get(&main_uri).expect("edits in main.ly");
        // Both the definition (`melody =`) and the reference (`\melody`) are in main.ly.
        assert_eq!(main_edits.len(), 2);
        assert!(main_edits.iter().all(|e| e.new_text == "tune"));
    }

    #[test]
    fn rename_to_a_name_already_in_scope_is_refused() {
        let content = "melody = { c4 }\nharmony = { d4 }\n{ \\melody }\n";
        let (mut server, _root) = server_with_project(&[("main.ly", content)]);
        let path = VfsPath::new("/proj/main.ly").unwrap();
        let uri = negotiate::vfs_path_to_uri(&path).unwrap();
        server.did_open(test_support::fake_did_open(uri.as_str(), content));

        let token = CancellationToken::new();
        let offset = content.find("melody").unwrap();
        let (line, character) = line_col_of(content, offset);

        let result = server.rename(
            lsp_types::RenameParams {
                text_document_position: lsp_types::TextDocumentPositionParams {
                    text_document: lsp_types::TextDocumentIdentifier { uri },
                    position: lsp_types::Position { line, character },
                },
                new_name: "harmony".to_owned(),
                work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
            },
            &token,
        );
        assert!(
            result.is_none(),
            "renaming to an existing name must be refused"
        );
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

    /// Rename the symbol at the first `needle` of `main.ly` to `tune`, and answer how many edits
    /// that makes, or `None` when the rename is refused.
    fn rename_at(content: &str, needle: &str) -> Option<usize> {
        let (mut server, _root) = server_with_project(&[("main.ly", content)]);
        let path = VfsPath::new("/proj/main.ly").unwrap();
        let uri = negotiate::vfs_path_to_uri(&path).unwrap();
        server.did_open(test_support::fake_did_open(uri.as_str(), content));
        let (line, character) = line_col_of(content, content.find(needle).unwrap() + 1);
        let edit = server.rename(
            lsp_types::RenameParams {
                text_document_position: lsp_types::TextDocumentPositionParams {
                    text_document: lsp_types::TextDocumentIdentifier { uri: uri.clone() },
                    position: lsp_types::Position { line, character },
                },
                new_name: "tune".to_owned(),
                work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
            },
            &CancellationToken::new(),
        )?;
        Some(edit.changes?.get(&uri)?.len())
    }

    #[test]
    fn rename_reaches_post_events_and_scheme_escapes() {
        let content = "soft = \\p\n{ c4_\\soft }\nv = #soft\n";
        assert_eq!(rename_at(content, "soft"), Some(3));
    }

    #[test]
    fn rename_is_refused_when_a_scheme_expression_reads_the_name() {
        let content = "size = 3\n#(display size)\n{ c4 }\n";
        assert_eq!(rename_at(content, "size"), None);
    }

    #[test]
    fn rename_is_refused_for_a_scheme_definition() {
        let content = "#(define part 'score)\n{ \\keepWithTag #part c4 }\n";
        assert_eq!(rename_at(content, "#part"), None);
    }
}
