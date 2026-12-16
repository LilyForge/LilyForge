// SPDX-License-Identifier: MIT OR Apache-2.0

//! Context-aware completion.
//!
//! *What the user is in the middle of typing* is read off the plain text of the current line up to
//! the cursor, not off the CST: LilyPond's grammar makes that question ambiguous by nature (an
//! incomplete `\override Staff.NoteHead.` has no complete parse tree to walk), and a textual read
//! of "what immediately precedes the cursor" is both simpler and exactly what every production LSP
//! completion engine falls back to for the same reason.
//!
//! The CST answers the questions it can answer unambiguously. The fallback "user-defined variables
//! in scope" branch reads the cross-file `Index`, not the raw text. And **which block the cursor is
//! inside** is a CST question rather than a brace-counting one: `\with { … }` and `\context { … }`
//! open on one line and are typed into on another, so a line-prefix read cannot see them at all,
//! while the parser's error recovery gives an unterminated `\with {` a `WithBlock` node covering
//! everything typed so far — which is the state the block is in for most of the time anyone is
//! typing in it.
//!
//! Where a context's own properties can be ranked ahead of the rest, they are **ranked, never
//! filtered** — see [`lilyparse::builtins::BuiltinDb::context_relevant_properties`] for the
//! verified reason. The same rule governs every other place a more specific vocabulary meets a more
//! general one: `\key`'s modes and a block's own commands are ranked ahead of the command list,
//! never substituted for it, because `\key c \myScale` and `\with { \magnifyStaff #2 }` are both
//! legal.
//!
//! # The situations are a table
//!
//! [`SITUATIONS`] is the list of `(name, producer)` pairs [`LanguageServer::completion`] walks, so
//! that adding a situation is an edit to one table rather than to control flow. Its own
//! documentation carries the two ordering constraints that matter and the reason a producer owns
//! an empty answer instead of falling through.
//!
//! # The mode filter
//!
//! The command list is filtered by the cursor's lexical mode ([`CursorMode`]): a markup command is
//! not legal in music, and a music function is not legal inside a markup body. The mode is read
//! off the CST rather than by re-lexing the prefix — the tree is parsed and memoised already, and
//! the walk is proportional to nesting depth rather than to file size. What is *not* filtered is
//! the category nothing records modes for; see [`command_items`].
//!
//! # What an item says about itself
//!
//! Every item's `detail` ends `— LilyPond <version>`, naming the release the word was extracted
//! from, because a word is only true of a release. What precedes it says what kind of word it is
//! (`clef`, `engraver`, `\paper variable, default 15.0`, a property's type predicate). A
//! documentation link is attached only where `crate::help::HelpTarget::catalog` has somewhere to
//! point — the catalog's grobs, properties, interfaces and contexts — since a link to an entry
//! that does not exist is worse than no link.

use std::collections::HashSet;

use lilycore::cancel::CancellationToken;
use lilycore::span::TextRange;
use lilycore::text::Text;
use lilyparse::ast::{AstNode, NewContext};
use lilyparse::builtins::schema::{SchemeValue, TranslatorKind};
use lilyparse::builtins::BuiltinDb;
use lilyparse::syntax::{SyntaxKind, SyntaxNode};
use lsp_types::{
    CompletionItem, CompletionItemKind, CompletionResponse, Documentation, InsertTextFormat,
    MarkupContent, MarkupKind,
};

use crate::negotiate;
use crate::server::LanguageServer;

impl LanguageServer {
    /// `None` for a document that is not open or an already-cancelled `token`; an empty list (never
    /// `None`) when the context is recognised but nothing matches — "no completion at all, rather
    /// than a guess, where the value space is open-ended" applies to *values*, not to "nothing
    /// under the cursor happened to match," which is a normal, answerable query.
    #[must_use]
    #[allow(clippy::needless_pass_by_value)] // matches this module's API and the LSP dispatch idiom — see `server::initialize`'s own comment.
    pub fn completion(
        &self,
        params: lsp_types::CompletionParams,
        token: &CancellationToken,
    ) -> Option<CompletionResponse> {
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
        let line = line_prefix_before(&text, offset)?;
        let db = crate::server::builtin_db_for_text(&text);

        let snapshot = self.host.snapshot();
        let (block, mode) = snapshot.parse(file, token).map_or_else(
            || (None, CursorMode::Other),
            |parse| {
                let root = parse.syntax();
                (enclosing_block(&root, offset), cursor_mode(&root, offset))
            },
        );

        // The command situation needs these too: a reference to a user-defined variable is
        // spelled `\name`, which is the shape a command has, so the two are one list at the
        // cursor even though they come from different places. Deferred rather than computed here
        // — see `VariableSource`.
        let variables = VariableSource {
            loaded: std::cell::OnceCell::new(),
            load: Box::new(|| {
                let root_file = crate::navigation::compilation_root_for(self, file, &path, token);
                snapshot
                    .index(root_file, token)
                    .map_or_else(Vec::new, |index| {
                        let mut names: Vec<String> = index
                            .definitions()
                            .iter()
                            .map(|definition| definition.name.clone())
                            .collect();
                        names.sort();
                        names.dedup();
                        names
                    })
            }),
        };

        token.check().ok()?;
        let cursor = Cursor {
            line: &line,
            db,
            block: block.as_ref(),
            mode,
            path: &path,
            project: self.workspace.project_containing(&path),
            variables: &variables,
        };
        for (_, produce) in SITUATIONS {
            if let Some(items) = produce(&cursor) {
                return Some(items.into());
            }
        }

        Some(
            variables
                .names()
                .iter()
                .map(|name| simple_item(name, CompletionItemKind::VARIABLE))
                .collect::<Vec<_>>()
                .into(),
        )
    }
}

/// Everything a producer reads: the line up to the cursor, the version-matched vocabulary, which
/// block and which lexical mode the cursor is in, and the project the file belongs to.
///
/// Deliberately not the whole server: the one situation that needs more than this — the cross-file
/// `Index` of user-defined variables — is the fallback after the table, in
/// [`LanguageServer::completion`] itself, where the snapshot and the cancellation token already
/// are.
struct Cursor<'a> {
    /// The current line, up to but not including the cursor.
    line: &'a str,
    /// The database for this file's `\version`.
    db: &'a BuiltinDb,
    /// The innermost block containing the cursor, read off the CST.
    block: Option<&'a Block>,
    /// The lexical mode the CST puts the cursor in — the lexer's mode stack, as far as the tree
    /// records it.
    mode: CursorMode,
    /// The document being completed in, and the project it belongs to, for the one situation
    /// whose vocabulary is the workspace rather than LilyPond.
    path: &'a lilycore::vfs::VfsPath,
    project: Option<&'a lilyproject::model::Project>,
    /// The user-defined variables in scope, from the cross-file `Index` — computed on first use.
    variables: &'a VariableSource<'a>,
}

