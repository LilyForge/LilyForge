// SPDX-License-Identifier: MIT OR Apache-2.0

//! Navigation — go to definition, find references, document and workspace symbols.
//!
//! Also home to [`compilation_root_for`], the shared "which compilation unit is this file part
//! of" logic every per-document query in this crate (diagnostics, completion, hover, navigation,
//! semantic tokens) uses so that a fragment file `\include`d by an entry point is analysed with
//! that entry point's full context — its `\version`, its top-level variable definitions — rather
//! than in isolation.

use std::collections::HashSet;

use lilycore::cancel::CancellationToken;
use lilycore::id::FileId;
use lilycore::span::{Span, TextRange};
use lilycore::text::{PositionEncoding, Text};
use lilycore::vfs::VfsPath;
use lilyparse::ast::{self, AstNode};
use lilyparse::index::Index;
use lilyparse::syntax::{SyntaxKind, SyntaxNode};

use crate::negotiate;
use crate::server::LanguageServer;

/// The `FileId` whose compilation-unit closure should be used to analyse `file`: the first entry
/// point, among every project this file's own project has open, whose closure contains `file` —
/// or `file` itself, when no project claims it or no entry point's closure does (a standalone
/// buffer, or a file not yet reachable from any known entry point).
pub(crate) fn compilation_root_for(
    server: &LanguageServer,
    file: FileId,
    path: &VfsPath,
    token: &CancellationToken,
) -> FileId {
    let Some(project) = server.workspace.project_containing(path) else {
        return file;
    };
    let snapshot = server.host.snapshot();
    let vfs = server.workspace.vfs();

    for entry in project.entry_points() {
        let Some(entry_project_file) = project.index().by_id(entry.file) else {
            continue;
        };
        let Some(entry_file) = vfs.existing_file_id(&entry_project_file.path) else {
            continue;
        };
        if entry_file == file {
            return file;
        }
        if let Some(closure) = snapshot.compilation_unit_closure(entry_file, token) {
            if closure.contains(&file) {
                return entry_file;
            }
        }
    }
    file
}

pub(crate) fn span_to_location(
    server: &LanguageServer,
    span: Span,
    encoding: PositionEncoding,
) -> Option<lsp_types::Location> {
    let text = server.workspace.vfs().contents(span.file).ok()?;
    let range = negotiate::text_range_to_lsp_range(&text, span.range, encoding)?;
    let path = server.workspace.vfs().path(span.file)?;
    let uri = negotiate::vfs_path_to_uri(path).ok()?;
    Some(lsp_types::Location::new(uri, range))
}

fn reference_at(
    index: &Index,
    file: FileId,
    offset: lilycore::span::TextSize,
) -> Option<&lilyparse::index::Reference> {
    index
        .references()
        .iter()
        .find(|r| r.span.file == file && r.span.range.contains(offset))
}

fn definition_at(
    index: &Index,
    file: FileId,
    offset: lilycore::span::TextSize,
) -> Option<&lilyparse::index::Definition> {
    index
        .definitions()
        .iter()
        .chain(index.scheme_definitions())
        .find(|d| d.span.file == file && d.span.range.contains(offset))
}

impl LanguageServer {
    /// Every open document's own compilation unit is used, so a reference in an `\include`d
    /// fragment resolves against the same cross-file `Index` its entry point would build. `None`
    /// for a document that is not open, a position with no reference under it, or an unresolved
    /// reference.
    #[must_use]
    #[allow(clippy::needless_pass_by_value)] // matches this module's API and the LSP dispatch idiom — see `server::initialize`'s own comment.
    pub fn goto_definition(
        &self,
        params: lsp_types::GotoDefinitionParams,
        token: &CancellationToken,
    ) -> Option<lsp_types::GotoDefinitionResponse> {
        let encoding = self.position_encoding()?;
        let tdp = &params.text_document_position_params;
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

        let reference = reference_at(&index, file, offset)?;
        let target = reference.resolved?;
        let location = span_to_location(self, target, encoding)?;
        Some(lsp_types::GotoDefinitionResponse::Scalar(location))
    }

    /// Every reference resolving to the definition under the cursor, across `\include` boundaries
    /// within the same compilation unit, plus the declaration itself when the client asked for it.
    #[must_use]
    #[allow(clippy::needless_pass_by_value)] // matches this module's API and the LSP dispatch idiom — see `server::initialize`'s own comment.
    pub fn references(
        &self,
        params: lsp_types::ReferenceParams,
        token: &CancellationToken,
    ) -> Option<Vec<lsp_types::Location>> {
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

        let definition = definition_at(&index, file, offset)?;
        let mut locations = Vec::new();
        if params.context.include_declaration {
            if let Some(location) = span_to_location(self, definition.span, encoding) {
                locations.push(location);
            }
        }
        for reference in index.references() {
            if reference.resolved == Some(definition.span) {
                if let Some(location) = span_to_location(self, reference.span, encoding) {
                    locations.push(location);
                }
            }
        }
        Some(locations)
    }

