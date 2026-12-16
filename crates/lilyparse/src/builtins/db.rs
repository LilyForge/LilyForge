// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`BuiltinDb`]: the embedded, versioned, lazily-deserialised builtin database.
//!
//! # Embedding, not I/O
//!
//! `lilyparse` touches no filesystem at runtime (this crate's own rustdoc, *Persistence*). The
//! generated `crates/lilyparse/data/*.postcard` files are embedded at **compile time** with
//! `include_bytes!`, and deserialised **lazily** — on the first call that needs a given version,
//! not at crate load — matching the CLI's cheap-startup discipline even though this crate has no
//! CLI of its own. A binary that never analyses a `2.24.4` file never pays to deserialise its
//! database.
//!
//! # Never panics, even on the crate's own generated data
//!
//! `docs/CONVENTIONS.md` §10.2 permits exactly three narrow lint carve-outs, and adding a fourth
//! for "this deserialisation cannot really fail" is not one of them. So it is not treated as
//! infallible: [`BuiltinDb::for_version`] falls back to an *empty* database (every query answers
//! `None`) rather than panicking if the embedded bytes ever fail to deserialise. In practice this
//! never happens — the bytes are generated and committed by this crate's own `xtask gen-builtins`
//! and never touched by hand — but "in practice" is not the same claim as "cannot", and this
//! crate's no-panics rule does not carve out its own build artefacts.

use std::sync::OnceLock;

use crate::builtins::schema::{
    BuiltinData, BuiltinDbVersion, ContextDefinition, ContextPropertyInfo, CuratedVocabulary,
    DrumNameTable, GrobDescription, GrobPropertyInfo, InterfaceInfo, MarkupCommandInfo,
    MusicFunctionInfo, OutputDefVariables, PaperVariableDoc, PitchNameTable,
    PredefinedMusicEventInfo, SchemeProcedureInfo, TranslatorInfo,
};

/// The query surface over one version's builtin database.
///
/// Every method is `&self`, side-effect-free and trivially safe to call from multiple threads at
/// once — see this crate's *Concurrency* section.
#[derive(Debug)]
pub struct BuiltinDb(BuiltinData);

/// One embedded version: its bytes and a lazily-filled slot for the parsed form.
struct Embedded {
    version: BuiltinDbVersion,
    bytes: &'static [u8],
    parsed: OnceLock<BuiltinDb>,
}

impl Embedded {
    /// Deserialise on first use, memoised for every call after.
    fn get(&'static self) -> &'static BuiltinDb {
        self.parsed.get_or_init(|| {
            // See this module's documentation: a failure here degrades to an empty database
            // rather than panicking, even though the bytes are this crate's own generated,
            // committed data and a failure is not expected in practice.
            BuiltinDb(postcard::from_bytes(self.bytes).unwrap_or_default())
        })
    }
}

static EMBEDDED_2_24_4: Embedded = Embedded {
    version: BuiltinDbVersion::new(2, 24, 4),
    bytes: include_bytes!("../../data/2.24.4.postcard"),
    parsed: OnceLock::new(),
};

static EMBEDDED_2_26_0: Embedded = Embedded {
    version: BuiltinDbVersion::new(2, 26, 0),
    bytes: include_bytes!("../../data/2.26.0.postcard"),
    parsed: OnceLock::new(),
};

/// Every embedded version, in no particular order — [`BuiltinDb::for_version`] does its own
/// ranking.
fn all_embedded() -> [&'static Embedded; 2] {
    [&EMBEDDED_2_24_4, &EMBEDDED_2_26_0]
}

impl BuiltinDb {
    /// Every release this build embeds a database for, oldest first.
    #[must_use]
    pub fn embedded_versions() -> Vec<BuiltinDbVersion> {
        let mut versions: Vec<BuiltinDbVersion> = all_embedded()
            .iter()
            .map(|embedded| embedded.version)
            .collect();
        versions.sort();
        versions
    }

    /// The database for `version`.
    ///
    /// Exact match first. Failing that, the newest embedded version that is **not newer** than
    /// `version` — LilyPond compatibility is generally backward-looking, so a file written against
    /// an older release is best served by the newest database that still predates it. If no
    /// embedded version is old enough either (for example, a `2.20` file when only `2.24.4` and
    /// `2.26.0` are embedded), the oldest embedded version is returned instead of `None`: *a*
    /// database, clearly an approximation once the caller compares [`BuiltinDb::version`] against
    /// what it asked for, serves an analysis better than refusing one outright. Only an empty
    /// embedded set (never the case for this crate, which always ships at least one version)
    /// yields `None`.
    #[must_use]
    pub fn for_version(version: BuiltinDbVersion) -> Option<&'static Self> {
        let candidates = all_embedded();

        if let Some(exact) = candidates.iter().find(|entry| entry.version == version) {
            return Some(exact.get());
        }
        if let Some(nearest_not_newer) = candidates
            .iter()
            .filter(|entry| entry.version <= version)
            .max_by_key(|entry| entry.version)
        {
            return Some(nearest_not_newer.get());
        }
        candidates
            .iter()
            .min_by_key(|entry| entry.version)
            .map(|entry| entry.get())
    }

    /// The LilyPond release this database was extracted from.
    #[must_use]
    pub fn version(&self) -> BuiltinDbVersion {
        self.0.version
    }

    /// The grob named `name`.
    #[must_use]
    pub fn grob(&self, name: &str) -> Option<&GrobDescription> {
        self.0.grobs.get(name)
    }

    /// The grob property named `name`.
    #[must_use]
    pub fn grob_property(&self, name: &str) -> Option<&GrobPropertyInfo> {
        self.0.grob_properties.get(name)
    }