/// The cross-file `Index`'s variable names, loaded at most once and only if a situation asks.
///
/// Two of the situations need them and the rest do not, and the index query is the most expensive
/// thing a completion can touch. Loading it eagerly cost every situation 1.7 ms on the large
/// fixture — measured, not assumed, by `benches/lilyls.rs`'s `completion/music-glyph`, which needs
/// no variables at all. So it is loaded on first use, and a request that never asks never pays.
struct VariableSource<'a> {
    loaded: std::cell::OnceCell<Vec<String>>,
    load: Box<dyn Fn() -> Vec<String> + 'a>,
}

impl VariableSource<'_> {
    /// The variable names in scope, sorted and deduplicated.
    fn names(&self) -> &[String] {
        self.loaded.get_or_init(|| (self.load)())
    }
}

/// The lexical situation at the cursor, to the extent the mode filter can act on it.
///
/// The lexer's mode stack has ten variants; this has three, because the question a completion asks
/// of it has three answers. Lyric, chord, drum and figure mode collapse into [`CursorMode::Other`]
/// deliberately: nothing in the builtin database records which commands are legal only in one of
/// them, and a command whose legal modes cannot be determined is legal everywhere.
///
/// Read off the CST rather than by re-lexing the text before the cursor: the tree is already
/// parsed and memoised, the walk is proportional to nesting depth rather than to file size, and
/// the same walk already finds the enclosing block.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CursorMode {
    /// Inside a `\markup`/`\markuplist` body, where markup commands are the vocabulary and a
    /// music function is not legal at all.
    Markup,
    /// Inside a `#( … )` datum, where the vocabulary is Scheme.
    Scheme,
    /// Music, lyrics, chords, drums, figures — everywhere else.
    Other,
}

