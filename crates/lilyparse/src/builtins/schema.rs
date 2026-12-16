// SPDX-License-Identifier: MIT OR Apache-2.0

//! The serialisable shapes `xtask gen-builtins` writes and [`super::db::BuiltinDb`] reads back.
//!
//! This module is the single source of truth for the builtin database's wire format: the
//! generator (`xtask`, excluded from the dependency graph by `layers.toml` but permitted to depend
//! on this crate for exactly this reason — see that file's `xtask` -> `lilyparse` entry)
//! constructs these types directly and serialises them with `postcard`; [`super::db::BuiltinDb`]
//! deserialises the same types back from the bytes `include_bytes!` embeds. Neither side keeps an
//! independent copy of the shape, so the two cannot drift apart.
//!
//! Every table here is a [`BTreeMap`], never a [`std::collections::HashMap`]: the generator's
//! output is **idempotent and diffable** — running it twice against the same installation must
//! produce byte-identical bytes — and a `BTreeMap` serialises in sorted key order regardless of
//! insertion order, where a hash map's iteration order is not even stable within one process run.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::music::pitch::Pitch;

/// A LilyPond release, as `BuiltinDb` versions itself.
///
/// Deliberately **not** `lilytool::LilyPondVersion`: a small, local type here keeps `lilyparse`
/// from ever depending on `lilytool` — the same dependency boundary the lexer, the parser and the
/// query engine hold, for the same reason. A caller that has a `lilytool::LilyPondVersion`
/// (eventually `lilyls`, which already depends on `lilytool`) converts it at the boundary; that
/// conversion does not belong in this crate.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default,
)]
pub struct BuiltinDbVersion {
    /// The major version. `2` for every LilyPond release this ecosystem has met.
    pub major: u16,
    /// The minor version.
    pub minor: u16,
    /// The patch version.
    pub patch: u16,
}

impl BuiltinDbVersion {
    /// A version from its three parts.
    #[must_use]
    pub const fn new(major: u16, minor: u16, patch: u16) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    /// Parses a dotted version string like `"2.24.0"` — the shape a `\version` directive's own
    /// text takes. A two-part string (`"2.24"`) is accepted with an implied `.0` patch, matching
    /// how `\version` statements are conventionally written; `None` for anything else — too few
    /// parts, a part that is not a plain non-negative integer, or more than three parts. Never
    /// panics on malformed input, matching this crate's own no-panics rule: an unparseable
    /// `\version` string is this type's caller's business (a diagnostic, or a decision to treat
    /// the file as having none), never this function's.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('.');
        let major = parts.next()?.trim().parse().ok()?;
        let minor = parts.next()?.trim().parse().ok()?;
        let patch = match parts.next() {
            Some(patch) => patch.trim().parse().ok()?,
            None => 0,
        };
        if parts.next().is_some() {
            return None;
        }
        Some(Self {
            major,
            minor,
            patch,
        })
    }
}

impl std::fmt::Display for BuiltinDbVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// A Scheme value, normalised into a shape this crate can store without ever holding executable
/// code.
///
/// The hard rule: **a callback or procedure value is recorded by name, never as executable data.**
/// [`SchemeValue::Callback`] is what makes that rule a property of the type rather than a
/// convention the generator merely follows — there is no variant here that can hold a Scheme
/// closure, so embedding one is a compile error, not a review finding.
///
/// Every other variant is an honest, lossy-but-traceable rendering of the value the generator's
/// probe observed: [`SchemeValue::Number`] carries the printed form of *any* Scheme number
/// (`number->string`), preserving exactness (`"3/2"`) or its absence (`"0.2"`) as printed rather
/// than reinterpreting it, because a grob property's default is documentation for a human reading
/// `BuiltinDb`, not an input to arithmetic this crate performs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SchemeValue {
    /// `#t` or `#f`.
    Bool(bool),
    /// Any number, in the form `(number->string v)` printed it.
    Number(String),
    /// A bare symbol.
    Symbol(String),
    /// A string literal.
    Str(String),
    /// An improper pair, e.g. an extent `(-0.2 . 0.0)`.
    Pair(Box<SchemeValue>, Box<SchemeValue>),
    /// A proper list.
    List(Vec<SchemeValue>),
    /// A procedure value, recorded by name (`procedure-name`) or `"anonymous"` if it has none —
    /// never as executable data. See this type's own documentation.
    Callback(String),
    /// Anything else, recorded as its printed representation — an honest fallback for a value
    /// shape this crate does not otherwise model, never a guess at its meaning.
    Other(String),
}