    /// The grob interface named `name`.
    #[must_use]
    pub fn interface(&self, name: &str) -> Option<&InterfaceInfo> {
        self.0.interfaces.get(name)
    }

    /// The context definition named `name`.
    #[must_use]
    pub fn context(&self, name: &str) -> Option<&ContextDefinition> {
        self.0.contexts.get(name)
    }

    /// The context (translation) property named `name` — what a `\with { … }` block, a
    /// `\set` or a `\context { … }` definition sets, as distinct from a grob property
    /// ([`BuiltinDb::grob_property`]).
    #[must_use]
    pub fn context_property(&self, name: &str) -> Option<&ContextPropertyInfo> {
        self.0.context_properties.get(name)
    }

    /// The translator — engraver or performer — named `name`.
    #[must_use]
    pub fn translator(&self, name: &str) -> Option<&TranslatorInfo> {
        self.0.translators.get(name)
    }

    /// The markup command named `name` (without its leading `\`).
    #[must_use]
    pub fn markup_command(&self, name: &str) -> Option<&MarkupCommandInfo> {
        self.0.markup_commands.get(name)
    }

    /// The music function named `name` (without its leading `\`).
    #[must_use]
    pub fn music_function(&self, name: &str) -> Option<&MusicFunctionInfo> {
        self.0.music_functions.get(name)
    }

    /// The predefined music-event identifier named `name` (without its leading `\`) — a plain
    /// value like `\sustainOn`, never a function to call ([`Self::music_function`]'s own doc).
    #[must_use]
    pub fn predefined_music_event(&self, name: &str) -> Option<&PredefinedMusicEventInfo> {
        self.0.predefined_music_events.get(name)
    }

    /// Every predefined music-event identifier, without its leading backslash.
    #[must_use]
    pub fn predefined_music_event_names(&self) -> Vec<&str> {
        self.0
            .predefined_music_events
            .keys()
            .map(String::as_str)
            .collect()
    }

    /// The note-name table for `language`.
    #[must_use]
    pub fn pitch_names(&self, language: &str) -> Option<&PitchNameTable> {
        self.0.pitch_names.get(language)
    }

    /// Every note-name language this release defines, alphabetically.
    #[must_use]
    pub fn pitch_languages(&self) -> Vec<&str> {
        self.0.pitch_names.keys().map(String::as_str).collect()
    }

    /// The drum-name table.
    #[must_use]
    pub fn drum_names(&self) -> &DrumNameTable {
        &self.0.drum_names
    }

    /// Every known grob type name, for `crate::diagnostics`'s edit-distance suggestions — no lookup
    /// semantics beyond [`BuiltinDb::grob`] itself.
    #[must_use]
    pub fn grob_names(&self) -> Vec<&str> {
        self.0.grobs.keys().map(String::as_str).collect()
    }

    /// Every known grob property name. See [`BuiltinDb::grob_names`].
    #[must_use]
    pub fn grob_property_names(&self) -> Vec<&str> {
        self.0.grob_properties.keys().map(String::as_str).collect()
    }

    /// Every known grob interface name. See [`BuiltinDb::grob_names`].
    #[must_use]
    pub fn interface_names(&self) -> Vec<&str> {
        self.0.interfaces.keys().map(String::as_str).collect()
    }

    /// Every known context type name. See [`BuiltinDb::grob_names`].
    #[must_use]
    pub fn context_names(&self) -> Vec<&str> {
        self.0.contexts.keys().map(String::as_str).collect()
    }

    /// Every known context property name. See [`BuiltinDb::grob_names`].
    #[must_use]
    pub fn context_property_names(&self) -> Vec<&str> {
        self.0
            .context_properties
            .keys()
            .map(String::as_str)
            .collect()
    }

    /// Every known translator name. See [`BuiltinDb::grob_names`].
    #[must_use]
    pub fn translator_names(&self) -> Vec<&str> {
        self.0.translators.keys().map(String::as_str).collect()
    }

    /// Every default-consisted translator of `context`, in the order the output definition
    /// lists them: the `\layout` engravers first, then the `\midi` performers.
    #[must_use]
    pub fn context_consists(&self, context: &str) -> Vec<&str> {
        let Some(consists) = self.0.context_consists.get(context) else {
            return Vec::new();
        };
        consists
            .layout
            .iter()
            .chain(&consists.midi)
            .map(String::as_str)
            .collect()
    }