/// One situation's answer: `None` when the situation does not apply and the next should be tried,
/// `Some(items)` when it does — **including `Some(vec![])`**.
///
/// That empty-but-recognised answer is the whole reason this is not "the first non-empty result
/// wins": `thickness = ` is a recognised situation whose honest answer is nothing (no completion at
/// all, rather than a guess, where the value space is open-ended), and falling through from it to a
/// more general producer would answer a question about a *value* with a list of commands. A
/// situation that recognises itself owns the answer, empty or not.
type Producer = fn(&Cursor<'_>) -> Option<Vec<CompletionItem>>;

/// The situations, in the order they are tried, as data.
///
/// Order is the only mechanism by which a more specific situation shadows a more general one, so
/// the two pairs that genuinely overlap are commented where they sit. Everything else is
/// independent, and is grouped by what it reads rather than by precedence.
///
/// The name in each row is for a reader of this table, and for the documentation that mirrors it
/// in `docs/EDITORS.md`; nothing dispatches on it.
const SITUATIONS: &[(&str, Producer)] = &[
    ("value after `property =`", value_after_equals),
    (
        "string value after `property = #\"`",
        string_value_after_equals,
    ),
    ("`\\musicglyph #\"`", music_glyph_argument),
    ("`\\clef`", clef_argument),
    // Before `command after \`, which would otherwise answer `\key c \maj` with the general
    // command list: the mode words are the specific answer there.
    ("`\\key <pitch> \\`", key_mode_argument),
    ("`\\repeat`", repeat_type_argument),
    ("`\\accidentalStyle`", accidental_style_argument),
    ("`\\language`", pitch_language_argument),
    ("`\\include`", include_path_argument),
    // Before the Scheme-word situation, which the `#'(` also satisfies: inside a markup
    // `\override` the word being typed is a property name, not a procedure name.
    ("`\\markup \\override #'(`", markup_override_property),
    ("a word inside `#( … )`", scheme_word),
    ("command after `\\`", command_after_backslash),
    ("`\\set` / `\\unset`", set_unset_situation),
    ("`\\override Context.Grob.`", grob_property_after_dot),
    // After `\override Context.Grob.`, not before: `\override NoteHead.` satisfies both this and
    // that, and only that one has the grob's properties to offer.
    ("after a keyword taking a name", after_keyword),
    ("inside a block", inside_block),
];

/// `property = ` → the values that property can take, where they are enumerable at all.
fn value_after_equals(cursor: &Cursor<'_>) -> Option<Vec<CompletionItem>> {
    let property_name = property_name_before_equals(cursor.line)?;
    Some(boolean_value_items(cursor.db, property_name))
}

/// `midiInstrument = #"acou` → the MIDI instrument names.
///
/// Every other property answers nothing rather than something: a string value's space is open
/// unless a vocabulary defines it, and this situation shadows every later one precisely so that a
/// half-typed string is never answered with the enclosing block's word list. `font-name`'s families
/// need the platform layer, not this database.
fn string_value_after_equals(cursor: &Cursor<'_>) -> Option<Vec<CompletionItem>> {
    let (property_name, partial) = string_value_prefix(cursor.line)?;
    let db = cursor.db;
    let items = match property_name {
        "midiInstrument" => {
            word_items(db, db.midi_instruments(), partial, "MIDI instrument", VALUE)
        }
        _ => Vec::new(),
    };
    Some(items)
}

/// `\musicglyph #"cle` → the glyph names of the Emmentaler font this release ships.
fn music_glyph_argument(cursor: &Cursor<'_>) -> Option<Vec<CompletionItem>> {
    let partial = argument_after(cursor.line, &["\\musicglyph"])?;
    let db = cursor.db;
    Some(word_items(
        db,
        db.music_glyphs(),
        partial,
        "music glyph",
        VALUE,
    ))
}

/// `\clef tr` and `\clef "tr` → the clef names. Both spellings are legal, so the opening quote
/// belongs to the delimiter rather than to the word being completed.
fn clef_argument(cursor: &Cursor<'_>) -> Option<Vec<CompletionItem>> {
    let partial = argument_after(cursor.line, &["\\clef"])?;
    let db = cursor.db;
    Some(word_items(db, db.clefs(), partial, "clef", VALUE))
}

/// `\key c \maj` → the modes, ranked ahead of the general command list rather than replacing it.
///
/// `\key c \myScale` is legal — a user-defined scale is an ordinary variable — so replacing the
/// list would hide a name the user themselves defined. This is the same rule `command_items`
/// already applies to a block's own commands, for the same reason.
fn key_mode_argument(cursor: &Cursor<'_>) -> Option<Vec<CompletionItem>> {
    let prefix = key_mode_prefix(cursor.line)?;
    let db = cursor.db;
    let leading: Vec<CompletionItem> = db
        .key_modes()
        .iter()
        .filter(|mode| mode.starts_with(prefix))
        .map(|mode| vocabulary_command_item(db, mode, "key mode"))
        .collect();
    Some(command_items(cursor, prefix, leading))
}

/// `\repeat vo` → the type words.
fn repeat_type_argument(cursor: &Cursor<'_>) -> Option<Vec<CompletionItem>> {
    let partial = argument_after(cursor.line, &["\\repeat"])?;
    let db = cursor.db;
    Some(word_items(
        db,
        &db.repeat_types().words,
        partial,
        "repeat type",
        CompletionItemKind::ENUM_MEMBER,
    ))
}

/// `\accidentalStyle mod` → contexts and styles; `\accidentalStyle Staff.mod` → styles alone,
/// where a context name is no longer a legal continuation. The argument is a symbol list, so the
/// two are separated by a dot exactly as `\set`'s are.
fn accidental_style_argument(cursor: &Cursor<'_>) -> Option<Vec<CompletionItem>> {
    let argument = argument_after(cursor.line, &["\\accidentalStyle"])?;
    let db = cursor.db;
    let (partial, has_context_path) = match argument.rsplit_once('.') {
        Some((_, partial)) => (partial, true),
        None => (argument, false),
    };
    let mut items = Vec::new();
    if !has_context_path {
        items.extend(catalog_items(db, db.context_names(), partial, "context"));
    }
    items.extend(word_items(
        db,
        db.accidental_styles(),
        partial,
        "accidental style",
        CompletionItemKind::ENUM_MEMBER,
    ));
    Some(items)
}

/// `\language "eng` → the note-name languages this release defines.
fn pitch_language_argument(cursor: &Cursor<'_>) -> Option<Vec<CompletionItem>> {
    let partial = argument_after(cursor.line, &["\\language"])?;
    let db = cursor.db;
    let languages: Vec<String> = db
        .pitch_languages()
        .into_iter()
        .map(str::to_owned)
        .collect();
    Some(word_items(
        db,
        &languages,
        partial,
        "note-name language",
        VALUE,
    ))
}

/// `\include "par` → the project's own LilyPond sources, spelled relative to the including file's
/// directory.
///
/// That spelling is not a convenience: the including file's own directory is the **first** entry
/// of LilyPond's include search path (`crates/lilyproject/src/include.rs` records the measured
/// order), so a path relative to it resolves the way the completion promises, including through
/// the `../` segments a sibling directory needs.
///
/// The vocabulary is the project index, which `lilyproject` has already scanned and keeps current
/// — not a fresh directory read on a keystroke. A file outside any project, or a project that has
/// not been opened, offers nothing rather than a guess at the filesystem.
fn include_path_argument(cursor: &Cursor<'_>) -> Option<Vec<CompletionItem>> {
    let partial = argument_after(cursor.line, &["\\include"])?;
    let Some(project) = cursor.project else {
        return Some(Vec::new());
    };
    let Some(directory) = cursor.path.parent() else {
        return Some(Vec::new());
    };
    let mut spellings: Vec<String> = project
        .index()
        .files()
        .filter(|file| {
            matches!(
                file.role,
                lilyproject::model::FileRole::Score
                    | lilyproject::model::FileRole::Included
                    | lilyproject::model::FileRole::Standalone
            )
        })
        // A file cannot include itself: that is a cycle, which `lilyproject` reports as one.
        .filter(|file| &file.path != cursor.path)
        .filter_map(|file| relative_spelling(&directory, &file.path))
        .filter(|spelling| spelling.starts_with(partial))
        .collect();
    spellings.sort();
    spellings.dedup();
    Some(
        spellings
            .into_iter()
            .map(|spelling| CompletionItem {
                label: spelling,
                kind: Some(CompletionItemKind::FILE),
                detail: Some("project file".to_owned()),
                ..Default::default()
            })
            .collect(),
    )
}

/// `\markup \override #'(font-` → the properties a markup `\override` can set.
///
/// Three interfaces: the font, text and instrument-specific-markup interfaces are what markup's own
/// `\override` reads, and each one's property list is already extracted. An interface this release
/// does not define contributes nothing rather than failing the situation.
fn markup_override_property(cursor: &Cursor<'_>) -> Option<Vec<CompletionItem>> {
    let partial = markup_override_prefix(cursor.line)?;
    let db = cursor.db;
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    for interface_name in MARKUP_OVERRIDE_INTERFACES {
        let Some(interface) = db.interface(interface_name) else {
            continue;
        };
        for property in &interface.properties {
            if !property.starts_with(partial) || !seen.insert(property.clone()) {
                continue;
            }
            let detail = db
                .grob_property(property)
                .map(|info| format!("{} — LilyPond {}", info.type_predicate, db.version()));
            items.push(CompletionItem {
                label: property.clone(),
                kind: Some(CompletionItemKind::PROPERTY),
                detail,
                documentation: completion_documentation(&crate::help::HelpTarget::catalog(
                    "property", property,
                )),
                ..Default::default()
            });
        }
    }
    Some(items)
}

/// The interfaces a markup `\override` draws its properties from.
const MARKUP_OVERRIDE_INTERFACES: &[&str] = &[
    "font-interface",
    "text-interface",
    "instrument-specific-markup-interface",
];

/// `#(ly:gr` → LilyPond's own Scheme API.
///
/// Only inside a Scheme datum, and only the `ly:` namespace — see
/// [`lilyparse::builtins::schema::SchemeProcedureInfo`] for why the rest of what is callable there
/// is not in the database. An empty answer where nothing matches is still this situation's answer:
/// a Scheme word is not a LilyPond command, and falling through to the command list would offer
/// `\relative` to someone typing inside `#( … )`.
fn scheme_word(cursor: &Cursor<'_>) -> Option<Vec<CompletionItem>> {
    if cursor.mode != CursorMode::Scheme {
        return None;
    }
    let db = cursor.db;
    let partial = last_word(cursor.line).trim_start_matches(['#', '(', '\'', '`', ',']);
    Some(
        db.scheme_procedure_names()
            .into_iter()
            .filter(|name| name.starts_with(partial))
            .map(|name| {
                let info = db.scheme_procedure(name);
                CompletionItem {
                    label: name.to_owned(),
                    kind: Some(CompletionItemKind::FUNCTION),
                    detail: Some(info.map_or_else(
                        || format!("LilyPond {}", db.version()),
                        |info| {
                            format!(
                                "{} — LilyPond {}",
                                scheme_arity(info.required, info.optional, info.rest),
                                db.version()
                            )
                        },
                    )),
                    documentation: info.and_then(|info| extracted_documentation(&info.description)),
                    ..Default::default()
                }
            })
            .collect(),
    )
}

/// An arity as a person reads it. The database records Guile's *minimum* arity, so this says
/// "at least" where a rest argument makes the maximum unbounded, rather than implying a maximum
/// nothing measured.
fn scheme_arity(required: u32, optional: u32, rest: bool) -> String {
    let plural = if required == 1 { "" } else { "s" };
    let mut parts = vec![format!("{required} argument{plural}")];
    if optional > 0 {
        parts.push(format!("{optional} optional"));
    }
    if rest {
        parts.push("a rest argument".to_owned());
    }
    parts.join(", ")
}

fn command_after_backslash(cursor: &Cursor<'_>) -> Option<Vec<CompletionItem>> {
    let prefix = command_prefix(cursor.line)?;
    Some(command_items(cursor, prefix, Vec::new()))
}

fn set_unset_situation(cursor: &Cursor<'_>) -> Option<Vec<CompletionItem>> {
    let (partial, has_context_path) = set_unset_prefix(cursor.line)?;
    Some(set_unset_items(cursor.db, partial, has_context_path))
}

fn grob_property_after_dot(cursor: &Cursor<'_>) -> Option<Vec<CompletionItem>> {
    let grob_name = override_grob_property_prefix(cursor.line)?;
    Some(grob_property_items(cursor.db, grob_name))
}

fn after_keyword(cursor: &Cursor<'_>) -> Option<Vec<CompletionItem>> {
    let kind = preceding_keyword(cursor.line)?;
    let db = cursor.db;
    let partial = last_word(cursor.line);
    let items = match kind {
        Keyword::Grob => catalog_items(db, db.grob_names(), partial, "grob"),
        Keyword::Context => catalog_items(db, db.context_names(), partial, "context"),
        // `\omit Staff.NoteHead` and `\omit NoteHead` are both legal, so both halves of the path
        // are offered while the path is still open.
        Keyword::ContextOrGrob => {
            let mut items = catalog_items(db, db.context_names(), partial, "context");
            items.extend(catalog_items(db, db.grob_names(), partial, "grob"));
            items
        }
        // A translator argument is legal both bare and quoted, so the opening quote is part of
        // the delimiter rather than of the word being completed.
        Keyword::Translator => translator_items(db, partial.trim_start_matches('"')),
    };
    Some(items)
}

/// The vocabulary of whichever block the cursor is inside.
///
/// `\layout` and `\midi` are the one situation this answers only in part, and deliberately: their
/// own scopes define nothing a user assigns — 7 dimension constants and 1 internal between them,
/// where the 43 context definitions that make up the rest are not variables at all — and *which*
/// `\paper` variables a `\layout` block honours is prose in the Notation Reference rather than
/// evaluated state. Offering `\paper`'s 92 there would be a wrong list, so the situation stays
/// unrecognised and the general fallback answers it, exactly as before this table existed. Their
/// block commands are still ranked first when a `\` is typed.
fn inside_block(cursor: &Cursor<'_>) -> Option<Vec<CompletionItem>> {
    let block = cursor.block?;
    let db = cursor.db;
    let partial = last_word(cursor.line);
    match block.kind {
        BlockKind::With | BlockKind::ContextDef => Some(context_property_items(
            db,
            block.context_type.as_deref(),
            partial,
        )),
        BlockKind::Header => Some(word_items(
            db,
            db.header_fields(),
            partial,
            "header field",
            CompletionItemKind::FIELD,
        )),
        BlockKind::Paper => Some(output_def_variable_items(db, "paper", partial)),
        BlockKind::Layout | BlockKind::Midi => None,
    }
}

/// The item kind for a word that is a value rather than a name the user could define — a clef, a
/// MIDI instrument, a glyph. Named once so the table's rows agree with each other.
const VALUE: CompletionItemKind = CompletionItemKind::VALUE;

#[derive(Clone, Copy)]
enum Keyword {
    Grob,
    Context,
    /// A context or a grob, after `\omit` or `\hide`, which take either — and, spelled
    /// `Staff.NoteHead`, both at once.
    ContextOrGrob,
    /// An engraver or performer name, after `\consists` or `\remove`.
    Translator,
}

/// Which kind of block the cursor is inside, and which context type it modifies if that is
/// knowable.
struct Block {
    kind: BlockKind,
    /// `Staff` for `\new Staff \with { … }`; `None` for a `\context { … }` definition, whose
    /// type is given by a `\Staff`-style command this does not yet read, for a `\with`
    /// attached to something other than a `\new`/`\context` expression, and for every block
    /// that modifies no context at all.
    context_type: Option<String>,
}

#[derive(Clone, Copy)]
enum BlockKind {
    /// `\new Staff \with { … }`.
    With,
    /// `\context { … }` inside `\layout` or `\midi`.
    ContextDef,
    /// `\header { … }`.
    Header,
    /// `\paper { … }`.
    Paper,
    /// `\layout { … }`.
    Layout,
    /// `\midi { … }`.
    Midi,
}

impl BlockKind {
    /// The commands that belong to this block specifically. A `\with` block takes the three
    /// modification commands; a `\context` definition additionally takes the commands that only
    /// make sense while *defining* a context rather than modifying one instance of it; an output
    /// definition takes the context-definition and setting commands, each verified to compile
    /// there rather than assumed from the grammar's shape.
    ///
    /// `\header` and `\paper` have none: a `\header` body is assignments, and a `\paper` body's
    /// own `\`-commands are ordinary music functions the general list already carries.
    const fn commands(self) -> &'static [&'static str] {
        match self {
            Self::With => &["override", "consists", "remove"],
            Self::ContextDef => &[
                "override",
                "consists",
                "remove",
                "accepts",
                "alias",
                "defaultchild",
                "denies",
                "name",
            ],
            Self::Layout | Self::Midi => &["context", "override", "revert", "set", "unset"],
            Self::Header | Self::Paper => &[],
        }
    }

    /// What these commands are, for the item's detail line.
    const fn command_detail(self) -> &'static str {
        match self {
            Self::With | Self::ContextDef => "context modification",
            Self::Header | Self::Paper | Self::Layout | Self::Midi => "output definition",
        }
    }
}