    /// The document's **structure**, as a hierarchical outline: every assignment, `\book`,
    /// `\bookpart`, `\score`, `\header`/`\layout`/`\paper`/`\midi` block, `\context` definition and
    /// explicit `\new`/`\context` instantiation, nested exactly as the CST nests them.
    ///
    /// # Why the CST rather than [`ContextTree`]
    ///
    /// Not [`ContextTree`] alone, which would give an outline of *contexts and nothing else*: a
    /// file of twenty variable definitions and three `\score`s would produce an outline that named
    /// none of them. The outline names assignments, books, bookparts, scores, contexts and relevant
    /// definitions, and the CST already holds every one of those as a node with a real span — so
    /// the outline is one walk over it, and containment is the tree's own parenthood rather than a
    /// second nesting rule to keep in agreement with it.
    ///
    /// [`ContextTree`] is still what *validates* context nesting (`Nesting::Rejected`, in
    /// `diagnostics`); it was never the right shape for an outline.
    ///
    /// [`ContextTree`]: lilyparse::semantic::ContextTree
    #[must_use]
    #[allow(clippy::needless_pass_by_value)] // matches this module's API and the LSP dispatch idiom — see `server::initialize`'s own comment.
    pub fn document_symbols(
        &self,
        params: lsp_types::DocumentSymbolParams,
        token: &CancellationToken,
    ) -> Option<lsp_types::DocumentSymbolResponse> {
        let encoding = self.position_encoding()?;
        let path = negotiate::uri_to_vfs_path(&params.text_document.uri).ok()?;
        let file = self.workspace.vfs().existing_file_id(&path)?;
        if !self.documents.contains_key(&file) {
            return None;
        }
        token.check().ok()?;

        let snapshot = self.host.snapshot();
        let parse = snapshot.parse(file, token)?;
        let text = self.workspace.vfs().contents(file).ok()?;

        let mut symbols = Vec::new();
        collect_outline(&parse.syntax(), &text, encoding, &mut symbols);
        Some(lsp_types::DocumentSymbolResponse::Nested(symbols))
    }

    /// Every top-level definition across every open project's entry points, filtered to those whose
    /// name contains `query` (case-insensitively) — the client ranks and fuzzy-filters, this crate
    /// only returns candidates.
    #[must_use]
    #[allow(clippy::needless_pass_by_value)] // matches this module's API and the LSP dispatch idiom — see `server::initialize`'s own comment.
    pub fn workspace_symbols(
        &self,
        params: lsp_types::WorkspaceSymbolParams,
        token: &CancellationToken,
    ) -> Option<Vec<lsp_types::SymbolInformation>> {
        let encoding = self.position_encoding()?;
        token.check().ok()?;

        let query = params.query.to_lowercase();
        let mut seen: HashSet<(FileId, TextRange)> = HashSet::new();
        let mut out = Vec::new();

        for project in self.workspace.projects() {
            for entry in project.entry_points() {
                let Some(entry_project_file) = project.index().by_id(entry.file) else {
                    continue;
                };
                let Some(file) = self
                    .workspace
                    .vfs()
                    .existing_file_id(&entry_project_file.path)
                else {
                    continue;
                };
                let snapshot = self.host.snapshot();
                let Some(index) = snapshot.index(file, token) else {
                    continue;
                };
                for definition in index.definitions() {
                    if !query.is_empty() && !definition.name.to_lowercase().contains(&query) {
                        continue;
                    }
                    if !seen.insert((definition.span.file, definition.span.range)) {
                        continue;
                    }
                    if let Some(location) = span_to_location(self, definition.span, encoding) {
                        #[allow(deprecated)]
                        out.push(lsp_types::SymbolInformation {
                            name: definition.name.clone(),
                            kind: lsp_types::SymbolKind::VARIABLE,
                            tags: None,
                            deprecated: None,
                            location,
                            // Which file the symbol lives in, project-relative. A workspace symbol
                            // list that shows twenty `melody`s and no way to tell them apart is
                            // not a navigation surface; the client shows this
                            // beside the name rather than making the user read a URI.
                            container_name: self.workspace.vfs().path(definition.span.file).map(
                                |path| {
                                    path.strip_prefix(project.root()).map_or_else(
                                        || path.as_str().to_owned(),
                                        |rel| rel.to_string(),
                                    )
                                },
                            ),
                        });
                    }
                }
            }
        }
        Some(out)
    }
}

