// SPDX-License-Identifier: MIT OR Apache-2.0

//! A transformation in progress: every document's [`Rewrite`], and the parsed and analysed state
//! of the text it currently produces.

use std::collections::BTreeMap;

use lilycore::span::{TextRange, TextSize};
use lilycore::text::{Text, TextEdit};

use super::ByteEdit;

use super::rewrite::Rewrite;
use super::{refusal, DocumentChange, Location, Refusal, RefusalKind, TransformInput};
use crate::ast::{AstNode, IncludeDirective};
use crate::music::analysis::{analyze, AnalysisInput, MusicAnalysis, UnitDocument};
use crate::syntax::{SyntaxKind, SyntaxNode};

/// Parsed and analysed text.
#[derive(Debug, Clone)]
pub(crate) struct State {
    /// Each document's text, indexed like the draft's documents (created ones last).
    pub(crate) texts: Vec<String>,
    /// Each document's syntax tree.
    pub(crate) roots: Vec<SyntaxNode>,
    /// The analysis of the whole unit.
    pub(crate) analysis: MusicAnalysis,
}

/// A transformation's working copy.
pub(crate) struct Draft<'a> {
    pub(crate) input: TransformInput<'a>,
    pub(crate) rewrites: Vec<Rewrite>,
    /// Keys of documents this transformation creates, in index order after the input's.
    pub(crate) created: Vec<String>,
}

impl<'a> Draft<'a> {
    pub(crate) fn new(input: TransformInput<'a>) -> Self {
        let rewrites = input
            .documents
            .iter()
            .enumerate()
            .map(|(index, document)| {
                Rewrite::identity(
                    index,
                    TextSize::from_usize(document.text.len()).unwrap_or(TextSize::MAX),
                )
            })
            .collect();
        Self {
            input,
            rewrites,
            created: Vec::new(),
        }
    }