fn line_prefix_before(text: &Text, offset: lilycore::span::TextSize) -> Option<String> {
    let line_index = text.line_index();
    let line_col = line_index.offset_to_line_col(offset, lilycore::text::PositionEncoding::Utf8)?;
    let line_range = line_index.line_range(line_col.line)?;
    if line_range.start() > offset {
        return None;
    }
    let prefix_range = TextRange::new(line_range.start(), offset).ok()?;
    text.slice(prefix_range)
}

fn last_word(line: &str) -> &str {
    line.rsplit(|c: char| c.is_whitespace())
        .next()
        .unwrap_or("")
}

fn command_prefix(line: &str) -> Option<&str> {
    let index = line.rfind('\\')?;
    let after = &line[index + 1..];
    (!after.is_empty() || line.ends_with('\\'))
        .then_some(after)
        .filter(|after| after.chars().all(|c| c.is_alphanumeric() || c == '-'))
}

/// `"\override Staff.NoteHead."` or `"NoteHead."` → `Some("NoteHead")`: the grob whose properties
/// should be offered next. The context name segment, if present, is not needed to look up
/// properties (`BuiltinDb::grob` is keyed on the grob name alone) so it is discarded here.
fn override_grob_property_prefix(line: &str) -> Option<&str> {
    let word = last_word(line);
    let body = word.strip_suffix('.')?;
    if body.is_empty() {
        return None;
    }
    let mut parts = body.rsplit('.');
    let grob = parts.next()?;
    if parts.next().is_some() && parts.next().is_some() {
        return None; // more than "Context.Grob." — not a shape this crate completes.
    }
    Some(grob)
}

