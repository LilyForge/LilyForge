// SPDX-License-Identifier: MIT OR Apache-2.0

//! The Metadata Explorer: every `\header` at every level (file, `\book`, `\bookpart`, `\score`),
//! the `\book`/`\bookpart`/`\score` structure itself, and the statically inferred context hierarchy
//! — all read-only, all projections of `lilyparse`'s own AST and
//! [`lilyparse::semantic::ContextTree`], never a decision this crate makes about what any of it
//! means.
//!
//! # Raw fields, not "effective" merged values
//!
//! A `\header`/`\paper`/`\layout` block's fields are projected exactly as
//! [`lilyparse::ast::Assignment`] reports them — the identifier, and the right-hand side's raw
//! source text, unparsed and uninterpreted. This module does **not** compute a merged/cascaded
//! "effective" value across nesting levels (file default overridden by a book, overridden by a
//! score): LilyPond's own cascade rules differ by block kind and are not uniformly documented
//! anywhere this crate could project from with confidence, and inventing that resolution would be
//! new analysis: the explorer renders what `grobtrace`/`lilyparse` already compute, and does not
//! extend it. The panel shows every level's own raw fields side by side instead — a user can see
//! file, book, bookpart and score values together and judge for themselves which wins, which is
//! honest given what this crate can actually verify.
//!
//! # The context tree is a static approximation, never claimed otherwise
//!
//! `docs/GLOSSARY.md`'s own `context` entry: "the context tree is *not* the syntax tree ...
//! `lilyparse` infers a static approximation of this tree ... the authoritative tree exists only
//! inside a running LilyPond process." [`ContextTreeDto`] carries that caveat forward — every
//! node's [`ContextNestingDto`] is preserved, never collapsed to a boolean "is this valid."

use std::collections::BTreeMap;

use lilycore::id::FileId;
use lilycore::span::Span;
use lilycore::vfs::VfsPath;
use lilyparse::ast::Assignment;
use lilyparse::semantic::context_tree::Nesting;
use lilyparse::semantic::ContextTree;
use lilyparse::syntax::SyntaxElement;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::dto::diagnostic::{resolve_location, LocationDto};

/// One `identifier = value` field, raw and unparsed. Mirrors [`Assignment`] — `value` is the
/// right-hand side's exact source text, never interpreted (a string is not unquoted, a number is
/// not parsed, a compound value's structure is not resolved), so the panel can never show a value
/// this crate does not actually understand as if it understood it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct HeaderFieldDto {
    /// [`Assignment::name`].
    pub name: String,
    /// [`Assignment::value`]'s exact source text.
    pub value: String,
}

/// Project every [`Assignment`] a `fields()` iterator yields (a `\header`/`\paper`/`\layout`
/// block's own `fields()` accessor, shared by `Header`/`Paper`/`Layout` via `lilyparse`'s own
/// `structural_body_accessors!` macro) into [`HeaderFieldDto`]s, in source order. `None` when the
/// block itself is absent (no `\header`/`\paper`/`\layout` at this level) becomes an empty `Vec`,
/// never a distinct "absent" marker — a caller has no use for the difference between "no block"
/// and "a block with no fields."
pub(crate) fn project_fields(fields: impl Iterator<Item = Assignment>) -> Vec<HeaderFieldDto> {
    fields
        .filter_map(|assignment| {
            let name = assignment.name()?.text().to_owned();
            let value = assignment
                .value()
                .map(|value| element_text(&value))
                .unwrap_or_default();
            Some(HeaderFieldDto { name, value })
        })
        .collect()
}

/// The exact source text a [`SyntaxElement`] covers, whichever variant it is — `SyntaxElement`
/// itself has no `Display` impl (it wraps two types that each have their own `text()` instead).
fn element_text(element: &SyntaxElement) -> String {
    match element {
        SyntaxElement::Node(node) => node.text(),
        SyntaxElement::Token(token) => token.text().to_owned(),
    }
}

/// One `\score { … }`'s own metadata — never its music.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ScoreMetadataDto {
    /// This score's own `\header` fields, when it has one.
    pub header: Vec<HeaderFieldDto>,
    /// This score's own `\paper` fields.
    pub paper: Vec<HeaderFieldDto>,
    /// This score's own `\layout` fields.
    pub layout: Vec<HeaderFieldDto>,
}

/// One `\bookpart { … }`'s own metadata and the scores directly inside it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct BookPartMetadataDto {
    /// This bookpart's own `\header` fields.
    pub header: Vec<HeaderFieldDto>,
    /// This bookpart's own `\paper` fields.
    pub paper: Vec<HeaderFieldDto>,
    /// This bookpart's own `\layout` fields.
    pub layout: Vec<HeaderFieldDto>,
    /// Every `\score` directly inside this bookpart, in source order.
    pub scores: Vec<ScoreMetadataDto>,
}

