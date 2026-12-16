// SPDX-License-Identifier: MIT OR Apache-2.0

//! `\include` and `\version` extraction: pure syntax, no filesystem, no resolution — the seam that
//! keeps `lilyparse` free of any dependency on `lilyproject`.
//!
//! # No `FileId`, no `Span`, no `lilytool` version type
//!
//! [`IncludeSite`] and [`VersionDirective`] use [`TextRange`], not `lilycore::span::Span`: a `Span`
//! embeds a `lilycore::id::FileId`, and this crate's [`crate::parser::Parse`] carries no file
//! identity at all — `parse` is built from a [`lilycore::text::Text`] alone. A caller with a real
//! `FileId` (`lilyproject::include::CstScanner`, in practice) attaches one itself; giving this
//! module's own types a placeholder `FileId` merely to match `Span`'s shape would smuggle
//! `lilyproject`'s domain knowledge into `lilyparse` through the back door of a type, which is
//! exactly the mistake the crate's dependency direction forbids.
//!
//! For the same reason, [`VersionDirective::version`] is [`LilyPondVersionText`] — the directive's
//! raw string content, unescaped, not a parsed `lilytool::identify::LilyPondVersion`: that parser
//! lives in `lilytool`, a crate `lilyparse` must never depend on (`layers.toml`'s one `lilyparse`
//! `[[forbidden]]` entry is `lilyparse → lilybuild`, but no edge onto `lilyproject` or `lilytool`
//! is acceptable either — `lilyparse` depends on `lilycore` only). A caller with access to
//! `lilytool` parses this text itself, exactly as `lilyproject::include::LineScanner` already does.
//!
//! # What this module deliberately does not do
//!
//! It does not detect a second `\version` statement, and it does not validate that a `\version`'s
//! text is a recognisable version string — both are judgements `lilyproject::include::LineScanner`
//! makes and reports as `Diagnostic` notes, and `Directives` carries no diagnostics at all (turning
//! a problem into a `Diagnostic` with a real code is [`crate::diagnostics`]' job).
//! [`scan_directives`] reports the first *syntactically complete* `\version` — a `Version` node
//! with a string child — full stop; a caller that wants `LineScanner`'s fuller "first one that
//! parses, note every problem along the way" behaviour walks [`crate::ast::VersionDirective`]
//! instances itself, exactly as `lilyproject::include::CstScanner` does.

use lilycore::span::TextRange;

use crate::ast::{
    AstNode, AstToken, IncludeDirective, SourceFile, VersionDirective as AstVersionDirective,
};
use crate::parser::Parse;

/// The raw text of a `\version "…"` directive's argument, unescaped — not yet parsed into a
/// structured version. See this module's documentation for why: that parser
/// (`lilytool::identify::LilyPondVersion`) lives in a crate `lilyparse` must never depend on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LilyPondVersionText(String);

impl LilyPondVersionText {
    /// The version text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for LilyPondVersionText {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

/// One `\include "…"` found by [`scan_directives`], matching
/// `lilyproject::include::IncludeSite`'s shape (`spelling` and a position) without its `FileId`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncludeSite {
    /// The included name, unescaped, exactly as it would be looked up on disk.
    pub spelling: String,
    /// The range of the string literal itself — not the whole `\include` statement — matching
    /// `lilyproject::include::IncludeSite::span`'s own documented convention, so that a document
    /// link points at the string, not the keyword.
    pub span: TextRange,
}

/// The file's first syntactically complete `\version "…"`, found by [`scan_directives`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionDirective {
    /// The version text.
    pub version: LilyPondVersionText,
    /// The range of the string literal itself.
    pub span: TextRange,
}

/// What one file's directives amount to, syntactically — no resolution, no filesystem, no
/// diagnostics.
#[derive(Debug, Clone, Default)]
pub struct Directives {
    /// The first syntactically complete `\version`, if any.
    pub version: Option<VersionDirective>,
    /// Every syntactically complete `\include`, in source order. An `\include` not immediately
    /// followed by a string literal (a recovered, malformed directive) is not represented here —
    /// a caller that needs to know about it walks [`crate::ast::IncludeDirective`] instances
    /// itself and checks [`crate::ast::IncludeDirective::path`] for `None`.
    pub includes: Vec<IncludeSite>,
}

/// Extracts every `\include` and the first `\version` from `parse`, as pure syntax.
///
/// Walks the whole tree (`crate::syntax::SyntaxNode::descendants`) rather than only
/// [`crate::parser::Parse::top_level`]: the grammar only ever builds a
/// [`crate::syntax::SyntaxKind::IncludeStmt`]/[`crate::syntax::SyntaxKind::Version`] node from
/// `crate::parser::structure`'s top-level dispatch today, so the two are equivalent in practice,
/// but a whole-tree walk does not silently stop matching a future grammar change that recognises
/// either directive somewhere else — matching this function's contract ("every `\include`") by
/// construction rather than by an assumption about where one can appear.
///
/// `\include`/`\version` sites inside a comment, a string, or embedded Scheme are excluded by
/// construction: the parser never produces one of these node kinds from text inside a
/// [`crate::syntax::SyntaxKind::LineComment`]/[`crate::syntax::SyntaxKind::BlockComment`]/
/// [`crate::syntax::SyntaxKind::String`]/[`crate::syntax::SyntaxKind::SchemeExpr`] token or
/// subtree — the improvement `lilyproject::include::CstScanner` documents over
/// `lilyproject::include::LineScanner`'s hand-written comment/string tracking.
///
/// # Examples
///
/// ```
/// use lilycore::text::Text;
/// use lilyparse::directives::scan_directives;
/// use lilyparse::parser::parse;
///
/// let text = Text::from_str("\\version \"2.24.0\"\n\\include \"parts/violin.ily\"\n")
///     .expect("valid text");
/// let directives = scan_directives(&parse(&text));
/// assert_eq!(directives.version.expect("a version").version.as_str(), "2.24.0");
/// assert_eq!(directives.includes.len(), 1);
/// assert_eq!(directives.includes[0].spelling, "parts/violin.ily");
/// ```
#[must_use]
pub fn scan_directives(parse: &Parse) -> Directives {
    let Some(file) = SourceFile::cast(parse.syntax()) else {
        return Directives::default();
    };

    let version = file
        .syntax()
        .descendants()
        .find_map(AstVersionDirective::cast)
        .and_then(|directive| directive.version())
        .map(|string| VersionDirective {
            version: LilyPondVersionText(string.value()),
            span: string.syntax().text_range(),
        });

    let includes = file
        .syntax()
        .descendants()
        .filter_map(IncludeDirective::cast)
        .filter_map(|directive| directive.path())
        .map(|string| IncludeSite {
            spelling: string.value(),
            span: string.syntax().text_range(),
        })
        .collect();

    Directives { version, includes }
}