/// Commands after a `\`, with `leading` — a more specific vocabulary the caller has already
/// filtered, such as `\key`'s modes — ahead of everything.
///
/// Inside a `\with`/`\context` block the block's own commands are the canonical answer, but they
/// are not the *only* legal one — `\with { \magnifyStaff #2 }` and `\with { \omit BarLine }`
/// are ordinary music functions returning a context modification. So the block's commands are
/// ranked first and the general list is kept behind them, rather than replaced by them. `leading`
/// is ranked by the same rule and for the same reason.
///
/// # The mode filter
///
/// A markup command and a music function are *categories*, and the grammar admits each in one
/// mode: `\bold` is not legal outside a markup body, and `\relative` is not legal inside one. So
/// the list is filtered by the cursor's mode, where it used to be the union of both in every mode.
///
/// What is **not** filtered is the extra commands `BuiltinDb::music_function_names` adds — the
/// articulations and the structural keywords. Nothing records which modes those are legal in, and a
/// command whose legal modes cannot be determined is legal everywhere: a name offered in one mode
/// too many is a worse answer, and a name hidden in the mode where it belongs is a bug the user
/// cannot work around.
fn command_items(
    cursor: &Cursor<'_>,
    prefix: &str,
    leading: Vec<CompletionItem>,
) -> Vec<CompletionItem> {
    let db = cursor.db;
    let block = cursor.block;
    let block_commands = block.map(|block| block.kind.commands()).unwrap_or_default();
    let command_detail = block.map_or("context modification", |block| block.kind.command_detail());
    let mut items = leading;
    items.extend(
        block_commands
            .iter()
            .filter(|name| name.starts_with(prefix))
            .map(|name| block_command_item(db, name, command_detail)),
    );
    // How many items survived `prefix`, not how many the block has: ranking the latter would mark
    // ordinary music functions as block commands as soon as the typed prefix excluded one.
    let block_command_count = items.len();
    if cursor.mode == CursorMode::Markup {
        items.extend(
            db.markup_command_names()
                .into_iter()
                .filter(|name| name.starts_with(prefix))
                .map(|name| markup_command_item(db, name)),
        );
        items.extend(
            db.music_function_names()
                .into_iter()
                .filter(|name| name.starts_with(prefix))
                .filter(|name| !block_commands.contains(name))
                .filter(|name| lilyparse::builtins::is_extra_command(name))
                .map(|name| music_function_item(db, name)),
        );
    } else {
        items.extend(
            db.music_function_names()
                .into_iter()
                .filter(|name| name.starts_with(prefix))
                .filter(|name| !block_commands.contains(name))
                .map(|name| music_function_item(db, name)),
        );
    }
    // The user's own variables, which are spelled `\name` exactly as a command is. Without them
    // here, the "user variables in scope" row is unreachable for the only spelling a reference
    // has: the fallback that offers them is reached only when no situation matched, and a `\` at
    // the cursor always matches this one.
    items.extend(
        cursor
            .variables
            .names()
            .iter()
            .filter(|name| name.starts_with(prefix))
            .map(|name| user_variable_item(name)),
    );
    if block_command_count > 0 {
        rank_block_commands_first(&mut items, block_command_count);
    }
    items
}

/// `\set` and `\unset`: both contexts and context properties while the path is still open, and
/// properties alone once a `Context.` path has been typed, where a context name is no longer a
/// legal continuation.
fn set_unset_items(db: &BuiltinDb, partial: &str, has_context_path: bool) -> Vec<CompletionItem> {
    let mut items = Vec::new();
    if !has_context_path {
        items.extend(catalog_items(db, db.context_names(), partial, "context"));
    }
    items.extend(context_property_items(db, None, partial));
    items
}

/// The word being typed as the argument of one of `keywords`, with an opening `#"`, `"` or `#'`
/// stripped.
///
/// `None` unless the word directly follows one of `keywords` as a whole word — the leading `\` in
/// every keyword here is what makes `before.ends_with` a whole-word test rather than a suffix
/// match that `\myclef` would satisfy.
fn argument_after<'a>(line: &'a str, keywords: &[&str]) -> Option<&'a str> {
    let word = last_word(line);
    let before = line[..line.len() - word.len()].trim_end();
    if !keywords.iter().any(|keyword| before.ends_with(keyword)) {
        return None;
    }
    unquoted(word)
}

/// An argument's text without the delimiters it may open with (`#"`, `"`, `#'`).
///
/// `None` once the word has closed its own string: `\clef "treble"` is a finished argument, and
/// completing inside a finished string would replace a word the user already chose.
fn unquoted(word: &str) -> Option<&str> {
    let body = word.strip_prefix('#').unwrap_or(word);
    let body = body.strip_prefix('\'').unwrap_or(body);
    match body.strip_prefix('"') {
        Some(inside) => (!inside.contains('"')).then_some(inside),
        None => (!body.contains('"')).then_some(body),
    }
}

/// `"\markup \override #'(font-"` → `Some("font-")`: the property being typed inside a markup
/// `\override`'s property pair.
///
/// The `#'(` spelling is what identifies the situation: a music `\override` takes a dotted path,
/// never a quoted pair, so the shape alone says which `\override` this is.
fn markup_override_prefix(line: &str) -> Option<&str> {
    let word = last_word(line);
    let partial = word.strip_prefix("#'(")?;
    if partial.contains(')') {
        return None;
    }
    let before = line[..line.len() - word.len()].trim_end();
    before.ends_with("\\override").then_some(partial)
}