    /// The context properties the translators `context` consists by default declare that they
    /// read or write, alphabetically.
    ///
    /// **This is a ranking signal, never a filter.** A translator's declared
    /// `properties-read`/`properties-written` lists are what it *declares*, which is not the same
    /// claim as what it touches: `midiInstrument` appears in no translator's lists in either
    /// default output definition, yet setting it in a `Staff`'s `\with` block is exactly what a
    /// user does. Sorting a context's own properties first is sound; hiding every other property is
    /// not. A test below pins the counter-example.
    ///
    /// Empty for an unknown context, and empty for a release whose database predates these tables
    /// — in both cases a caller's ranking degrades to its unranked order rather than to a wrong
    /// one.
    #[must_use]
    pub fn context_relevant_properties(&self, context: &str) -> Vec<&str> {
        let mut names: Vec<&str> = self
            .context_consists(context)
            .into_iter()
            .filter_map(|name| self.0.translators.get(name))
            .flat_map(|translator| {
                translator
                    .properties_read
                    .iter()
                    .chain(&translator.properties_written)
            })
            .map(String::as_str)
            .collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    /// The variables the `\paper`, `\layout` or `\midi` output definition defines — `kind` is
    /// `"paper"`, `"layout"` or `"midi"`.
    ///
    /// `None` for any other name, and `None` for a release whose database predates this table: the
    /// silence rule, which a caller honours by offering nothing rather than by falling back to
    /// another release's vocabulary.
    #[must_use]
    pub fn output_def_variables(&self, kind: &str) -> Option<&OutputDefVariables> {
        self.0.output_def_variables.get(kind)
    }

    /// The `\header` fields this release's own default titling markups read, alphabetically.
    ///
    /// Not every field `\header` accepts — it accepts any identifier — but the ones
    /// `bookTitleMarkup` and its siblings consume. Empty for a release whose database predates
    /// this table.
    #[must_use]
    pub fn header_fields(&self) -> &[String] {
        &self.0.header_fields
    }

    /// Every clef name `\clef` accepts, alphabetically. Empty for a release whose database
    /// predates this table.
    #[must_use]
    pub fn clefs(&self) -> &[String] {
        &self.0.clefs
    }

    /// Every MIDI instrument name `midiInstrument` accepts, alphabetically. Empty for a release
    /// whose database predates this table.
    #[must_use]
    pub fn midi_instruments(&self) -> &[String] {
        &self.0.midi_instruments
    }

    /// Every glyph name `\musicglyph` accepts, alphabetically — the glyph list of the Emmentaler
    /// font this release ships, which is why the count differs between releases. Empty for a
    /// release whose database predates this table.
    #[must_use]
    pub fn music_glyphs(&self) -> &[String] {
        &self.0.music_glyphs
    }

    /// Every accidental style `\accidentalStyle` accepts, alphabetically. Empty for a release
    /// whose database predates this table.
    #[must_use]
    pub fn accidental_styles(&self) -> &[String] {
        &self.0.accidental_styles
    }

    /// Every key mode `\key` accepts as its second argument, alphabetically. Empty for a release
    /// whose database predates this table.
    #[must_use]
    pub fn key_modes(&self) -> &[String] {
        &self.0.key_modes
    }

    /// Every type word `\repeat` accepts, with the release it was transcribed for and the
    /// documentation section it came from — the one curated vocabulary in this database, and the
    /// only query here whose answer is not an extraction. See [`CuratedVocabulary`].
    ///
    /// Its `words` are empty for a release whose database predates this table.
    #[must_use]
    pub fn repeat_types(&self) -> &CuratedVocabulary {
        &self.0.repeat_types
    }

    /// LilyPond's description of the `\paper` variable `name`. `None` for a variable it does not
    /// document, and for every variable of a release that ships no descriptions.
    #[must_use]
    pub fn paper_variable_doc(&self, name: &str) -> Option<&PaperVariableDoc> {
        self.0.paper_variable_docs.get(name)
    }

    /// The `ly:` Scheme procedure named `name` — LilyPond's own Scheme API, as it is callable
    /// inside `#( … )`.
    ///
    /// Only the `ly:` namespace: see [`crate::builtins::schema::SchemeProcedureInfo`] for what
    /// that leaves out and why. `None` for a release whose database predates the table.
    #[must_use]
    pub fn scheme_procedure(&self, name: &str) -> Option<&SchemeProcedureInfo> {
        self.0.scheme_procedures.get(name)
    }

    /// Every known `ly:` Scheme procedure name. See [`BuiltinDb::grob_names`].
    #[must_use]
    pub fn scheme_procedure_names(&self) -> Vec<&str> {
        self.0
            .scheme_procedures
            .keys()
            .map(String::as_str)
            .collect()
    }

    /// Every known markup command name. See [`BuiltinDb::grob_names`].
    #[must_use]
    pub fn markup_command_names(&self) -> Vec<&str> {
        self.0.markup_commands.keys().map(String::as_str).collect()
    }

    /// Every known music function name. See [`BuiltinDb::grob_names`].
    ///
    /// Also includes well-known articulation names and structural/mode keywords that are not
    /// registered as music functions or markup commands in LilyPond's own introspection (see
    /// `EXTRA_COMMANDS`) but are valid, commonly-typed commands.
    #[must_use]
    pub fn music_function_names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.0.music_functions.keys().map(String::as_str).collect();
        names.extend(EXTRA_COMMANDS.iter().map(|(name, _)| *name));
        names
    }

    /// The documentation string for a well-known command that isn't in the introspected
    /// `music_functions`/`markup_commands` tables — an articulation (`\accent`) or a
    /// structural/mode keyword (`\markup`, `\score`, `\header`, …). See `EXTRA_COMMANDS`.
    #[must_use]
    pub fn extra_command_description(&self, name: &str) -> Option<&'static str> {
        EXTRA_COMMANDS
            .iter()
            .find(|(candidate, _)| *candidate == name)
            .map(|(_, description)| *description)
    }
}

/// Whether `name` (without its leading `\`) is one of `EXTRA_COMMANDS` — the single source of
/// truth shared by completion, hover, and `crate::diagnostics`'s "unresolved reference" check, so
/// the three never drift out of sync with each other the way a duplicated list would.
#[must_use]
pub fn is_extra_command(name: &str) -> bool {
    EXTRA_COMMANDS
        .iter()
        .any(|(candidate, _)| *candidate == name)
}