/// How one CST node appears in the outline: a display name, an optional detail line, and an LSP
/// symbol kind. `None` for every node that is not an outline entry — most of the tree.
///
/// The name is what the user reads in the outline and types at in a filter, so it is the *source's*
/// own word wherever the source has one (`melody`, `Staff = "upper"`) and the construct's keyword
/// otherwise (`\score`) — never a synthesised description.
fn outline_entry(node: &SyntaxNode) -> Option<(String, Option<String>, lsp_types::SymbolKind)> {
    match node.kind() {
        SyntaxKind::Assignment => {
            let name = ast::Assignment::cast(node.clone())?
                .name()?
                .text()
                .to_owned();
            Some((name, None, lsp_types::SymbolKind::VARIABLE))
        }
        SyntaxKind::BookBlock => Some(("\\book".to_owned(), None, lsp_types::SymbolKind::MODULE)),
        SyntaxKind::BookPartBlock => {
            Some(("\\bookpart".to_owned(), None, lsp_types::SymbolKind::MODULE))
        }
        SyntaxKind::ScoreBlock => Some(("\\score".to_owned(), None, lsp_types::SymbolKind::CLASS)),
        SyntaxKind::HeaderBlock => {
            Some(("\\header".to_owned(), None, lsp_types::SymbolKind::STRUCT))
        }
        SyntaxKind::LayoutBlock => {
            Some(("\\layout".to_owned(), None, lsp_types::SymbolKind::STRUCT))
        }
        SyntaxKind::PaperBlock => Some(("\\paper".to_owned(), None, lsp_types::SymbolKind::STRUCT)),
        SyntaxKind::MidiBlock => Some(("\\midi".to_owned(), None, lsp_types::SymbolKind::STRUCT)),
        SyntaxKind::ContextDefBlock => Some((
            "\\context".to_owned(),
            None,
            lsp_types::SymbolKind::INTERFACE,
        )),
        SyntaxKind::NewContextExpr => {
            let new_context = ast::NewContext::cast(node.clone())?;
            let context_type = new_context
                .context_type()
                .map(|token| token.text().to_owned());
            // `\new Staff = "upper"` reads best as `upper` detailed `Staff`; an unnamed one is its
            // type. A construct that recovered with neither is still worth a row — it is a real
            // context in the score — under the keyword it was written with.
            let name = new_context
                .name()
                .map(|literal| literal.value())
                .or_else(|| context_type.clone())
                .unwrap_or_else(|| "\\new".to_owned());
            Some((name, context_type, lsp_types::SymbolKind::NAMESPACE))
        }
        _ => None,
    }
}

/// The narrowest range that identifies an outline entry — the assignment's name token, the
/// context's name or type word — for the editor to select when the user picks the row. Falls back
/// to the whole node, which LSP permits and which is never wrong, only broad.
fn outline_selection(node: &SyntaxNode) -> TextRange {
    let token = match node.kind() {
        SyntaxKind::Assignment => ast::Assignment::cast(node.clone()).and_then(|it| it.name()),
        SyntaxKind::NewContextExpr => {
            ast::NewContext::cast(node.clone()).and_then(|it| it.context_type())
        }
        _ => None,
    };
    token.map_or_else(|| node.text_range(), |token| token.text_range())
}

/// Walk `node`'s children, appending an outline symbol for each one that is an entry and
/// recursing through the rest.
///
/// A non-entry node is *transparent* rather than a stop: `\score { \new Staff { … } }` puts the
/// `\new Staff` directly under the `\score` even though `SequentialMusic` and `SimultaneousMusic`
/// nodes sit between them in the CST. That is the containment a musician means by "inside the
/// score", and it is what keeps the outline shallow enough to read.
fn collect_outline(
    node: &SyntaxNode,
    text: &Text,
    encoding: PositionEncoding,
    out: &mut Vec<lsp_types::DocumentSymbol>,
) {
    for child in node.children() {
        match outline_entry(&child) {
            Some((name, detail, kind)) => {
                let Some(range) =
                    negotiate::text_range_to_lsp_range(text, child.text_range(), encoding)
                else {
                    continue;
                };
                let selection_range =
                    negotiate::text_range_to_lsp_range(text, outline_selection(&child), encoding)
                        .unwrap_or(range);
                let mut kids = Vec::new();
                collect_outline(&child, text, encoding, &mut kids);
                #[allow(deprecated)]
                out.push(lsp_types::DocumentSymbol {
                    name,
                    detail,
                    kind,
                    tags: None,
                    deprecated: None,
                    range,
                    selection_range,
                    children: (!kids.is_empty()).then_some(kids),
                });
            }
            None => collect_outline(&child, text, encoding, out),
        }
    }
}