/// `"\key c \maj"` → `Some("maj")`: the mode word being typed after `\key`'s tonic.
///
/// The shape is fixed — `\key`'s two arguments are a pitch and a scale — so recognising it needs
/// no parse: the word being typed is a command, the word before it is the tonic, and the word
/// before that is `\key`.
fn key_mode_prefix(line: &str) -> Option<&str> {
    let word = last_word(line);
    let prefix = word.strip_prefix('\\')?;
    if !prefix.chars().all(char::is_alphanumeric) {
        return None;
    }
    let before = line[..line.len() - word.len()].trim_end();
    let tonic = last_word(before);
    if tonic.is_empty() {
        return None;
    }
    let before_tonic = before[..before.len() - tonic.len()].trim_end();
    before_tonic.ends_with("\\key").then_some(prefix)
}

/// `"midiInstrument = #\"acou"` → `Some(("midiInstrument", "acou"))`: the property whose value is
/// being typed, and the text typed inside the string so far.
fn string_value_prefix(line: &str) -> Option<(&str, &str)> {
    let (before, after) = line.rsplit_once('=')?;
    let body = after.trim_start();
    let body = body.strip_prefix('#').unwrap_or(body);
    let partial = body.strip_prefix('"')?;
    if partial.contains('"') {
        return None;
    }
    let name = last_word(before.trim_end());
    let name = name.rsplit('.').next().filter(|name| !name.is_empty())?;
    Some((name, partial))
}

/// A plain vocabulary word as a completion item: its own text, what kind of word it is, and the
/// release that defines it.
///
/// No documentation link: `crate::help::HelpTarget::catalog` addresses the catalog's four kinds
/// (grob, property, interface, context) and none of these, and a link to an entry that does not
/// exist is worse than no link at all.
fn word_items(
    db: &BuiltinDb,
    words: &[String],
    partial: &str,
    what: &str,
    kind: CompletionItemKind,
) -> Vec<CompletionItem> {
    words
        .iter()
        .filter(|word| word.starts_with(partial))
        .map(|word| CompletionItem {
            label: word.clone(),
            kind: Some(kind),
            detail: Some(format!("{what} — LilyPond {}", db.version())),
            ..Default::default()
        })
        .collect()
}

/// A user-defined variable, offered where a command is: a reference to one is spelled `\name`.
fn user_variable_item(name: &str) -> CompletionItem {
    CompletionItem {
        label: format!("\\{name}"),
        kind: Some(CompletionItemKind::VARIABLE),
        insert_text: Some(name.to_owned()),
        ..Default::default()
    }
}

/// A vocabulary word that is written as a command: `\major`, and the rest of `\key`'s modes.
fn vocabulary_command_item(db: &BuiltinDb, name: &str, what: &str) -> CompletionItem {
    CompletionItem {
        label: format!("\\{name}"),
        kind: Some(CompletionItemKind::ENUM_MEMBER),
        detail: Some(format!("{what} — LilyPond {}", db.version())),
        insert_text: Some(name.to_owned()),
        ..Default::default()
    }
}

/// One output definition's variables, each with the default value this release gives it.
///
/// Empty — never a fallback to another definition's variables — for a release whose database
/// predates the table: silence rather than a wrong list, at the surface a user sees.
fn output_def_variable_items(
    db: &BuiltinDb,
    definition: &str,
    partial: &str,
) -> Vec<CompletionItem> {
    let Some(variables) = db.output_def_variables(definition) else {
        return Vec::new();
    };
    variables
        .names()
        .into_iter()
        .filter(|name| name.starts_with(partial))
        .map(|name| CompletionItem {
            label: name.to_owned(),
            kind: Some(CompletionItemKind::VARIABLE),
            detail: Some(match variables.get(name).and_then(default_value_text) {
                Some(value) => format!(
                    "\\{definition} variable, default {value} — LilyPond {}",
                    db.version()
                ),
                None => format!("\\{definition} variable — LilyPond {}", db.version()),
            }),
            ..Default::default()
        })
        .collect()
}

/// A default value as a user would write it, for the scalar values a one-line detail can show
/// honestly.
///
/// `None` for a list, a pair, a callback or an opaque object: rendering one of those into a
/// detail line would either lie about its shape or fill the line with it, and the value is
/// documentation here rather than something the item inserts.
pub(crate) fn default_value_text(value: &SchemeValue) -> Option<String> {
    match value {
        SchemeValue::Bool(true) => Some("##t".to_owned()),
        SchemeValue::Bool(false) => Some("##f".to_owned()),
        SchemeValue::Number(number) => Some(number.clone()),
        SchemeValue::Str(text) => Some(format!("#\"{text}\"")),
        SchemeValue::Symbol(symbol) => Some(format!("#'{symbol}")),
        SchemeValue::Pair(..)
        | SchemeValue::List(_)
        | SchemeValue::Callback(_)
        | SchemeValue::Other(_) => None,
    }
}

fn catalog_items(
    db: &BuiltinDb,
    names: Vec<&str>,
    partial: &str,
    catalog_kind: &'static str,
) -> Vec<CompletionItem> {
    names
        .into_iter()
        .filter(|name| name.starts_with(partial))
        .map(|name| catalog_item(db, name, CompletionItemKind::CLASS, catalog_kind))
        .collect()
}

/// The innermost markup or Scheme region containing `offset`.
///
/// One walk, the same shape as [`enclosing_block`]'s: the innermost enclosing node wins, so a
/// `#( … )` inside a `\markup` is Scheme and the markup around it does not override it.
///
/// [`CursorMode::Other`] where the walk finds neither, **and** where there is no tree to walk —
/// which is the honest answer rather than a wrong one: the only thing the mode is used for is to
/// hide a category of command, and hiding nothing is what completion does without a mode.
fn cursor_mode(root: &SyntaxNode, offset: lilycore::span::TextSize) -> CursorMode {
    let Some(token) = crate::cst::token_at_offset(root, offset) else {
        return CursorMode::Other;
    };
    let mut current = token.parent();
    while let Some(node) = current {
        match node.kind() {
            SyntaxKind::MarkupExpr | SyntaxKind::MarkupList | SyntaxKind::MarkupCommandCall => {
                return CursorMode::Markup
            }
            SyntaxKind::SchemeExpr => return CursorMode::Scheme,
            // The music and blocks of a `\score` markup are not markup.
            SyntaxKind::MarkupScoreBlock => return CursorMode::Other,
            _ => current = node.parent(),
        }
    }
    CursorMode::Other
}

