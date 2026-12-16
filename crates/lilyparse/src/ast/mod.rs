// SPDX-License-Identifier: MIT OR Apache-2.0

//! The typed AST layer: zero-copy, `rust-analyzer`-style typed views over
//! [`crate::syntax::SyntaxNode`]/[`crate::syntax::SyntaxToken`], for consumers (the semantic model,
//! the formatter and the diagnostics) that want `note.pitch()`, `chord.pitches()`,
//! `assignment.name()` rather than a raw [`crate::syntax::SyntaxKind`] match.
//!
//! # Total, cheap, never a parse
//!
//! Every [`AstNode`]/[`AstToken`] implementor is a thin wrapper holding only the underlying
//! [`crate::syntax::SyntaxNode`]/[`crate::syntax::SyntaxToken`] — constructing one costs nothing
//! beyond the `cast` check itself, and every accessor returns `Option`, never panics, even on a
//! deliberately malformed or partially-recovered tree from `crate::parser`'s error recovery. A
//! half-typed `\score` block still casts to [`nodes::Score`]; its accessors simply return fewer
//! `Some`s.
//!
//! See this crate's `ast::node` module documentation for why this layer has two traits, [`AstNode`]
//! and [`AstToken`], rather than one — a handful of constructs (spanners, string literals, lyric
//! syllables/hyphens/extenders) are bare tokens in the parser's tree, never wrapped in a dedicated
//! node kind, and casting from a token is what [`AstToken`] is for.
//!
//! # Example
//!
//! ```
//! use lilycore::text::Text;
//! use lilyparse::ast::{AstNode, SourceFile};
//! use lilyparse::parser::parse;
//!
//! let text = Text::from_str("\\version \"2.24.0\"\n{ c4 d4 e4 f4 }").expect("valid text");
//! let parse_result = parse(&text);
//! let file = SourceFile::cast(parse_result.syntax()).expect("the root always casts");
//!
//! let version = file.version().expect("a \\version directive");
//! assert_eq!(version.version().expect("a version string").value(), "2.24.0");
//! ```

mod node;
mod nodes;

pub use node::{AstNode, AstToken};
pub use nodes::{
    Alternative, Assignment, Book, BookPart, Chord, ChordModeChord, ChordPitch, ContextDef,
    DrumModeMusic, DrumModeNote, Duration, FigureModeGroup, Header, IncludeDirective,
    LanguageDirective, Layout, LyricItem, LyricItemKind, LyricMusic, Markup, MarkupCommandCall,
    MarkupList, Midi, MusicFunctionCall, NewContext, Note, NoteKind, OnceModifier, OverrideStmt,
    Paper, PostfixEvent, PropertyPath, Repeat, Rest, RevertStmt, SchemeExpr, Score,
    SequentialMusic, SetStmt, SimultaneousMusic, Skip, SourceFile, SpannerEdge, SpannerKind,
    SpannerToken, StringLit, Tuplet, TweakStmt, UnsetStmt, VersionDirective, With,
};