/// One grob's default property alist, its class and its declared interfaces.
///
/// **Verified against** `scm/lily/define-grobs.scm`'s `all-grob-descriptions`, empirically, by
/// `xtask gen-builtins` — see that command's rustdoc for the exact probe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct GrobDescription {
    /// The grob's class: `Item`, `Spanner`, or `Paper_column` and similar specialisations.
    pub class: String,
    /// Every interface this grob declares support for, including the universal
    /// `grob-interface` `completize-grob-entry` adds to every entry.
    pub interfaces: Vec<String>,
    /// The grob's documentation string, or empty if the entry carries none.
    pub description: String,
    /// The grob's default property values, by property name.
    pub properties: BTreeMap<String, SchemeValue>,
}

/// One grob property's declared type predicate and documentation.
///
/// **Verified against** `scm/lily/define-grob-properties.scm`'s `all-user-grob-properties`: each
/// symbol in that list carries its predicate and description as Guile object properties
/// (`backend-type?`, `backend-doc`), read by the generator's probe rather than by parsing the
/// source file's own Scheme syntax.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct GrobPropertyInfo {
    /// The predicate's own name (`number?`, `boolean?`, …), or `"unknown"` if the predicate
    /// procedure carries none.
    pub type_predicate: String,
    /// The property's documentation string.
    pub description: String,
}

/// One grob interface's documentation and the property names it bundles.
///
/// **Verified against** `scm/lily/define-grob-interfaces.scm`'s `ly:add-interface` calls, read
/// back via the evaluated `ly:all-grob-interfaces` hash table rather than by parsing the file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct InterfaceInfo {
    /// The interface's documentation string.
    pub description: String,
    /// The grob properties this interface bundles.
    pub properties: Vec<String>,
}

/// One context's declared nesting and default-child relationships.
///
/// **Verified against** the evaluated `\layout` context definitions (`ly/engraver-init.ly` and its
/// companions), read via `(ly:output-description $defaultlayout)` — the *evaluated* Scheme
/// representation, never `lilyparse`'s own parser reading the `.ly` file, which would be a layering
/// mistake.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ContextDefinition {
    /// Other context names this context also accepts commands for (e.g. `StandaloneRhythmStaff`
    /// aliasing `Staff`).
    pub aliases: Vec<String>,
    /// The context's documentation string.
    pub description: String,
    /// The context types this context can directly contain.
    pub accepts: Vec<String>,
    /// The context type created implicitly when music appears without an explicit `\new`/
    /// `\context`, if this is not a `Bottom` context.
    pub default_child: Option<String>,
}

/// One context (translation) property's declared type predicate and documentation.
///
/// **Verified against** `scm/lily/define-context-properties.scm`'s
/// `all-user-translation-properties`: each symbol in that list carries its predicate and
/// description as Guile object properties (`translation-type?`, `translation-doc`), read by the
/// generator's probe rather than by parsing the source file's own Scheme syntax — the same
/// discipline, one object-property namespace over, that [`GrobPropertyInfo`] already follows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ContextPropertyInfo {
    /// The predicate's own name (`boolean?`, `cheap-markup?`, …), or `"unknown"` if the predicate
    /// procedure carries none.
    pub type_predicate: String,
    /// The property's documentation string, in LilyPond's own Texinfo markup verbatim — an
    /// honest, lossy-but-traceable rendering, matching [`MarkupCommandInfo::description`]'s note.
    pub description: String,
}