/// `target` spelled relative to `from_dir`, the way an `\include` in a file in `from_dir` must
/// spell it: `parts/violin.ily` for a descendant, `../shared.ily` for a sibling directory.
///
/// `None` for two paths with no common root at all — two Windows drives — where no relative
/// spelling exists and an absolute one is not what `\include` wants.
fn relative_spelling(
    from_dir: &lilycore::vfs::VfsPath,
    target: &lilycore::vfs::VfsPath,
) -> Option<String> {
    let from: Vec<_> = from_dir.as_utf8_path().components().collect();
    let to: Vec<_> = target.as_utf8_path().components().collect();
    let common = from
        .iter()
        .zip(to.iter())
        .take_while(|(left, right)| left == right)
        .count();
    if common == 0 {
        return None;
    }
    let mut parts: Vec<String> =
        std::iter::repeat_n("..".to_owned(), from.len() - common).collect();
    parts.extend(
        to[common..]
            .iter()
            .map(|component| component.as_str().to_owned()),
    );
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// The innermost `\with`/`\context` block containing `offset`, read off the CST — see this
/// module's own documentation for why this one question is not answered from the line prefix.
fn enclosing_block(root: &SyntaxNode, offset: lilycore::span::TextSize) -> Option<Block> {
    let mut current = crate::cst::token_at_offset(root, offset)?.parent();
    while let Some(node) = current {
        let kind = match node.kind() {
            SyntaxKind::WithBlock => BlockKind::With,
            SyntaxKind::ContextDefBlock => BlockKind::ContextDef,
            SyntaxKind::HeaderBlock => BlockKind::Header,
            SyntaxKind::PaperBlock => BlockKind::Paper,
            SyntaxKind::LayoutBlock => BlockKind::Layout,
            SyntaxKind::MidiBlock => BlockKind::Midi,
            _ => {
                current = node.parent();
                continue;
            }
        };
        let context_type = node
            .parent()
            .and_then(NewContext::cast)
            .and_then(|new_context| new_context.context_type())
            .map(|token| token.text().to_owned());
        return Some(Block { kind, context_type });
    }
    None
}

/// The index of the last occurrence of `keyword` that stands as a whole word — so that `\set`
/// is not found inside `\settingsFrom`.
fn last_keyword_index(line: &str, keyword: &str) -> Option<usize> {
    let mut haystack = line;
    loop {
        let position = haystack.rfind(keyword)?;
        let after = &haystack[position + keyword.len()..];
        if after.is_empty() || after.starts_with(char::is_whitespace) {
            return Some(position);
        }
        haystack = &haystack[..position];
    }
}

/// `"\set Staff.aut"` → `Some(("aut", true))`; `"\unset aut"` → `Some(("aut", false))`.
///
/// `None` once the statement has reached its `=`, where the value space belongs to
/// [`property_name_before_equals`], and while the keyword itself is still being typed.
fn set_unset_prefix(line: &str) -> Option<(&str, bool)> {
    let index = ["\\set", "\\unset"]
        .into_iter()
        .filter_map(|keyword| last_keyword_index(line, keyword))
        .max()?;
    if line[index..].contains('=') {
        return None;
    }
    let word = last_word(line);
    if word.starts_with('\\') {
        return None;
    }
    Some(match word.rsplit_once('.') {
        Some((_, partial)) => (partial, true),
        None => (word, false),
    })
}

fn preceding_keyword(line: &str) -> Option<Keyword> {
    let word = last_word(line);
    let before = line[..line.len() - word.len()].trim_end();
    for keyword in ["\\override", "\\revert", "\\tweak"] {
        if before.ends_with(keyword) {
            return Some(Keyword::Grob);
        }
    }
    for keyword in ["\\new", "\\context", "\\change"] {
        if before.ends_with(keyword) {
            return Some(Keyword::Context);
        }
    }
    for keyword in ["\\consists", "\\remove"] {
        if before.ends_with(keyword) {
            return Some(Keyword::Translator);
        }
    }
    for keyword in ["\\omit", "\\hide"] {
        if before.ends_with(keyword) {
            return Some(Keyword::ContextOrGrob);
        }
    }
    None
}

/// `"... thickness = "` → `Some("thickness")`: the property whose plausible values should be
/// offered, if any are determinable.
fn property_name_before_equals(line: &str) -> Option<&str> {
    let trimmed = line.trim_end();
    let before_equals = trimmed.strip_suffix('=')?.trim_end();
    let word = last_word(before_equals);
    word.rsplit('.').next().filter(|name| !name.is_empty())
}

/// The type predicate of whichever property `property_name` names — a grob property or, failing
/// that, a context property. The two namespaces are disjoint in practice (`font-size` against
/// `fontSize`), and a name in neither has no determinable value space at all.
fn value_type_predicate<'a>(db: &'a BuiltinDb, property_name: &str) -> Option<&'a str> {
    db.grob_property(property_name)
        .map(|property| property.type_predicate.as_str())
        .or_else(|| {
            db.context_property(property_name)
                .map(|property| property.type_predicate.as_str())
        })
}

fn boolean_value_items(db: &BuiltinDb, property_name: &str) -> Vec<CompletionItem> {
    let Some(type_predicate) = value_type_predicate(db, property_name) else {
        return Vec::new();
    };
    if type_predicate.to_lowercase().contains("bool") {
        vec![
            simple_item("#t", CompletionItemKind::VALUE),
            simple_item("#f", CompletionItemKind::VALUE),
        ]
    } else {
        Vec::new()
    }
}

/// Every context property whose name starts with `partial`, with the properties the translators
/// of `context_type` declare ranked first.
///
/// The ranking is the whole use of [`BuiltinDb::context_relevant_properties`] here, and the reason
/// it is a ranking: a property that no translator declares — `midiInstrument` is the verified
/// example — is still offered, just after the declared ones.
fn context_property_items(
    db: &BuiltinDb,
    context_type: Option<&str>,
    partial: &str,
) -> Vec<CompletionItem> {
    let relevant: HashSet<&str> = context_type
        .map(|context| {
            db.context_relevant_properties(context)
                .into_iter()
                .collect()
        })
        .unwrap_or_default();
    db.context_property_names()
        .into_iter()
        .filter(|name| name.starts_with(partial))
        .map(|name| {
            let info = db.context_property(name);
            let rank = if relevant.contains(name) { '0' } else { '1' };
            CompletionItem {
                label: name.to_owned(),
                kind: Some(CompletionItemKind::PROPERTY),
                detail: Some(info.map_or_else(
                    || format!("LilyPond {}", db.version()),
                    |info| format!("{} — LilyPond {}", info.type_predicate, db.version()),
                )),
                documentation: info.and_then(|info| extracted_documentation(&info.description)),
                sort_text: Some(format!("{rank}{name}")),
                ..Default::default()
            }
        })
        .collect()
}