    pub(crate) fn originals(&self) -> Vec<&'a str> {
        self.input
            .documents
            .iter()
            .map(|document| document.text.as_str())
            .collect()
    }

    /// The key of document `doc`.
    pub(crate) fn key(&self, doc: usize) -> &str {
        match self.input.documents.get(doc) {
            Some(document) => &document.key,
            None => self
                .created
                .get(doc - self.input.documents.len())
                .map_or("", String::as_str),
        }
    }

    /// Create a document; returns its index.
    pub(crate) fn create(&mut self, key: String, text: String) -> usize {
        self.created.push(key);
        self.rewrites.push(Rewrite::created(text));
        self.rewrites.len() - 1
    }

    /// Replace `range` of document `doc`'s *current* text.
    pub(crate) fn replace(&mut self, doc: usize, range: TextRange, text: &str) {
        if let Some(rewrite) = self.rewrites.get_mut(doc) {
            rewrite.replace(range, text);
        }
    }

    /// Insert a copy of original text, keeping its origin.
    pub(crate) fn insert_copy(
        &mut self,
        doc: usize,
        offset: TextSize,
        text: &str,
        origin: (usize, TextSize),
    ) {
        if let Some(rewrite) = self.rewrites.get_mut(doc) {
            rewrite.insert_copy(offset, text, origin);
        }
    }

    /// Apply edits against document `doc`'s current text, last first so offsets stay valid.
    pub(crate) fn apply(&mut self, doc: usize, mut edits: Vec<TextEdit>) {
        edits.sort_by_key(|edit| std::cmp::Reverse((edit.range.start(), edit.range.end())));
        for edit in edits {
            self.replace(doc, edit.range, &edit.new_text);
        }
    }

    /// Where the byte at `offset` of document `doc`'s current text came from.
    pub(crate) fn origin(&self, doc: usize, offset: TextSize) -> Option<(usize, TextSize)> {
        self.rewrites.get(doc)?.origin(offset)
    }

    /// Parse and analyse the original input.
    pub(crate) fn original_state(&self) -> State {
        let texts: Vec<String> = self.originals().into_iter().map(str::to_owned).collect();
        let includes = self
            .input
            .documents
            .iter()
            .map(|document| document.includes.clone())
            .collect();
        state(self.input, texts, includes)
    }

    /// Parse and analyse the draft's current text.
    ///
    /// # Errors
    ///
    /// When an `\include` the draft wrote cannot be resolved.
    pub(crate) fn current_state(&self) -> Result<State, Refusal> {
        let originals = self.originals();
        let texts: Vec<String> = self
            .rewrites
            .iter()
            .map(|rewrite| rewrite.render(&originals))
            .collect();
        let mut includes = Vec::with_capacity(texts.len());
        for (doc, text) in texts.iter().enumerate() {
            let parsed = parse(self.input, text);
            let mut map = BTreeMap::new();
            for node in parsed
                .descendants()
                .filter(|node| node.kind() == SyntaxKind::IncludeStmt)
            {
                let start = node.text_range().start();
                let from_original = self
                    .origin(doc, start)
                    .and_then(|(origin_doc, origin_offset)| {
                        (origin_doc == doc).then_some(origin_offset)
                    })
                    .and_then(|origin_offset| {
                        self.input
                            .documents
                            .get(doc)?
                            .includes
                            .get(&origin_offset)
                            .copied()
                    });
                // An include the original already had but the caller could not resolve stays
                // unresolved; one this draft wrote must resolve.
                let original_include =
                    self.origin(doc, start).is_some_and(|(origin_doc, offset)| {
                        self.input
                            .documents
                            .get(origin_doc)
                            .is_some_and(|document| {
                                document
                                    .text
                                    .get(offset.to_usize()..)
                                    .is_some_and(|rest| rest.starts_with("\\include"))
                            })
                    });
                let target = match from_original {
                    Some(target) => Some(target),
                    None if !original_include => {
                        let path = IncludeDirective::cast(node.clone())
                            .and_then(|directive| directive.path())
                            .map(|path| path.value())
                            .unwrap_or_default();
                        let target = (self.input.resolve_include)(self.key(doc), &path)
                            .and_then(|key| self.document_named(&key));
                        if target.is_none() {
                            return Err(refusal(
                                RefusalKind::InvalidParameter,
                                "unresolved-include",
                                &format!(
                                    "the include `{path}` this change writes cannot be resolved"
                                ),
                                None,
                            ));
                        }
                        target
                    }
                    None => None,
                };
                if let Some(target) = target {
                    map.insert(start, target);
                }
            }
            includes.push(map);
        }
        Ok(state(self.input, texts, includes))
    }

    fn document_named(&self, key: &str) -> Option<usize> {
        (0..self.rewrites.len()).find(|doc| self.key(*doc) == key)
    }

    /// The changes this draft makes, refusing any to a document the project does not own.
    pub(crate) fn changes(&self) -> Result<Vec<DocumentChange>, Refusal> {
        let originals = self.originals();
        let mut changes = Vec::new();
        for (doc, rewrite) in self.rewrites.iter().enumerate() {
            let new_text = rewrite.render(&originals);
            match self.input.documents.get(doc) {
                Some(document) => {
                    if new_text == document.text {
                        continue;
                    }
                    if !document.project_owned {
                        return Err(refusal(
                            RefusalKind::NotProjectOwned,
                            "not-project-owned",
                            &format!(
                                "the change would edit `{}`, which the project does not own",
                                document.key
                            ),
                            Some(Location {
                                document: doc,
                                range: TextRange::empty(TextSize::from(0)).into(),
                            }),
                        ));
                    }
                    changes.push(DocumentChange {
                        key: document.key.clone(),
                        document: Some(doc),
                        base_revision: super::revision(&document.text),
                        edits: rewrite
                            .to_edits(&originals)
                            .iter()
                            .map(ByteEdit::from)
                            .collect(),
                        new_text,
                    });
                }
                None => changes.push(DocumentChange {
                    key: self.key(doc).to_owned(),
                    document: None,
                    base_revision: String::new(),
                    edits: vec![ByteEdit::from(&TextEdit::insertion(
                        TextSize::from(0),
                        new_text.clone(),
                    ))],
                    new_text,
                }),
            }
        }
        Ok(changes)
    }
}

fn parse(input: TransformInput<'_>, text: &str) -> SyntaxNode {
    let text = Text::from_str(text).unwrap_or_else(|_| Text::default());
    crate::parser::parse_with_builtins(&text, Some(input.db)).syntax()
}

fn state(
    input: TransformInput<'_>,
    texts: Vec<String>,
    includes: Vec<BTreeMap<TextSize, usize>>,
) -> State {
    let roots: Vec<SyntaxNode> = texts.iter().map(|text| parse(input, text)).collect();
    let documents: Vec<UnitDocument> = roots
        .iter()
        .zip(includes)
        .map(|(root, includes)| UnitDocument {
            root: root.clone(),
            includes,
        })
        .collect();
    let analysis = analyze(AnalysisInput {
        documents: &documents,
        entry: input.entry,
        db: input.db,
    });
    State {
        texts,
        roots,
        analysis,
    }
}
