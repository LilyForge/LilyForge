// SPDX-License-Identifier: MIT OR Apache-2.0

//! Contextual-help targets shared by hover, completion, diagnostics and code actions.
//!
//! The language server does not know where one desktop session found its manuals: that is
//! `lilytool`/`lilybridge` state, deliberately above the parser and outside this transport-neutral
//! crate. It therefore returns an opaque `lilyforge-help:` target naming a manual symbol, a
//! manual search, or an exact entry in the versioned builtin catalogue. LilyForge handles that URI
//! locally; another LSP client may register the same
//! scheme or ignore it without losing the underlying language-service result.

use std::fmt::Write as _;
use std::str::FromStr as _;

use lilyparse::syntax::{SyntaxKind, SyntaxToken};

/// The client-side command attached to contextual-help code actions.
pub(crate) const OPEN_HELP_COMMAND: &str = "lilyforge.openHelp";

/// One offline help destination, expressed without a filesystem or web URL.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub(crate) enum HelpTarget {
    /// Resolve a LilyPond command through the installed manuals' own symbol index.
    DocsSymbol {
        /// Name without a leading backslash.
        symbol: String,
    },
    /// Search the manuals for a name that is not a backslash command.
    DocsSearch { query: String },
    /// Open one exact entry in the version-matched builtin catalogue.
    Catalog {
        /// `grob`, `property`, `interface`, or `context`.
        #[serde(rename = "catalog-kind")]
        catalog_kind: &'static str,
        /// Canonical LilyPond name.
        name: String,
    },
}

impl HelpTarget {
    /// A documentation-symbol target.
    pub(crate) fn docs_symbol(name: &str) -> Self {
        Self::DocsSymbol {
            symbol: name.trim_start_matches('\\').to_owned(),
        }
    }

    /// Search the installed manuals without interpreting the name as a command.
    pub(crate) fn docs_search(name: &str) -> Self {
        Self::DocsSearch {
            query: name.to_owned(),
        }
    }

    /// An exact catalogue target.
    pub(crate) fn catalog(kind: &'static str, name: &str) -> Self {
        Self::Catalog {
            catalog_kind: kind,
            name: name.to_owned(),
        }
    }

    /// Stable local URI used by Markdown links and `Diagnostic.codeDescription`.
    pub(crate) fn uri(&self) -> Option<lsp_types::Uri> {
        let rendered = match self {
            Self::DocsSymbol { symbol } => {
                format!("lilyforge-help://docs/symbol/{}", encode_segment(symbol))
            }
            Self::DocsSearch { query } => {
                format!("lilyforge-help://docs/search/{}", encode_segment(query))
            }
            Self::Catalog { catalog_kind, name } => format!(
                "lilyforge-help://catalog/{}/{}",
                encode_segment(catalog_kind),
                encode_segment(name)
            ),
        };
        lsp_types::Uri::from_str(&rendered).ok()
    }

    /// JSON argument attached to the client-side help command and diagnostics.
    pub(crate) fn json(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or(serde_json::Value::Null)
    }

    /// Concise Markdown link; the full manual prose remains in the documentation panel.
    pub(crate) fn markdown_link(&self, label: &str) -> String {
        self.uri()
            .map_or_else(String::new, |uri| format!("[{label}]({})", uri.as_str()))
    }

    /// Human-facing action title.
    pub(crate) fn action_title(&self) -> String {
        match self {
            Self::DocsSymbol { symbol } => {
                format!("Open documentation for `\\{symbol}`")
            }
            Self::DocsSearch { query } => format!("Search documentation for `{query}`"),
            Self::Catalog { catalog_kind, name } => {
                format!("Open {catalog_kind} `{name}` in the catalogue")
            }
        }
    }
}

/// A markup command has its own namespace, even when a music variable shares its name.
pub(crate) fn is_markup_command(token: &SyntaxToken) -> bool {
    token.kind() == SyntaxKind::CommandWord
        && token
            .parent()
            .is_some_and(|parent| parent.kind() == SyntaxKind::MarkupCommandCall)
}