/// Commands real, valid in LilyPond source that this crate cannot discover by introspecting a
/// LilyPond installation the way `xtask gen-builtins` does for `music_functions`/
/// `markup_commands`: articulations are shorthand events, not `ly:music-function?` bindings, and
/// structural/mode keywords (`\markup`, `\score`, `\header`, …) are lexer-level reserved words,
/// not Scheme bindings at all — see `crates/lilyparse/src/lexer/mod.rs`'s `MODE_SWITCH_COMMANDS`
/// and `xtask/src/command/gen_builtins_probe.scm`'s markup/music-function extraction, neither of
/// which ever sees these names. Kept here, not duplicated at each call site.
const EXTRA_COMMANDS: &[(&str, &str)] = &[
    ("context", "### `\\context`\n\n*context selection or definition*\n\nPlaces music in an existing context of the specified type and optional identifier, creating it if necessary. Inside `\\layout` or `\\midi`, a `\\context { … }` block defines or modifies a context type.\n\n```lilypond\n\\context Voice = \"melody\" { c4 d e f }\n```"),
    ("set", "### `\\set`\n\n*context property assignment*\n\nSets a context property. An optional context prefix selects the context; without one, the current context is used.\n\n```lilypond\n\\set Staff.instrumentName = \"Violin\"\n```"),
    ("unset", "### `\\unset`\n\n*context property removal*\n\nRemoves a context's explicit property value, allowing inheritance from its enclosing context.\n\n```lilypond\n\\unset Staff.instrumentName\n```"),
    ("revert", "### `\\revert`\n\n*grob property override removal*\n\nRemoves the most recent override for a grob property, restoring the preceding setting. An optional context prefix selects the context.\n\n```lilypond\n\\revert Staff.NoteHead.color\n```"),
    ("repeat", "### `\\repeat`\n\n*music repetition*\n\nRepeats a music expression a specified number of times. The repeat type controls its notation and playback, for example `volta` for repeat signs or `unfold` for written-out repetitions.\n\n```lilypond\n\\repeat volta 2 { c4 d e f }\n```"),
    ("alternative", "### `\\alternative`\n\n*alternative endings*\n\nSupplies alternative music sections for a repeat. Each enclosed music expression provides an ending; `\\volta` can specify which repeat passes use it.\n\n```lilypond\n\\repeat volta 2 { c4 }\n\\alternative { { d4 } { e4 } }\n```"),
    ("tempo", "### `\\tempo`\n\n*tempo indication*\n\nSets a printed tempo indication and, when a metronome value is supplied, the MIDI playback tempo. It accepts text or markup, a metronome indication, or both.\n\n```lilypond\n\\tempo \"Allegro\" 4 = 120\n```"),
    ("consists", "### `\\consists`\n\n*translator addition*\n\nAdds an engraver or performer to a context definition or a `\\with` block.\n\n```lilypond\n\\new Staff \\with { \\consists Ambitus_engraver } { c4 }\n```"),
    ("remove", "### `\\remove`\n\n*translator removal*\n\nRemoves an engraver or performer from a context definition or a `\\with` block.\n\n```lilypond\n\\new Staff \\with { \\remove Clef_engraver } { c4 }\n```"),
    ("accepts", "### `\\accepts`\n\n*accepted child context*\n\nAllows a context type to contain the named child context type. Used inside a context definition."),
    ("denies", "### `\\denies`\n\n*excluded child context*\n\nRemoves the named child context type from those accepted by a context definition."),
    ("alias", "### `\\alias`\n\n*context type alias*\n\nAdds a context type alias to a context definition, allowing commands addressed to that type to apply to it. This differs from a context instance identifier such as `= \"melody\"`."),
    ("defaultchild", "### `\\defaultchild`\n\n*default child context*\n\nSets the child context type created implicitly when music needs a child context. Used inside a context definition."),
    ("name", "### `\\name`\n\n*context type name*\n\nNames a context type inside a context definition. The name can subsequently be used with `\\new` or `\\context`."),
    ("type", "### `\\type`\n\n*context implementation type*\n\nSelects the translator-group implementation for a context definition, for example `Engraver_group` or `Performer_group`."),
    ("description", "### `\\description`\n\n*context description*\n\nSets the documentation string for a context definition."),
    ("breve", "### `\\breve`\n\n*duration*\n\nA double whole-note duration, equivalent to two whole notes. It follows a pitch, rest or chord and accepts augmentation dots and duration multipliers."),
    ("longa", "### `\\longa`\n\n*duration*\n\nA duration equivalent to four whole notes. It follows a pitch, rest or chord and accepts augmentation dots and duration multipliers."),
    ("maxima", "### `\\maxima`\n\n*duration*\n\nA duration equivalent to eight whole notes. It follows a pitch, rest or chord and accepts augmentation dots and duration multipliers."),
    ("accent", "**\\accent** — articulation: play the note with a strong accent."),
    ("staccato", "**\\staccato** — articulation: play the note short and detached."),
    ("marcato", "**\\marcato** — articulation: play the note with strong, marked emphasis."),
    ("tenuto", "**\\tenuto** — articulation: hold the note for its full value."),
    ("portato", "**\\portato** — articulation: staccato and slur combined (semi-detached)."),
    ("harmonic", "**\\harmonic** — articulation: play the note as a natural harmonic."),
    ("open", "**\\open** — articulation: open string or open brass/horn note."),
    ("stopped", "**\\stopped** — articulation: stopped brass/horn note, or left-hand pizzicato."),
    ("turn", "**\\turn** — ornament: play a turn around the note."),
    ("downbow", "**\\downbow** — articulation: bow the note with a down-bow stroke."),
    ("upbow", "**\\upbow** — articulation: bow the note with an up-bow stroke."),
    ("flageolet", "**\\flageolet** — articulation: play the note as a flageolet (harmonic)."),
    ("thumb", "**\\thumb** — articulation: thumb position (string instruments)."),
    ("lheel", "**\\lheel** — articulation: organ pedal, left heel."),
    ("rheel", "**\\rheel** — articulation: organ pedal, right heel."),
    ("ltoe", "**\\ltoe** — articulation: organ pedal, left toe."),
    ("rtoe", "**\\rtoe** — articulation: organ pedal, right toe."),
    ("snappizzicato", "**\\snappizzicato** — articulation: Bartók (snap) pizzicato."),
    ("fermata", "**\\fermata** — articulation: hold the note or rest beyond its written value."),
    ("markup", "**\\markup** — start a markup expression, LilyPond's text/graphics language."),
    (
        "markuplist",
        "**\\markuplist** — start a markup-list expression, producing several markup objects.",
    ),
    (
        "score",
        "**\\score** — a block combining one music expression with `\\layout`/`\\midi` output requests for it.",
    ),
    (
        "override",
        "### `\\override`\n\n*grob property override*\n\nSets a grob property in a context, affecting subsequent objects of that type. The context prefix is optional. Use `\\revert` to remove the override, or prefix it with `\\once` to apply it only at the next musical moment.\n\n```lilypond\n\\override Staff.NoteHead.color = #red\n```",
    ),
    (
        "new",
        "### `\\new`\n\n*context creation*\n\nCreates a new context of the specified type and places the following music in it. An optional `= \"name\"` gives the context an identifier; `\\with { … }` customises that instance.\n\n```lilypond\n\\new Staff { c4 d e f }\n```",
    ),
    (
        "with",
        "### `\\with`\n\n*context modifications*\n\nCustomises a context when it is created. The block can set initial context properties, override grob properties, and add or remove engravers for that instance. Place it after the context type and optional identifier, before the music.\n\n```lilypond\n\\new Staff \\with { instrumentName = \"Violin\" } { c4 }\n```",
    ),
    ("change", "### `\\change`\n\n*staff change*\n\nMoves the following notes of a voice to another named context, as between the two staves of a piano part.\n\n```lilypond\n\\change Staff = \"lower\"\n```"),
    ("default", "**\\default** — takes the default value where a command asks for one, as in `\\mark \\default`."),
    ("sequential", "**\\sequential** — start a sequential music expression, the long form of `{ … }`."),
    ("simultaneous", "**\\simultaneous** — start a simultaneous music expression, the long form of `<< … >>`."),
    ("notemode", "**\\notemode** — enter note-input mode."),
    ("rest", "**\\rest** — turns the preceding pitch into a rest printed at that position."),
    (
        "RemoveEmptyStaves",
        "**\\RemoveEmptyStaves** — context modification that hides staves holding only rests, except in the first system.",
    ),
    (
        "RemoveAllEmptyStaves",
        "**\\RemoveAllEmptyStaves** — context modification that hides staves holding only rests, in every system.",
    ),
    (
        "EnableGregorianDivisiones",
        "**\\EnableGregorianDivisiones** — context modification for the divisiones of Gregorian chant.",
    ),
    ("mm", "**\\mm** — millimetre, the unit of a length: `indent = 15\\mm`."),
    ("cm", "**\\cm** — centimetre, a unit of length."),
    ("in", "**\\in** — inch, a unit of length."),
    ("pt", "**\\pt** — printer's point, a unit of length."),
    ("bp", "**\\bp** — big point (1/72 inch), a unit of length."),
    ("book", "**\\book** — a block grouping one or more `\\score`s into a single output file."),
    (
        "bookpart",
        "**\\bookpart** — a block grouping scores and markup within a `\\book`, restarting page numbering.",
    ),
    ("header", "**\\header** — a block of metadata (title, composer, …) for the current scope."),
    ("paper", "**\\paper** — a block of page layout settings (page size, margins, …)."),
    ("layout", "**\\layout** — a block of layout settings for a `\\score` or `\\book`."),
    ("midi", "**\\midi** — a block requesting MIDI output for the enclosing `\\score`."),
    ("version", "**\\version** — declares the LilyPond version this file was written for."),
    ("include", "**\\include** — textually includes another LilyPond source file."),
    ("lyricmode", "**\\lyricmode** — enter lyric-input mode."),
    ("addlyrics", "**\\addlyrics** — align a block of lyrics to the preceding music expression."),
    ("lyricsto", "**\\lyricsto** — align a block of lyrics to a named voice's music."),
    ("chordmode", "**\\chordmode** — enter chord-input mode."),
    ("chords", "**\\chords** — enter chord-input mode (alias of `\\chordmode`)."),
    ("drummode", "**\\drummode** — enter drum-input mode."),
    ("figuremode", "**\\figuremode** — enter figured-bass-input mode."),
    ("figures", "**\\figures** — enter figured-bass-input mode (alias of `\\figuremode`)."),
];

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::builtins::schema::{SchemeValue, TranslatorKind};

    #[test]
    fn both_embedded_versions_are_reachable_exactly() {
        let v2244 = BuiltinDb::for_version(BuiltinDbVersion::new(2, 24, 4)).unwrap();
        assert_eq!(v2244.version(), BuiltinDbVersion::new(2, 24, 4));
        let v2260 = BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).unwrap();
        assert_eq!(v2260.version(), BuiltinDbVersion::new(2, 26, 0));
    }

    /// The two embedded databases must actually **differ**, in real, extracted content — not merely
    /// both be reachable under their own version, which two copies of the same bytes with a version
    /// label swapped would also satisfy.
    #[test]
    fn the_two_embedded_versions_differ_in_real_recorded_content() {
        let v2244 = BuiltinDb::for_version(BuiltinDbVersion::new(2, 24, 4)).unwrap();
        let v2260 = BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).unwrap();

        assert_ne!(
            v2244.0.grobs.len(),
            v2260.0.grobs.len(),
            "2.24.4 and 2.26.0 must not report the same grob count"
        );
        assert_ne!(
            v2244.0.grob_properties.len(),
            v2260.0.grob_properties.len(),
            "2.24.4 and 2.26.0 must not report the same grob-property count"
        );
        assert_ne!(
            v2244.0.markup_commands.len(),
            v2260.0.markup_commands.len(),
            "2.24.4 and 2.26.0 must not report the same markup-command count"
        );
        assert_ne!(
            v2244.0.music_functions.len(),
            v2260.0.music_functions.len(),
            "2.24.4 and 2.26.0 must not report the same music-function count"
        );

        // A markup command whose existence itself changed between releases:
        // `markup-function-internal?` (and therefore its absence from 2.24.4's own extraction
        // logic) is documented in `xtask/src/command/gen_builtins_probe.scm`; here, a concrete
        // per-grob difference is asserted instead, so this test fails loudly if a future
        // regeneration ever produces two copies of the same data by accident.
        assert_ne!(
            v2244.0.grobs, v2260.0.grobs,
            "the two versions' grob descriptions must not be byte-for-byte identical"
        );
    }

    #[test]
    fn a_version_between_the_two_gets_the_nearest_not_newer_one() {
        let db = BuiltinDb::for_version(BuiltinDbVersion::new(2, 25, 0)).unwrap();
        assert_eq!(db.version(), BuiltinDbVersion::new(2, 24, 4));
    }

    #[test]
    fn a_version_older_than_everything_embedded_still_gets_a_database() {
        let db = BuiltinDb::for_version(BuiltinDbVersion::new(2, 20, 0)).unwrap();
        assert_eq!(db.version(), BuiltinDbVersion::new(2, 24, 4));
    }

    #[test]
    fn a_version_newer_than_everything_embedded_gets_the_newest_one() {
        let db = BuiltinDb::for_version(BuiltinDbVersion::new(2, 28, 0)).unwrap();
        assert_eq!(db.version(), BuiltinDbVersion::new(2, 26, 0));
    }

    /// Every committed database deserialises. `Embedded::get` degrades a database whose bytes fail
    /// to deserialise to `BuiltinData::default()` rather than panicking, which is the right
    /// behaviour and also a perfect hiding place: a field added to `BuiltinData` without
    /// regenerating every committed file would empty that file's database silently, and every other
    /// test here would still pass. This one would not.
    #[test]
    fn every_embedded_version_deserialises_with_all_of_its_tables_populated() {
        for version in BuiltinDb::embedded_versions() {
            let db = BuiltinDb::for_version(version).unwrap();
            assert!(!db.0.grobs.is_empty(), "{version}: no grobs");
            assert!(
                !db.0.grob_properties.is_empty(),
                "{version}: no grob properties"
            );
            assert!(!db.0.interfaces.is_empty(), "{version}: no interfaces");
            assert!(!db.0.contexts.is_empty(), "{version}: no contexts");
            assert!(
                !db.0.markup_commands.is_empty(),
                "{version}: no markup commands"
            );
            assert!(
                !db.0.music_functions.is_empty(),
                "{version}: no music functions"
            );
            assert!(
                !db.0.predefined_music_events.is_empty(),
                "{version}: no predefined music events"
            );
            assert!(!db.0.pitch_names.is_empty(), "{version}: no pitch names");
            assert!(!db.0.drum_names.0.is_empty(), "{version}: no drum names");
            assert!(
                !db.0.context_properties.is_empty(),
                "{version}: no context properties"
            );
            assert!(!db.0.translators.is_empty(), "{version}: no translators");
            assert!(
                !db.0.context_consists.is_empty(),
                "{version}: no context consists lists"
            );
            assert!(
                !db.0.output_def_variables.is_empty(),
                "{version}: no output-definition variables"
            );
            assert!(
                !db.0.header_fields.is_empty(),
                "{version}: no header fields"
            );
            assert!(!db.0.clefs.is_empty(), "{version}: no clefs");
            assert!(
                !db.0.midi_instruments.is_empty(),
                "{version}: no MIDI instruments"
            );
            assert!(!db.0.music_glyphs.is_empty(), "{version}: no music glyphs");
            assert!(
                !db.0.accidental_styles.is_empty(),
                "{version}: no accidental styles"
            );
            assert!(!db.0.key_modes.is_empty(), "{version}: no key modes");
            assert!(
                !db.0.repeat_types.words.is_empty(),
                "{version}: no repeat types"
            );
            assert!(
                !db.0.scheme_procedures.is_empty(),
                "{version}: no scheme procedures"
            );
        }
    }

    /// The counts extracted from 2.26.0, so that a section the probe silently stops extracting
    /// fails here rather than quietly halving a completion list.
    #[test]
    fn the_extracted_vocabulary_counts_match_the_recorded_ones() {
        let db = BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).unwrap();
        assert_eq!(db.context_property_names().len(), 236);
        assert_eq!(db.translator_names().len(), 163);
        assert_eq!(db.output_def_variables("paper").unwrap().names().len(), 92);
        assert_eq!(db.header_fields().len(), 13);
        // The design records 102 clefs, which is the length of `supported-clefs` including the bare
        // `newline` symbols it uses to lay out its own error message. The clefs themselves are 79.
        assert_eq!(db.clefs().len(), 79);
        assert_eq!(db.midi_instruments().len(), 153);
        assert_eq!(db.music_glyphs().len(), 664);
        assert_eq!(db.accidental_styles().len(), 20);
        assert_eq!(db.key_modes().len(), 9);
        assert_eq!(db.repeat_types().words.len(), 5);
        assert_eq!(db.scheme_procedure_names().len(), 786);
    }

    /// LilyPond's own Scheme API, with the two facts introspection gives about each procedure:
    /// what it takes, and what it says about itself. `ly:grob-property` is the case that shows
    /// they are separate — it is a C++ primitive with a real arity and no docstring at all, since
    /// its documentation is the Internals Reference rather than the binding.
    #[test]
    fn a_scheme_procedure_carries_its_arity_and_whatever_documentation_it_has() {
        let db = BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).unwrap();
        let grob_property = db.scheme_procedure("ly:grob-property").unwrap();
        assert_eq!(grob_property.required, 2);
        assert_eq!(grob_property.optional, 1);
        assert!(!grob_property.rest);
        assert!(grob_property.description.is_empty());

        assert!(
            db.scheme_procedure_names()
                .iter()
                .all(|name| name.starts_with("ly:")),
            "the table is LilyPond's own namespace and nothing else"
        );
        assert!(
            db.scheme_procedure("make-music").is_none(),
            "a non-`ly:` helper is deliberately not in this table"
        );
        assert!(db.scheme_procedure("display").is_none(), "nor is Guile's");

        // A per-release difference, not one list labelled twice.
        let v2244 = BuiltinDb::for_version(BuiltinDbVersion::new(2, 24, 4)).unwrap();
        assert_eq!(v2244.scheme_procedure_names().len(), 749);
    }

    /// The `\paper` scope is where an output definition's variables actually are; `\layout` and
    /// `\midi` define almost nothing of their own, because what a reader would call their contents
    /// — the context definitions — are not variables and live in the `contexts` table instead.
    /// Pinned here so that the emptiness a caller sees is a recorded fact about LilyPond rather
    /// than a suspected extraction failure.
    #[test]
    fn output_definition_variables_are_the_paper_ones_and_the_dimension_constants() {
        let db = BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).unwrap();
        let paper = db.output_def_variables("paper").unwrap();
        assert!(paper.names().contains(&"indent"), "{:?}", paper.names());
        assert!(paper.names().contains(&"ragged-bottom"));
        assert_eq!(
            paper.get("indent"),
            Some(&SchemeValue::Number("15.0".into()))
        );
        assert_eq!(paper.get("ragged-bottom"), Some(&SchemeValue::Bool(false)));

        let layout = db.output_def_variables("layout").unwrap();
        assert_eq!(layout.names().len(), 7);
        assert!(layout.names().contains(&"mm"));
        assert!(
            !layout.names().contains(&"Staff"),
            "a context definition is not a variable: {:?}",
            layout.names()
        );
        assert!(db.context("Staff").is_some());

        assert_eq!(db.output_def_variables("midi").unwrap().names().len(), 1);
        assert!(db.output_def_variables("score").is_none());
    }

    /// An opaque object's printed form carries a heap address that differs between two runs of the
    /// same LilyPond; the probe strips it, and 2.24.4's `fonts` variable is the value that would
    /// otherwise have made the generator's output non-deterministic. `#<Mom 3/16>`, whose printed
    /// form carries real content and no address, is left alone — which the grob table still proves
    /// by containing it.
    ///
    /// 2.26.0's `\paper` scope no longer defines `fonts` at all, which is why this asks the older
    /// release: the hazard is a property of the value, not of the release, and the older database
    /// is where the value still is.
    #[test]
    fn an_opaque_default_value_carries_no_heap_address() {
        let db = BuiltinDb::for_version(BuiltinDbVersion::new(2, 24, 4)).unwrap();
        let fonts = db.output_def_variables("paper").unwrap().get("fonts");
        assert_eq!(
            fonts,
            Some(&SchemeValue::Other("#<<Font-tree-node>>".into())),
            "the `fonts` variable must be recorded without the address `write` prints for it"
        );
        assert!(BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0))
            .unwrap()
            .output_def_variables("paper")
            .unwrap()
            .get("fonts")
            .is_none());
    }

    /// 2.24.4 ships no description table, and nothing from another release stands in for it.
    #[test]
    fn paper_variable_descriptions_are_the_releases_own() {
        let db = BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).unwrap();
        let line_width = db.paper_variable_doc("line-width").unwrap();
        assert_eq!(line_width.type_predicate, "positive-number?");
        assert!(line_width.description.contains("horizontal extent"));
        assert!(db.paper_variable_doc("indent").is_some());

        let v2244 = BuiltinDb::for_version(BuiltinDbVersion::new(2, 24, 4)).unwrap();
        assert!(v2244.paper_variable_doc("indent").is_none());
    }

    #[test]
    fn the_closed_vocabularies_hold_the_words_they_are_named_for() {
        let db = BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).unwrap();

        assert!(db.header_fields().iter().any(|field| field == "composer"));
        assert!(db.header_fields().iter().any(|field| field == "title"));

        assert!(db.clefs().iter().any(|clef| clef == "treble"));
        assert!(db.clefs().iter().any(|clef| clef == "bass"));
        assert!(
            !db.clefs().iter().any(|clef| clef == "newline"),
            "`supported-clefs`' own layout separators are not clefs"
        );

        // A name with a space in it, which is also the check that the probe's output survives the
        // s-expression round trip as a string rather than as two barewords.
        assert!(db
            .midi_instruments()
            .iter()
            .any(|instrument| instrument == "acoustic grand"));
        assert!(db
            .midi_instruments()
            .iter()
            .any(|instrument| instrument == "violin"));

        assert!(db.music_glyphs().iter().any(|glyph| glyph == "clefs.C"));
        assert!(db.music_glyphs().iter().any(|glyph| glyph == "rests.2"));

        assert!(db.accidental_styles().iter().any(|style| style == "modern"));
        assert!(db
            .accidental_styles()
            .iter()
            .any(|style| style == "dodecaphonic"));

        assert!(db.key_modes().iter().any(|mode| mode == "major"));
        assert!(db.key_modes().iter().any(|mode| mode == "dorian"));

        assert!(db.repeat_types().words.iter().any(|word| word == "volta"));
        assert!(db.repeat_types().words.iter().any(|word| word == "tremolo"));
    }

    /// Every vocabulary is sorted and free of duplicates — the property that makes two runs of the
    /// generator against one installation produce byte-identical output even where the underlying
    /// Scheme value is a hash order.
    #[test]
    fn every_word_list_is_sorted_and_deduplicated() {
        for version in BuiltinDb::embedded_versions() {
            let db = BuiltinDb::for_version(version).unwrap();
            for (name, words) in [
                ("header fields", db.header_fields()),
                ("clefs", db.clefs()),
                ("MIDI instruments", db.midi_instruments()),
                ("music glyphs", db.music_glyphs()),
                ("accidental styles", db.accidental_styles()),
                ("key modes", db.key_modes()),
                ("repeat types", db.repeat_types().words.as_slice()),
            ] {
                let mut sorted = words.to_vec();
                sorted.sort();
                sorted.dedup();
                assert_eq!(sorted.as_slice(), words, "{version}: {name} are not sorted");
            }
        }
    }

    /// The curated list is the one vocabulary here that a human wrote down, so the two facts that
    /// make it auditable travel with it. See `CuratedVocabulary`.
    #[test]
    fn the_one_curated_vocabulary_carries_its_release_and_its_citation() {
        for version in BuiltinDb::embedded_versions() {
            let db = BuiltinDb::for_version(version).unwrap();
            let curated = db.repeat_types();
            assert_eq!(curated.transcribed_for, "2.26.0", "{version}");
            assert!(
                curated.citation.contains("Notation Reference"),
                "{version}: {}",
                curated.citation
            );
        }
    }

    /// The vocabularies are extracted per release, not one list labelled twice: the font a release
    /// ships and the clefs its parser knows both changed between the two embedded releases.
    #[test]
    fn the_two_releases_vocabularies_differ_where_the_releases_differ() {
        let v2244 = BuiltinDb::for_version(BuiltinDbVersion::new(2, 24, 4)).unwrap();
        let v2260 = BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).unwrap();
        assert_eq!(v2244.clefs().len(), 73);
        assert_eq!(v2244.music_glyphs().len(), 632);
        assert_ne!(v2244.clefs(), v2260.clefs());
        assert_ne!(v2244.music_glyphs(), v2260.music_glyphs());
        // And where they do not differ, they are equal rather than merely similar: the MIDI
        // instrument list is General MIDI's own 128 programs plus LilyPond's aliases, and has no
        // reason to move between releases.
        assert_eq!(v2244.midi_instruments(), v2260.midi_instruments());
    }

    #[test]
    fn a_context_property_carries_its_predicate_and_documentation() {
        let db = BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).unwrap();
        let property = db.context_property("instrumentName").unwrap();
        assert_eq!(property.type_predicate, "cheap-markup?");
        assert!(property.description.contains("left of a staff"));
        // A grob property and a context property are separate namespaces, and a name in one is
        // not in the other.
        assert!(db.grob_property("instrumentName").is_none());
    }

    #[test]
    fn a_translator_is_classified_engraver_performer_or_neither() {
        let db = BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).unwrap();
        let engraver = db.translator("Note_heads_engraver").unwrap();
        assert_eq!(engraver.kind, TranslatorKind::Engraver);
        assert!(engraver.grobs_created.iter().any(|grob| grob == "NoteHead"));
        assert_eq!(
            db.translator("Staff_performer").unwrap().kind,
            TranslatorKind::Performer
        );
        // An opt-in engraver nothing consists by default is still an engraver — the case that
        // makes the `consists`-derived classification wrong. See `TranslatorKind`'s own note.
        assert_eq!(
            db.translator("Ambitus_engraver").unwrap().kind,
            TranslatorKind::Engraver
        );
        assert!(db
            .context_consists("Staff")
            .iter()
            .all(|name| *name != "Ambitus_engraver"));
        assert_eq!(
            db.translator("Timing_translator").unwrap().kind,
            TranslatorKind::Unknown,
            "LilyPond's own two plain translators are neither, and are recorded as neither"
        );
    }

    #[test]
    fn a_contexts_consists_lists_its_layout_engravers_and_midi_performers() {
        let db = BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).unwrap();
        let consists = db.context_consists("Staff");
        assert!(consists.contains(&"Staff_symbol_engraver"), "{consists:?}");
        assert!(db.context_consists("NoSuchContext").is_empty());
    }

    /// The relevance signal's verified counter-example, as a test rather than as a comment: the
    /// relevance signal is real (`instrumentName` is in it) and incomplete (`midiInstrument` is
    /// not), which is precisely why a caller may sort on it and may not filter on it.
    #[test]
    fn context_relevance_is_a_real_but_incomplete_signal() {
        let db = BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).unwrap();
        let relevant = db.context_relevant_properties("Staff");
        assert!(relevant.contains(&"instrumentName"), "{relevant:?}");
        assert!(
            !relevant.contains(&"midiInstrument"),
            "midiInstrument is declared by no translator — the reason this is a ranking signal \
             and not a filter. If this ever starts passing, the rationale needs revisiting, \
             not its rule."
        );
        assert!(db.context_property("midiInstrument").is_some());
        assert!(db.context_relevant_properties("NoSuchContext").is_empty());
    }

    #[test]
    fn an_unknown_name_never_panics_and_answers_none() {
        let db = BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).unwrap();
        assert!(db.grob("NoSuchGrobEverInvented").is_none());
        assert!(db.grob_property("no-such-property").is_none());
        assert!(db.interface("no-such-interface").is_none());
        assert!(db.context("NoSuchContext").is_none());
        assert!(db.markup_command("noSuchCommand").is_none());
        assert!(db.music_function("noSuchFunction").is_none());
        assert!(db.pitch_names("no-such-language").is_none());
        assert!(db.context_property("noSuchContextProperty").is_none());
        assert!(db.translator("No_such_engraver").is_none());
        assert!(db.scheme_procedure("ly:no-such-procedure").is_none());
        assert!(db
            .output_def_variables("no-such-output-definition")
            .is_none());
        assert!(db
            .output_def_variables("paper")
            .unwrap()
            .get("no-such-variable")
            .is_none());
    }
}