/// Whether a translator engraves (`\layout`) or performs (`\midi`).
///
/// Derived from the translator's **name suffix**, which is LilyPond's own exhaustive convention
/// rather than a guess: on 2.26.0 the 163 translators divide exactly into 145 `_engraver`, 16
/// `_performer` and 2 that are neither. [`TranslatorKind::Unknown`] records those last two
/// (`Timing_translator`, `Mark_tracking_translator`) honestly — they really are neither.
///
/// Deriving this from which default output definition `consists` the translator was tried and is
/// wrong: an opt-in engraver like `Ambitus_engraver`, which nothing consists by default, would be
/// misclassified. See [`ContextConsists`] for what the default `consists` lists do answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TranslatorKind {
    /// Consisted by a context of the default `\layout`.
    Engraver,
    /// Consisted by a context of the default `\midi`.
    Performer,
    /// Reachable from neither default output definition.
    #[default]
    Unknown,
}

/// One translator — an engraver or a performer — as `ly:translator-description` describes it.
///
/// **Verified against** `ly:get-all-translators`, read via `ly:translator-name` and
/// `ly:translator-description` — the same accessors `scm/lily/document-translation.scm` uses to
/// generate the Internals Reference's own translator listing, not a re-parse of any `.cc` or
/// `.scm` source.
///
/// [`TranslatorInfo::properties_read`] and [`TranslatorInfo::properties_written`] are what the
/// translator *declares*, which is not the same claim as what it touches: a property read by code
/// that does not declare it appears in neither list. They are therefore a sound signal for
/// **ranking** a context's properties and an unsound one for **filtering** them — see
/// [`crate::builtins::db::BuiltinDb::context_relevant_properties`] and its verified
/// counter-example.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct TranslatorInfo {
    /// Whether this translator engraves or performs.
    pub kind: TranslatorKind,
    /// The translator's documentation string.
    pub description: String,
    /// Every grob this translator declares that it creates.
    pub grobs_created: Vec<String>,
    /// Every context property this translator declares that it reads.
    pub properties_read: Vec<String>,
    /// Every context property this translator declares that it writes.
    pub properties_written: Vec<String>,
    /// Every music-event class this translator declares that it accepts.
    pub events_accepted: Vec<String>,
}

/// The translators one context consists by default, per output definition.
///
/// Deliberately **not** a field of [`ContextDefinition`]: a context does not have *one* consists
/// list. `Staff` consists 34 engravers under the default `\layout` and 3 performers under the
/// default `\midi`, and merging the two into a single list would lose which output definition
/// each translator belongs to — the one fact a caller asking this question needs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ContextConsists {
    /// The engravers the default `\layout`'s definition of this context consists, in order.
    pub layout: Vec<String>,
    /// The performers the default `\midi`'s definition of this context consists, in order.
    pub midi: Vec<String>,
}

/// The variables one output definition — `\paper`, `\layout` or `\midi` — defines, with the
/// default value each one carries in the release this database was extracted from.
///
/// **Verified against** `(ly:module->alist (ly:output-def-scope $defaultpaper))` and its
/// `$defaultlayout`/`$defaultmidi` siblings: the evaluated scope of LilyPond's own default output
/// definitions, never a list of variable names transcribed out of the Notation Reference.
///
/// A **context definition is not a variable** and is excluded: 43 of `$defaultlayout`'s 50 scope
/// entries are context definitions and 7 are variables, and 36 of `$defaultmidi`'s 37 are. They are
/// already carried, in the form a caller wants them, by [`BuiltinData::contexts`] and
/// [`BuiltinData::context_consists`] — and, being opaque objects, they have no printable default
/// value that is stable between two runs.
///
/// The honest shape of what remains: `\paper` is where the variables live (92 on 2.26.0), while
/// `\layout` and `\midi` define almost nothing of their own beyond the dimension constants (`mm`,
/// `cm`, `in`, `bp`, `pt`). *Which* `\paper` variables a `\layout` block honours is documented
/// prose in the Notation Reference rather than evaluated state, so it is not recorded here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct OutputDefVariables(pub BTreeMap<String, SchemeValue>);