/// Resolve references and assignment names through the same compilation-unit index as navigation.
/// Context aliases live in a separate namespace and never describe a music variable.
pub(crate) fn user_definition_at(
    index: &lilyparse::index::Index,
    file: lilycore::id::FileId,
    token: &SyntaxToken,
    db: &lilyparse::builtins::BuiltinDb,
) -> Option<lilycore::span::Span> {
    // These names belong to LilyPond's own configuration, even if a music assignment shares one.
    if matches!(
        builtin_kind(db, token),
        Some(
            BuiltinKind::ContextProperty
                | BuiltinKind::Translator
                | BuiltinKind::PaperVariable
                | BuiltinKind::HeaderField
        )
    ) || (token.kind() == SyntaxKind::CommandWord
        && matches!(builtin_kind(db, token), Some(BuiltinKind::Context)))
    {
        return None;
    }
    let span = lilycore::span::Span::new(file, token.text_range());
    index
        .references()
        .iter()
        .find(|reference| reference.span == span)
        .and_then(|reference| reference.resolved)
        .or_else(|| {
            index
                .definitions()
                .iter()
                .find(|definition| {
                    definition.span == span
                        && definition.kind == lilyparse::index::DefinitionKind::Assignment
                })
                .map(|definition| definition.span)
        })
}

/// One syntactic namespace. Hover and help actions must use this same classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BuiltinKind {
    Keyword,
    MusicFunction,
    MarkupCommand,
    MusicEvent,
    Grob,
    GrobProperty,
    Context,
    ContextProperty,
    Translator,
    /// A variable `\paper` defines or reads, assigned in `\paper` or `\layout`.
    PaperVariable,
    /// A field the default titling reads, assigned in `\header`.
    HeaderField,
}

/// `\paper` variables LilyPond reads but its default output definition leaves unset, so the
/// extracted scope cannot list them, and 2.24.x ships no description table either. From LilyPond
/// 2.26.0's `scm/lily/define-paper-variables.scm`, without the internal ones.
const UNSET_PAPER_VARIABLES: &[&str] = &[
    "annotate-spacing",
    "auto-first-page-number",
    "bookpart-level-page-numbering",
    "clip-regions",
    "debug-beam-scoring",
    "debug-slur-scoring",
    "debug-tie-scoring",
    "evenFooterMarkup",
    "horizontal-shift",
    "incipit-width",
    "inner-margin",
    "left-margin",
    "line-width",
    "max-systems-per-page",
    "min-systems-per-page",
    "orphan-penalty",
    "outer-margin",
    "output-filename",
    "output-suffix",
    "page-breaking-system-system-spacing",
    "page-count",
    "page-post-process",
    "page-spacing-weight",
    "print-all-headers",
    "ragged-last",
    "ragged-right",
    "right-margin",
    "system-count",
    "system-separator-markup",
    "systems-per-page",
];

/// An assignment name in an output definition or header that LilyPond itself gives a meaning.
/// Any other name there is the user's own.
fn block_variable_kind(
    db: &lilyparse::builtins::BuiltinDb,
    block: SyntaxKind,
    name: &str,
) -> Option<BuiltinKind> {
    match block {
        SyntaxKind::PaperBlock | SyntaxKind::LayoutBlock => (db
            .output_def_variables("paper")
            .is_some_and(|variables| variables.get(name).is_some())
            || db.paper_variable_doc(name).is_some()
            || UNSET_PAPER_VARIABLES.contains(&name))
        .then_some(BuiltinKind::PaperVariable),
        SyntaxKind::HeaderBlock => db
            .header_fields()
            .iter()
            .any(|field| field == name)
            .then_some(BuiltinKind::HeaderField),
        _ => None,
    }
}

/// Symbolic music bindings include their escape in the extracted database; word bindings do not.
pub(crate) fn builtin_name(token: &SyntaxToken) -> &str {
    if token.kind() == SyntaxKind::CommandWord {
        token.text().trim_start_matches('\\')
    } else {
        token.text()
    }
}