fn translator_items(db: &BuiltinDb, partial: &str) -> Vec<CompletionItem> {
    db.translator_names()
        .into_iter()
        .filter(|name| name.starts_with(partial))
        .map(|name| {
            let info = db.translator(name);
            let kind_word = match info.map(|info| info.kind) {
                Some(TranslatorKind::Engraver) => "engraver",
                Some(TranslatorKind::Performer) => "performer",
                _ => "translator",
            };
            CompletionItem {
                label: name.to_owned(),
                kind: Some(CompletionItemKind::CLASS),
                detail: Some(format!("{kind_word} — LilyPond {}", db.version())),
                documentation: info.and_then(|info| {
                    let mut body = info.description.clone();
                    if !info.grobs_created.is_empty() {
                        body.push_str("\n\nCreates: ");
                        body.push_str(&info.grobs_created.join(", "));
                    }
                    extracted_documentation(&body)
                }),
                ..Default::default()
            }
        })
        .collect()
}

/// A block command item: a plain `\override`-style word with no arity snippet, since none of
/// these take a fixed argument list this crate could shape one from.
fn block_command_item(db: &BuiltinDb, name: &str, detail: &str) -> CompletionItem {
    CompletionItem {
        label: format!("\\{name}"),
        kind: Some(CompletionItemKind::KEYWORD),
        detail: Some(format!("{detail} — LilyPond {}", db.version())),
        documentation: completion_documentation(&crate::help::HelpTarget::docs_symbol(name)),
        insert_text: Some(name.to_owned()),
        ..Default::default()
    }
}

/// Ranks the first `block_command_count` items ahead of every later one, without reordering
/// either group: LSP sorts on `sortText` when it is present and on `label` when it is not, so
/// mixing the two in one response would sort the unmarked items by label and lose the intent.
fn rank_block_commands_first(items: &mut [CompletionItem], block_command_count: usize) {
    for (position, item) in items.iter_mut().enumerate() {
        let rank = if position < block_command_count {
            '0'
        } else {
            '1'
        };
        item.sort_text = Some(format!("{rank}{}", item.label));
    }
}

/// LilyPond's own extracted documentation string as completion documentation, or `None` when it
/// carries none. Still raw Texinfo, the same honest, lossy-but-traceable rendering
/// `crate::hover::with_extracted_doc` already presents.
fn extracted_documentation(description: &str) -> Option<Documentation> {
    let trimmed = description.trim();
    (!trimmed.is_empty()).then(|| {
        Documentation::MarkupContent(MarkupContent {
            kind: MarkupKind::Markdown,
            value: trimmed.to_owned(),
        })
    })
}

fn grob_property_items(db: &BuiltinDb, grob_name: &str) -> Vec<CompletionItem> {
    let Some(grob) = db.grob(grob_name) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    for interface_name in &grob.interfaces {
        let Some(interface) = db.interface(interface_name) else {
            continue;
        };
        for property in &interface.properties {
            if !seen.insert(property.clone()) {
                continue;
            }
            let detail = db
                .grob_property(property)
                .map(|info| format!("{} — LilyPond {}", info.type_predicate, db.version()));
            let target = crate::help::HelpTarget::catalog("property", property);
            items.push(CompletionItem {
                label: property.clone(),
                kind: Some(CompletionItemKind::PROPERTY),
                detail,
                documentation: completion_documentation(&target),
                ..Default::default()
            });
        }
    }
    items
}

fn music_function_item(db: &BuiltinDb, name: &str) -> CompletionItem {
    let info = db.music_function(name);
    let target = crate::help::HelpTarget::docs_symbol(name);
    CompletionItem {
        label: format!("\\{name}"),
        kind: Some(CompletionItemKind::FUNCTION),
        detail: Some(info.map_or_else(
            || format!("LilyPond {}", db.version()),
            |info| {
                format!(
                    "{} — LilyPond {}",
                    signature(name, &info.argument_predicates),
                    db.version()
                )
            },
        )),
        documentation: completion_documentation(&target),
        insert_text: Some(name.to_owned()),
        ..Default::default()
    }
}

/// Markup commands get a snippet body shaped by their declared arity: a unary command like `\bold`
/// gets a single placeholder. A command `BuiltinDb` has no arity for falls back to a bare name
/// rather than guessing a placeholder count.
fn markup_command_item(db: &BuiltinDb, name: &str) -> CompletionItem {
    let info = db.markup_command(name);
    let arity = info.map_or(0, |info| info.arity);
    let insert_text = if arity == 0 {
        name.to_owned()
    } else {
        let args: Vec<String> = (1..=arity).map(|i| format!("${{{i}:arg{i}}}")).collect();
        format!("{name} {}", args.join(" "))
    };
    CompletionItem {
        label: format!("\\{name}"),
        kind: Some(CompletionItemKind::FUNCTION),
        detail: Some(info.map_or_else(
            || format!("LilyPond {}", db.version()),
            |info| {
                format!(
                    "{} — LilyPond {}",
                    signature(name, &info.argument_predicates),
                    db.version()
                )
            },
        )),
        documentation: completion_documentation(&crate::help::HelpTarget::docs_symbol(name)),
        insert_text: Some(insert_text),
        insert_text_format: (arity > 0).then_some(InsertTextFormat::SNIPPET),
        ..Default::default()
    }
}

fn catalog_item(
    db: &BuiltinDb,
    name: &str,
    kind: CompletionItemKind,
    catalog_kind: &'static str,
) -> CompletionItem {
    CompletionItem {
        label: name.to_owned(),
        kind: Some(kind),
        detail: Some(format!("{catalog_kind} — LilyPond {}", db.version())),
        documentation: completion_documentation(&crate::help::HelpTarget::catalog(
            catalog_kind,
            name,
        )),
        ..Default::default()
    }
}

fn signature(name: &str, predicates: &[String]) -> String {
    if predicates.is_empty() {
        format!("\\{name}")
    } else {
        format!(
            "\\{name} {}",
            predicates
                .iter()
                .map(|predicate| format!("<{predicate}>"))
                .collect::<Vec<_>>()
                .join(" ")
        )
    }
}

fn completion_documentation(target: &crate::help::HelpTarget) -> Option<Documentation> {
    let link = target.markdown_link("Open reference");
    (!link.is_empty()).then_some(Documentation::MarkupContent(MarkupContent {
        kind: MarkupKind::Markdown,
        value: link,
    }))
}

fn simple_item(label: &str, kind: CompletionItemKind) -> CompletionItem {
    CompletionItem {
        label: label.to_owned(),
        kind: Some(kind),
        ..Default::default()
    }
}