/// One `\book { … }`'s own metadata, its bookparts, and any scores directly inside it (not
/// wrapped in a `\bookpart`) — [`lilyparse::ast::Book`] exposes both `scores()` and
/// `book_parts()` as independent accessors, so both are projected independently here too.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct BookMetadataDto {
    /// This book's own `\header` fields.
    pub header: Vec<HeaderFieldDto>,
    /// This book's own `\paper` fields.
    pub paper: Vec<HeaderFieldDto>,
    /// This book's own `\layout` fields.
    pub layout: Vec<HeaderFieldDto>,
    /// Every `\bookpart` directly inside this book, in source order.
    pub book_parts: Vec<BookPartMetadataDto>,
    /// Every `\score` directly inside this book (outside any `\bookpart`), in source order.
    pub scores: Vec<ScoreMetadataDto>,
}

/// Mirrors [`Nesting`] — every variant, none collapsed, per this module's own doc on the context
/// tree being a static approximation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ContextNestingDto {
    /// [`Nesting::NoParentToCheck`].
    NoParentToCheck,
    /// [`Nesting::Accepted`].
    Accepted,
    /// [`Nesting::Unexpected`].
    Unexpected,
    /// [`Nesting::UnknownContextType`].
    UnknownContextType {
        /// The unrecognised context type name.
        context_type: String,
    },
    /// [`Nesting::ParentTypeUnknown`].
    ParentTypeUnknown {
        /// The parent's own unrecognised context type name.
        context_type: String,
    },
}

impl From<&Nesting> for ContextNestingDto {
    fn from(nesting: &Nesting) -> Self {
        match nesting {
            Nesting::NoParentToCheck => Self::NoParentToCheck,
            Nesting::Accepted => Self::Accepted,
            Nesting::Unexpected => Self::Unexpected,
            Nesting::UnknownContextType(context_type) => Self::UnknownContextType {
                context_type: context_type.clone(),
            },
            Nesting::ParentTypeUnknown(context_type) => Self::ParentTypeUnknown {
                context_type: context_type.clone(),
            },
        }
    }
}

/// One node in the statically inferred context tree. Mirrors
/// [`lilyparse::semantic::context_tree::ContextNode`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ContextNodeDto {
    /// The context type, e.g. `"Staff"`, when known.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub context_type: Option<String>,
    /// The context's own name (`\context Staff = "name"`), when given.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub name: Option<String>,
    /// Where in the source this context was introduced.
    pub location: LocationDto,
    /// Index into [`ContextTreeDto::nodes`] of this node's parent, `None` at the root.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub parent: Option<usize>,
    /// Whether this nesting was statically confirmed valid, and if not, why not.
    pub nesting: ContextNestingDto,
}

/// The statically inferred context tree for one file — see this module's own doc for why "static
/// approximation" is load-bearing, not decorative, language.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ContextTreeDto {
    /// Every node, flat and parent-indexed, in source order — mirrors
    /// [`ContextTree::nodes`] exactly.
    pub nodes: Vec<ContextNodeDto>,
}

impl ContextTreeDto {
    /// Project `tree`. Every node's span is in `file`'s own coordinate space (`ContextNode::span`
    /// carries no `FileId` of its own — it is always built from one file at a time, so `file` is
    /// supplied by the caller rather than guessed from `files`), resolved to a real location via
    /// `files`.
    #[must_use]
    pub fn project(tree: &ContextTree, file: FileId, files: &BTreeMap<FileId, VfsPath>) -> Self {
        Self {
            nodes: tree
                .nodes
                .iter()
                .map(|node| ContextNodeDto {
                    context_type: node.context_type.clone(),
                    name: node.name.clone(),
                    location: resolve_location(files, Span::new(file, node.span)),
                    parent: node.parent,
                    nesting: ContextNestingDto::from(&node.nesting),
                })
                .collect(),
        }
    }
}

/// The full read-only projection, over one source file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ProjectMetadataDto {
    /// Every top-level (file-scope) `identifier = value` assignment — includes a file-level
    /// `\header`'s own fields (`SourceFile` has no dedicated `header()` accessor; a bare
    /// file-level `\header` block's fields surface here alongside any other top-level assignment,
    /// exactly as `lilyparse::ast::SourceFile::assignments()` reports them).
    pub file_assignments: Vec<HeaderFieldDto>,
    /// Every `\book`, in source order.
    pub books: Vec<BookMetadataDto>,
    /// Every `\score` at the top level (outside any `\book`), in source order.
    pub top_level_scores: Vec<ScoreMetadataDto>,
    /// The statically inferred context hierarchy, when the file's own `\version` names a
    /// supported LilyPond line this crate has a committed `BuiltinDb` for; `None` otherwise —
    /// never a guessed or empty-but-claimed-complete tree.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub context_tree: Option<ContextTreeDto>,
}

/// `project/metadata`'s parameters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ProjectMetadataParamsDto {
    /// The source file to explore, as a `file://` URI.
    pub source: String,
}

/// `project/metadata`'s response — `None` when `source` cannot be read or parsed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ProjectMetadataResultDto {
    /// The projection, when the file was found and parsed.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub metadata: Option<ProjectMetadataDto>,
}