/// Classify by the token's role, before asking a versioned catalogue about its name.
pub(crate) fn builtin_kind(
    db: &lilyparse::builtins::BuiltinDb,
    token: &SyntaxToken,
) -> Option<BuiltinKind> {
    let name = builtin_name(token);
    if is_markup_command(token) {
        return db.markup_command(name).map(|_| BuiltinKind::MarkupCommand);
    }
    // Symbolic functions are stored under their escaped spelling (\=, \*, \%). The lexer
    // correctly calls these shorthand tokens, so a CommandWord-only lookup misses them.
    if matches!(
        token.kind(),
        SyntaxKind::Shorthand | SyntaxKind::Punct | SyntaxKind::VoiceSeparator
    ) {
        return token
            .parent()
            .filter(|parent| {
                !matches!(
                    parent.kind(),
                    SyntaxKind::MarkupExpr | SyntaxKind::MarkupList | SyntaxKind::MarkupCommandCall
                )
            })
            .and_then(|_| {
                db.music_function(name)
                    .map(|_| BuiltinKind::MusicFunction)
                    .or_else(|| {
                        db.predefined_music_event(name)
                            .map(|_| BuiltinKind::MusicEvent)
                    })
            });
    }
    if token.kind() == SyntaxKind::CommandWord {
        if db.extra_command_description(name).is_some() {
            return Some(BuiltinKind::Keyword);
        }
        if db.music_function(name).is_some() {
            return Some(BuiltinKind::MusicFunction);
        }
        if db.predefined_music_event(name).is_some() {
            return Some(BuiltinKind::MusicEvent);
        }
        // A backslash context type selects a definition only inside a context-definition block.
        return token
            .parent()
            .is_some_and(|node| {
                std::iter::successors(Some(node), lilyparse::syntax::SyntaxNode::parent)
                    .any(|ancestor| ancestor.kind() == SyntaxKind::ContextDefBlock)
            })
            .then(|| db.context(name).map(|_| BuiltinKind::Context))
            .flatten();
    }
    if token.kind() != SyntaxKind::Word {
        return None;
    }
    let parent = token.parent()?;
    match parent.kind() {
        SyntaxKind::PropertyPath => property_path_kind(db, token, &parent),
        SyntaxKind::NewContextExpr => db.context(name).map(|_| BuiltinKind::Context),
        SyntaxKind::Assignment => {
            let first = parent
                .children_with_tokens()
                .filter_map(|child| child.as_token().cloned())
                .find(|child| child.kind() == SyntaxKind::Word)?;
            let block =
                std::iter::successors(Some(parent.clone()), lilyparse::syntax::SyntaxNode::parent)
                    .find(|node| {
                        matches!(
                            node.kind(),
                            SyntaxKind::WithBlock
                                | SyntaxKind::ContextDefBlock
                                | SyntaxKind::HeaderBlock
                                | SyntaxKind::PaperBlock
                                | SyntaxKind::LayoutBlock
                                | SyntaxKind::MidiBlock
                        )
                    });
            if first.text_range() != token.text_range() {
                return None;
            }
            match block?.kind() {
                SyntaxKind::WithBlock | SyntaxKind::ContextDefBlock => db
                    .context_property(name)
                    .map(|_| BuiltinKind::ContextProperty),
                block => block_variable_kind(db, block, name),
            }
        }
        SyntaxKind::MusicFunctionCall => {
            let command = parent
                .children_with_tokens()
                .filter_map(|child| child.as_token().cloned())
                .find(|child| child.kind() == SyntaxKind::CommandWord)?;
            match command.text() {
                "\\consists" | "\\remove" => db.translator(name).map(|_| BuiltinKind::Translator),
                "\\accepts" | "\\denies" | "\\alias" | "\\defaultchild" => {
                    db.context(name).map(|_| BuiltinKind::Context)
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// Position within a dotted path determines the namespace. Nested alist keys are not top-level
/// properties, even when they have the same spelling as a catalogue property.
fn property_path_kind(
    db: &lilyparse::builtins::BuiltinDb,
    token: &SyntaxToken,
    path: &lilyparse::syntax::SyntaxNode,
) -> Option<BuiltinKind> {
    let words: Vec<_> = path
        .children_with_tokens()
        .filter_map(|child| child.as_token().cloned())
        .filter(|child| child.kind() == SyntaxKind::Word)
        .collect();
    let position = words
        .iter()
        .position(|word| word.text_range() == token.text_range())?;
    let name = token.text();
    match path.parent()?.kind() {
        SyntaxKind::SetStmt | SyntaxKind::UnsetStmt => {
            let property = usize::from(words.len() > 1);
            match position.cmp(&property) {
                std::cmp::Ordering::Less => db.context(name).map(|_| BuiltinKind::Context),
                std::cmp::Ordering::Equal => db
                    .context_property(name)
                    .map(|_| BuiltinKind::ContextProperty),
                std::cmp::Ordering::Greater => None,
            }
        }
        SyntaxKind::OverrideStmt | SyntaxKind::RevertStmt | SyntaxKind::TweakStmt => {
            if words.len() == 1 {
                return (path.parent()?.kind() == SyntaxKind::TweakStmt)
                    .then(|| db.grob_property(name).map(|_| BuiltinKind::GrobProperty))
                    .flatten();
            }
            let grob = usize::from(words.len() > 2 && db.grob(words[0].text()).is_none());
            if position < grob {
                db.context(name).map(|_| BuiltinKind::Context)
            } else if position == grob {
                db.grob(name).map(|_| BuiltinKind::Grob)
            } else if position == grob + 1 {
                db.grob_property(name).map(|_| BuiltinKind::GrobProperty)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// A help destination for the same builtin classification hover uses.
pub(crate) fn target_for_token(
    db: &lilyparse::builtins::BuiltinDb,
    token: &SyntaxToken,
) -> Option<HelpTarget> {
    let name = builtin_name(token);
    Some(match builtin_kind(db, token)? {
        BuiltinKind::Grob => HelpTarget::catalog("grob", name),
        BuiltinKind::GrobProperty => HelpTarget::catalog("property", name),
        BuiltinKind::Context => HelpTarget::catalog("context", name),
        BuiltinKind::ContextProperty
        | BuiltinKind::Translator
        | BuiltinKind::PaperVariable
        | BuiltinKind::HeaderField => HelpTarget::docs_search(name),
        BuiltinKind::MusicEvent if token.kind() != SyntaxKind::CommandWord => {
            let event = db.predefined_music_event(name)?;
            HelpTarget::docs_search(if event.event_name.is_empty() {
                name
            } else {
                &event.event_name
            })
        }
        BuiltinKind::Keyword
        | BuiltinKind::MusicFunction
        | BuiltinKind::MarkupCommand
        | BuiltinKind::MusicEvent => HelpTarget::docs_symbol(name),
    })
}

/// Like [`target_for_token`], but an unknown backslash command still has an honest manual-search
/// destination. It does not claim the command exists; the documentation panel may answer with no
/// result or ranked candidates. Names known only in the other namespace are excluded: a manual
/// hit in the wrong namespace would misrepresent the source.
pub(crate) fn target_for_token_or_command(
    db: &lilyparse::builtins::BuiltinDb,
    token: &SyntaxToken,
) -> Option<HelpTarget> {
    target_for_token(db, token).or_else(|| {
        let name = token.text().trim_start_matches('\\');
        let other_namespace = if is_markup_command(token) {
            db.music_function(name).is_some()
                || db.extra_command_description(name).is_some()
                || db.predefined_music_event(name).is_some()
                || db.context(name).is_some()
        } else {
            db.markup_command(name).is_some()
        };
        (token.kind() == SyntaxKind::CommandWord && !other_namespace)
            .then(|| HelpTarget::docs_symbol(name))
    })
}

fn encode_segment(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(&mut encoded, "%{byte:02X}");
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn targets_are_local_and_path_encoded() {
        let target = HelpTarget::docs_symbol("\\foo bar");
        assert_eq!(
            target.uri().unwrap().as_str(),
            "lilyforge-help://docs/symbol/foo%20bar"
        );
        assert_eq!(
            HelpTarget::catalog("property", "bound-details")
                .uri()
                .unwrap()
                .as_str(),
            "lilyforge-help://catalog/property/bound-details"
        );
    }
}