impl OutputDefVariables {
    /// The default value of the variable named `name`, if this output definition defines it.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&SchemeValue> {
        self.0.get(name)
    }

    /// Every variable name, alphabetically.
    #[must_use]
    pub fn names(&self) -> Vec<&str> {
        self.0.keys().map(String::as_str).collect()
    }
}

/// A vocabulary LilyPond defines without an introspectable registry: transcribed from its
/// documentation, cited, and verified against a real installation at generation time.
///
/// This is the exception, used exactly once — for `\repeat`'s type words, whose alist is written
/// inline inside `make-repeat` (`scm/lily/music-functions.scm`) and bound to no name a probe can
/// read. Every other vocabulary in this database is extracted.
///
/// The two string fields are what make a transcription auditable rather than folklore:
/// [`CuratedVocabulary::transcribed_for`] records the release a human read, and
/// [`CuratedVocabulary::citation`] records where. The words themselves are not taken on trust:
/// `xtask gen-builtins` asks the installation it is extracting from what it does with each one,
/// and refuses to write a database containing a word that release rejects.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct CuratedVocabulary {
    /// The words, alphabetically.
    pub words: Vec<String>,
    /// The LilyPond release the list was transcribed for, as a dotted version string.
    pub transcribed_for: String,
    /// Where it was transcribed from — a Notation Reference section, named so a reader can check
    /// it.
    pub citation: String,
}

/// One markup command's declared arity, argument types and documentation category.
///
/// **Verified against** every binding in the `(lily)` module whose name ends `-markup` (or the
/// `-list` variant) and satisfies `markup-function?`/`markup-list-function?`, read via
/// `markup-command-signature`/`markup-function-category` — the same accessors
/// `scm/lily/document-markup.scm` uses to generate the Notation Reference's own markup command
/// listing, not a re-parse of `scm/lily/define-markup-commands.scm`'s source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct MarkupCommandInfo {
    /// The number of arguments this command takes, after the command word.
    pub arity: usize,
    /// Each argument's type predicate name, in order.
    pub argument_predicates: Vec<String>,
    /// The documentation category (or categories, joined), or empty if uncategorised.
    pub category: String,
    /// The command's own documentation string (`procedure-documentation` on the underlying
    /// `-markup`/`-markup-list` procedure — the same accessor LilyPond's own
    /// `scm/lily/document-markup.scm` uses to generate the Notation Reference's markup command
    /// listing), or empty if it carries none. Still LilyPond's own Texinfo markup verbatim
    /// (`@var{}`, `@lilypond[...]...@end lilypond`, …), not converted to Markdown — an honest,
    /// lossy-but-traceable rendering, matching this module's own stated policy for
    /// [`SchemeValue`].
    pub description: String,
}

/// One music function's declared arity and argument types.
///
/// **Verified against** every `ly:music-function?` binding in the module active once
/// `ly/music-functions-init.ly` and its companions have loaded, read via
/// `ly:music-function-signature` — the same accessor
/// `scm/lily/document-identifiers.scm` uses for the Notation Reference's own listing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct MusicFunctionInfo {
    /// The number of arguments this function takes.
    pub arity: usize,
    /// Each argument's type predicate name, in order.
    pub argument_predicates: Vec<String>,
    /// The function's own documentation string (`procedure-documentation` on the procedure
    /// `ly:music-function-extract` reaches inside the `ly:music-function?` wrapper — the same
    /// accessor `scm/lily/document-identifiers.scm` uses for its own listing), or empty if it
    /// carries none. Still LilyPond's own Texinfo markup verbatim, matching
    /// [`MarkupCommandInfo::description`]'s own note.
    pub description: String,
}

