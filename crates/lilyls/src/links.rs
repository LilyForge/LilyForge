// SPDX-License-Identifier: MIT OR Apache-2.0

//! Document links on `\include`, resolved through the real, already-built
//! [`lilyproject::include::IncludeGraph`] — never a second include-resolution pass. Mirrors
//! [`crate::analysis::resolve_includes_for_file`]'s own `(spelling, span)` matching idiom exactly.
//!
//! An unresolved `\include` (LilyPond couldn't find the target on its search path) produces no
//! link: LSP document links are for navigable targets, and an unresolved include already surfaces
//! as a `PJ0001` diagnostic — this module does not duplicate it as a broken link.

use crate::negotiate;
use crate::server::LanguageServer;

impl LanguageServer {
    /// `None` for a document that is not open, one with no enclosing project, or an already-
    /// cancelled position-encoding negotiation. A document with a project but no scanned includes
    /// (or none at all) answers `Some(vec![])`, not `None` — an empty result is a real answer, not
    /// "nothing could be computed".
    #[must_use]
    #[allow(clippy::needless_pass_by_value)]
    pub fn document_link(
        &self,
        params: lsp_types::DocumentLinkParams,
    ) -> Option<Vec<lsp_types::DocumentLink>> {
        let encoding = self.position_encoding()?;
        let path = negotiate::uri_to_vfs_path(&params.text_document.uri).ok()?;
        let file = self.workspace.vfs().existing_file_id(&path)?;
        if !self.documents.contains_key(&file) {
            return None;
        }

        let text = self.workspace.vfs().contents(file).ok()?;
        let project = self.workspace.project_containing(&path)?;
        let index = project.index();
        let project_file = index.by_vfs_file_id(file, self.workspace.vfs())?;
        let Some(scan) = index.by_id(project_file).and_then(|f| f.scan.as_ref()) else {
            return Some(Vec::new());
        };
        let resolved = index.include_graph().includes_of(project_file);

        let mut links = Vec::new();
        for include_site in &scan.includes {
            let Some(edge) = resolved.iter().find(|edge| {
                edge.site.spelling == include_site.spelling && edge.site.span == include_site.span
            }) else {
                continue;
            };
            let Some(target_file) = index.by_id(edge.to) else {
                continue;
            };
            let Ok(target_uri) = negotiate::vfs_path_to_uri(&target_file.path) else {
                continue;
            };
            let Some(range) =
                negotiate::text_range_to_lsp_range(&text, include_site.span.range, encoding)
            else {
                continue;
            };
            links.push(lsp_types::DocumentLink {
                range,
                target: Some(target_uri),
                tooltip: None,
                data: None,
            });
        }
        Some(links)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use lilycore::vfs::{Vfs, VfsPath};
    use lilyproject::model::OpenOptions;

    use super::*;
    use crate::server::ServerConfig;
    use crate::test_support;

    #[test]
    fn a_resolved_include_links_to_its_target() {
        let (vfs, fs) = Vfs::in_memory();
        let root = VfsPath::new("/proj").unwrap();
        let main_path = VfsPath::new("/proj/main.ly").unwrap();
        let part_path = VfsPath::new("/proj/part.ly").unwrap();
        fs.insert_str(main_path.clone(), "\\include \"part.ly\"\n{ c4 }\n");
        fs.insert_str(part_path.clone(), "{ d4 }\n");

        let mut server = LanguageServer::new(vfs, ServerConfig::default());
        server
            .initialize(test_support::fake_initialize_params())
            .unwrap();
        server.initialized();

        let token = lilycore::cancel::CancellationToken::new();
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

        let uri = negotiate::vfs_path_to_uri(&main_path).unwrap();
        server.did_open(test_support::fake_did_open(
            uri.as_str(),
            "\\include \"part.ly\"\n{ c4 }\n",
        ));

        let links = server
            .document_link(lsp_types::DocumentLinkParams {
                text_document: lsp_types::TextDocumentIdentifier { uri },
                work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
                partial_result_params: lsp_types::PartialResultParams::default(),
            })
            .expect("an open document in a project always answers");

        assert_eq!(links.len(), 1, "exactly one \\include site: {links:?}");
        let expected_target = negotiate::vfs_path_to_uri(&part_path).unwrap();
        assert_eq!(links[0].target.as_ref(), Some(&expected_target));
    }

    #[test]
    fn an_unresolved_include_produces_no_link() {
        let (vfs, fs) = Vfs::in_memory();
        let root = VfsPath::new("/proj").unwrap();
        let main_path = VfsPath::new("/proj/main.ly").unwrap();
        fs.insert_str(main_path.clone(), "\\include \"missing.ly\"\n{ c4 }\n");

        let mut server = LanguageServer::new(vfs, ServerConfig::default());
        server
            .initialize(test_support::fake_initialize_params())
            .unwrap();
        server.initialized();

        let token = lilycore::cancel::CancellationToken::new();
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

        let uri = negotiate::vfs_path_to_uri(&main_path).unwrap();
        server.did_open(test_support::fake_did_open(
            uri.as_str(),
            "\\include \"missing.ly\"\n{ c4 }\n",
        ));

        let links = server
            .document_link(lsp_types::DocumentLinkParams {
                text_document: lsp_types::TextDocumentIdentifier { uri },
                work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
                partial_result_params: lsp_types::PartialResultParams::default(),
            })
            .expect("an open document in a project always answers");
        assert!(links.is_empty());
    }
}