/// One predefined music-event identifier (`\sustainOn`, `\unaCorda`, …): a plain top-level
/// binding to a real `ly:music?` object, never a `ly:music-function?` — a category
/// [`MusicFunctionInfo`] never captures, since these are values, not functions to call.
///
/// **Verified against** every binding in the module active once the standard initialisation
/// files have loaded that satisfies `(and (ly:music? val) (not (ly:music-function? val)))`, read
/// via `ly:module->alist` — no `procedure-documentation` exists for a bare `Music` object, so
/// [`PredefinedMusicEventInfo::event_name`] (the object's own `'name` property, e.g.
/// `SustainEvent`) is the one fact genuinely available by introspection for this category.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PredefinedMusicEventInfo {
    /// The underlying event class's own name (`ly:music-property val 'name`), or empty if it
    /// carries none.
    pub event_name: String,
}

/// One language's note-name spellings, resolved to pitches.
///
/// **Verified against** `scm/lily/define-note-names.scm`'s `language-pitch-names`, read as the
/// evaluated alist of `(spelling . ly:pitch)` pairs rather than hand-transcribed from the source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PitchNameTable(pub BTreeMap<String, Pitch>);

impl PitchNameTable {
    /// The pitch spelled `word` in this language, if any.
    #[must_use]
    pub fn get(&self, word: &str) -> Option<&Pitch> {
        self.0.get(word)
    }
}

/// The drum-name spellings, mapped to their canonical name.
///
/// **Verified against** `ly/drumpitch-init.ly`'s `drumPitchNames`, read as the evaluated alist
/// rather than hand-transcribed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct DrumNameTable(pub BTreeMap<String, String>);

impl DrumNameTable {
    /// The canonical drum name for `word`, if any.
    #[must_use]
    pub fn get(&self, word: &str) -> Option<&str> {
        self.0.get(word).map(String::as_str)
    }
}

/// One Scheme procedure of LilyPond's own `ly:` namespace: what it takes, and what it says about
/// itself.
///
/// **Verified against** the public interface of the `(lily)` module, read with `module-for-each`,
/// `procedure-minimum-arity` and `procedure-documentation` — the same accessors the markup-command
/// and music-function sections already use, over the one namespace LilyPond marks as its own.
///
/// The arity is the *minimum* one Guile reports, which is a fact about the procedure and not a
/// complete signature: a primitive that dispatches on its argument types reports the arity of its
/// entry point. It is recorded as what it is, and presented as what it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct SchemeProcedureInfo {
    /// How many arguments the procedure requires.
    pub required: u32,
    /// How many further arguments it accepts.
    pub optional: u32,
    /// Whether it accepts a rest argument beyond those.
    pub rest: bool,
    /// Its docstring, or empty where it carries none — 470 of 2.26.0's 786 do. A C++ primitive
    /// like `ly:grob-property` carries none at all; its documentation is the Internals Reference.
    pub description: String,
}

/// What LilyPond says about one `\paper` variable, read from the evaluated
/// `all-paper-variable-descriptions` of `scm/lily/define-paper-variables.scm`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PaperVariableDoc {
    /// The name of the predicate a value must satisfy, such as `boolean?`.
    pub type_predicate: String,
    /// The description, in the Texinfo LilyPond wrote it in.
    pub description: String,
}

/// The complete, versioned contents of one embedded builtin database.
///
/// This is what `xtask gen-builtins` serialises and what [`super::db::BuiltinDb`] deserialises;
/// [`super::db::BuiltinDb`] is the query surface over one of these, not a distinct representation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct BuiltinData {
    /// The LilyPond release this data was extracted from.
    pub version: BuiltinDbVersion,
    /// Every grob, by name.
    pub grobs: BTreeMap<String, GrobDescription>,
    /// Every user-settable grob property, by name.
    pub grob_properties: BTreeMap<String, GrobPropertyInfo>,
    /// Every grob interface, by name.
    pub interfaces: BTreeMap<String, InterfaceInfo>,
    /// Every context definition, by name.
    pub contexts: BTreeMap<String, ContextDefinition>,
    /// Every markup command, by name (without its leading `\`).
    pub markup_commands: BTreeMap<String, MarkupCommandInfo>,
    /// Every music function, by name (without its leading `\`).
    pub music_functions: BTreeMap<String, MusicFunctionInfo>,
    /// Every predefined music-event identifier, by name (without its leading `\`).
    pub predefined_music_events: BTreeMap<String, PredefinedMusicEventInfo>,
    /// Every language's note-name table, by language name.
    pub pitch_names: BTreeMap<String, PitchNameTable>,
    /// The drum-name table.
    pub drum_names: DrumNameTable,
    /// Every user-settable context (translation) property, by name.
    ///
    /// Declared after [`BuiltinData::drum_names`] rather than beside [`BuiltinData::contexts`],
    /// where it belongs thematically, because `postcard` reads fields **positionally**: a table
    /// inserted in the middle shifts every later field's bytes, where a table appended at the end
    /// leaves every previously generated file a byte-exact prefix of the new shape. That is what
    /// makes a committed file from a release nobody has installed any more migratable at all —
    /// **New tables are appended here, never inserted above.**
    pub context_properties: BTreeMap<String, ContextPropertyInfo>,
    /// Every translator — engraver or performer — by name. Appended, per the note above.
    pub translators: BTreeMap<String, TranslatorInfo>,
    /// The translators each context consists by default. Appended, per the note above.
    pub context_consists: BTreeMap<String, ContextConsists>,
    /// Every output definition's own variables, by output-definition kind — `paper`, `layout` or
    /// `midi`. Appended, per the note above.
    pub output_def_variables: BTreeMap<String, OutputDefVariables>,
    /// The `\header` fields this release's own default titling markups read, alphabetically.
    ///
    /// Not "every field `\header` accepts", which is every identifier there is: these are the
    /// fields `bookTitleMarkup`, `scoreTitleMarkup` and their siblings consume through
    /// `\fromproperty #'header:…`, which is the set worth offering and a fact about the release.
    /// Appended, per the note above.
    pub header_fields: Vec<String>,
    /// Every clef name `\clef` accepts, alphabetically. Appended, per the note above.
    pub clefs: Vec<String>,
    /// Every MIDI instrument name `midiInstrument` accepts, alphabetically. Appended, per the note
    /// above.
    pub midi_instruments: Vec<String>,
    /// Every glyph name `\musicglyph` accepts — the loaded Emmentaler font's own glyph list,
    /// alphabetically. Appended, per the note above.
    pub music_glyphs: Vec<String>,
    /// Every accidental style `\accidentalStyle` accepts, alphabetically. Appended, per the note
    /// above.
    pub accidental_styles: Vec<String>,
    /// Every key mode `\key` accepts as its second argument, alphabetically. Appended, per the
    /// note above.
    pub key_modes: Vec<String>,
    /// Every type word `\repeat` accepts — the one curated vocabulary in this database. Appended,
    /// per the note above.
    pub repeat_types: CuratedVocabulary,
    /// Every `ly:` Scheme procedure this release defines, by name. Appended, per the note above.
    pub scheme_procedures: BTreeMap<String, SchemeProcedureInfo>,
    /// LilyPond's own description of each `\paper` variable it documents, by name. Empty for a
    /// release that ships no such table (2.24.x). Appended, per the note above.
    pub paper_variable_docs: BTreeMap<String, PaperVariableDoc>,
}
