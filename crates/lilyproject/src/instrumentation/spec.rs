// SPDX-License-Identifier: MIT OR Apache-2.0

//! The ensemble specification itself: a typed, versioned, human-readable description of what a
//! generated project contains.
//!
//! One Rust model serves both spellings the specification has — TOML for a file a person keeps
//! beside a project (`instrumentation.toml`), JSON for the bridge — so the two cannot drift. Every
//! key is kebab-case, every table rejects keys it does not know, and a file declaring a newer
//! `spec-version` than this build reads is refused by name rather than half-understood.

use serde::{Deserialize, Serialize};

/// The specification format this build reads and writes.
pub const ENSEMBLE_SPEC_VERSION: u32 = 1;

/// The file name a saved specification takes inside a generated project.
pub const SPEC_FILE_NAME: &str = "instrumentation.toml";

/// The oldest LilyPond release generated source is verified against. Every construct the
/// generator writes — `set-paper-size "a4landscape"`, `\partCombine`, `\RemoveAllEmptyStaves`,
/// the predefined string tunings — was compiled without warnings on 2.24.4 and 2.26.0
/// (`docs/PROJECT-GENERATION.md` §5); nothing older was measured, so nothing older is offered.
pub const OLDEST_SUPPORTED_LILYPOND: &str = "2.24.0";

/// A whole generated project, described.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct EnsembleSpec {
    /// The format version; see [`ENSEMBLE_SPEC_VERSION`].
    pub spec_version: u32,
    /// Names written into the manifest and every `\header`.
    #[serde(default)]
    pub project: ProjectInfo,
    /// Musical settings shared by every file.
    #[serde(default)]
    pub music: MusicSettings,
    /// How the generated source is distributed over files.
    #[serde(default)]
    pub layout: FileLayout,
    /// An optional house-style include, read by every entry file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub house_style: Option<HouseStyle>,
    /// Which outputs the project builds.
    #[serde(default)]
    pub targets: TargetsSpec,
    /// The instruments, in declaration order.
    #[serde(default)]
    pub instruments: Vec<InstrumentSpec>,
    /// Staff groups, each naming its members.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<GroupSpec>,
    /// The top-level score order: instrument and group ids. Empty means "declaration order", with
    /// each group placed where its first member was declared (see
    /// [`crate::instrumentation::validate`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<String>,
}

impl Default for EnsembleSpec {
    fn default() -> Self {
        Self {
            spec_version: ENSEMBLE_SPEC_VERSION,
            project: ProjectInfo::default(),
            music: MusicSettings::default(),
            layout: FileLayout::default(),
            house_style: None,
            targets: TargetsSpec::default(),
            instruments: Vec::new(),
            groups: Vec::new(),
            order: Vec::new(),
        }
    }
}

/// The names a project carries.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ProjectInfo {
    /// `project.name` in the manifest. Empty means "the destination directory's name".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// `title` in every `\header`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// `subtitle` in the scores' `\header`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub subtitle: String,
    /// `composer` in every `\header`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub composer: String,
}

/// Settings every generated file shares.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct MusicSettings {
    /// The release written in every `\version`, and the manifest's `>=` requirement.
    #[serde(default = "default_lilypond_version")]
    pub lilypond_version: String,
    /// The note-name language written in every `\language` and used to spell every pitch.
    #[serde(default = "default_language")]
    pub language: String,
    /// How music variables enter pitches.
    #[serde(default)]
    pub pitch_entry: PitchEntry,
    /// The concert key, as a nederlands pitch name (`c`, `ees`, `fis`).
    #[serde(default = "default_key_tonic")]
    pub key_tonic: String,
    /// The key's mode.
    #[serde(default)]
    pub key_mode: KeyMode,
    /// The time signature, `n/d`.
    #[serde(default = "default_time")]
    pub time: String,
}

impl Default for MusicSettings {
    fn default() -> Self {
        Self {
            lilypond_version: default_lilypond_version(),
            language: default_language(),
            pitch_entry: PitchEntry::default(),
            key_tonic: default_key_tonic(),
            key_mode: KeyMode::default(),
            time: default_time(),
        }
    }
}

fn default_lilypond_version() -> String {
    OLDEST_SUPPORTED_LILYPOND.to_owned()
}

fn default_language() -> String {
    lilyparse::music::DEFAULT_LANGUAGE.to_owned()
}

fn default_key_tonic() -> String {
    "c".to_owned()
}

fn default_time() -> String {
    "4/4".to_owned()
}

/// How a music variable enters pitches.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum PitchEntry {
    /// `\relative <reference> { … }`.
    #[default]
    Relative,
    /// `\fixed <reference> { … }`.
    Fixed,
    /// Absolute pitches, `{ … }`.
    Absolute,
}

/// A `\key` mode LilyPond predefines.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
#[allow(missing_docs)]
pub enum KeyMode {
    #[default]
    Major,
    Minor,
    Ionian,
    Dorian,
    Phrygian,
    Lydian,
    Mixolydian,
    Aeolian,
    Locrian,
}

impl KeyMode {
    /// The `\key` command word, without its backslash.
    #[must_use]
    pub const fn command(self) -> &'static str {
        match self {
            Self::Major => "major",
            Self::Minor => "minor",
            Self::Ionian => "ionian",
            Self::Dorian => "dorian",
            Self::Phrygian => "phrygian",
            Self::Lydian => "lydian",
            Self::Mixolydian => "mixolydian",
            Self::Aeolian => "aeolian",
            Self::Locrian => "locrian",
        }
    }
}

/// How generated source is distributed over files.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum FileLayout {
    /// `music/global.ily`, one `music/<instrument>.ily` per instrument, entry files at the root
    /// and in `parts/`.
    #[default]
    PerInstrument,
    /// One `music.ily` holding every variable, entry files at the root and in `parts/`.
    SharedMusic,
    /// Everything in `score.ly`. Refused with parts or a study score, which need a second entry
    /// file reading the same music.
    SingleFile,
}

/// A house-style include every entry file reads after its `\language`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", tag = "kind", deny_unknown_fields)]
pub enum HouseStyle {
    /// Generate `style/house-style.ily` with commented `\paper` and `\layout` blocks to fill in.
    Generate,
    /// Include a file the user already has. A relative path is relative to the project root and
    /// is rewritten relative to each entry file.
    Include {
        /// The path, relative to the project root, or absolute.
        path: String,
    },
}

/// Which outputs the project builds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct TargetsSpec {
    /// `score.ly`, the conductor's score. The project's default target when enabled.
    #[serde(default = "ScoreTarget::full_score")]
    pub full_score: ScoreTarget,
    /// `study-score.ly`, the same score at a smaller staff size.
    #[serde(default = "ScoreTarget::study_score")]
    pub study_score: ScoreTarget,
    /// One `parts/<player>.ly` per player whose instrument has `part = true`.
    #[serde(default)]
    pub parts: PartsTarget,
}

impl Default for TargetsSpec {
    fn default() -> Self {
        Self {
            full_score: ScoreTarget::full_score(),
            study_score: ScoreTarget::study_score(),
            parts: PartsTarget::default(),
        }
    }
}

/// A score target: the full score or the study score.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ScoreTarget {
    /// Whether the entry file is generated at all.
    pub enabled: bool,
    /// Its paper.
    #[serde(default)]
    pub paper: Paper,
    /// Written (transposed) or sounding (concert) pitch.
    #[serde(default)]
    pub pitch: ScorePitch,
    /// Whether the `\score` also carries a `\midi` block.
    #[serde(default)]
    pub midi: bool,
    /// `set-global-staff-size`, in points. `None` keeps LilyPond's default (20).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staff_size: Option<u8>,
}

impl ScoreTarget {
    /// The full score's defaults: enabled, A4 portrait, transposed, with MIDI.
    #[must_use]
    pub fn full_score() -> Self {
        Self {
            enabled: true,
            paper: Paper::default(),
            pitch: ScorePitch::Transposed,
            midi: true,
            staff_size: None,
        }
    }

    /// The study score's defaults: disabled, A4 portrait, concert pitch, 14 pt, no MIDI.
    #[must_use]
    pub fn study_score() -> Self {
        Self {
            enabled: false,
            paper: Paper::default(),
            pitch: ScorePitch::Concert,
            midi: false,
            staff_size: Some(14),
        }
    }
}

/// Whether a score shows written or sounding pitch.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum ScorePitch {
    /// Every instrument at its written pitch, as its player reads it.
    #[default]
    Transposed,
    /// Every instrument at sounding pitch, except the octave-transposing ones, which by convention
    /// stay written.
    Concert,
}

/// Every extracted part.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct PartsTarget {
    /// Whether parts are generated at all.
    pub enabled: bool,
    /// Their paper.
    #[serde(default)]
    pub paper: Paper,
    /// `set-global-staff-size`, in points. `None` keeps LilyPond's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staff_size: Option<u8>,
    /// Whether consecutive empty bars print as one multi-measure rest (`skipBars = ##t`
    /// in the part's `\layout`, which is what `\compressMMRests` sets).
    #[serde(default = "yes")]
    pub compress_rests: bool,
}

impl Default for PartsTarget {
    fn default() -> Self {
        Self {
            enabled: true,
            paper: Paper::default(),
            staff_size: None,
            compress_rests: true,
        }
    }
}

const fn yes() -> bool {
    true
}

/// A paper size and orientation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Paper {
    /// A name from LilyPond's `paper-alist`: `a4`, `a3`, `letter`, `tabloid`, …
    #[serde(default = "default_paper_size")]
    pub size: String,
    /// Its orientation.
    #[serde(default)]
    pub orientation: Orientation,
}

impl Default for Paper {
    fn default() -> Self {
        Self {
            size: default_paper_size(),
            orientation: Orientation::Portrait,
        }
    }
}

fn default_paper_size() -> String {
    "a4".to_owned()
}

/// A page orientation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum Orientation {
    /// Taller than wide.
    #[default]
    Portrait,
    /// Wider than tall — written as LilyPond's `"<size>landscape"` name, which turns the page
    /// rather than rotating the printed output.
    Landscape,
}

/// One instrument of the ensemble: possibly several numbered players.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct InstrumentSpec {
    /// A stable id: lowercase ASCII letters, digits and single hyphens, starting with a letter.
    /// Names files, staves and — spelled in camel case, digits as words — variables.
    pub id: String,
    /// The catalogue entry this instrument started from, when it did. Informational only: the
    /// generator reads nothing but the fields below.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// `instrumentName`, and the part's `instrument` header.
    pub name: String,
    /// `shortInstrumentName`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub short_name: String,
    /// How many numbered players: `2` makes "Flute 1" and "Flute 2", each with a variable and a
    /// part of its own.
    #[serde(default = "one")]
    pub count: u8,
    /// How several players share the score.
    #[serde(default, skip_serializing_if = "is_default")]
    pub combine: Combine,
    /// A soloist or a section. Only a section may be divided.
    #[serde(default, skip_serializing_if = "is_default")]
    pub role: Role,
    /// `0`, or how many divisi staves (2–4) a section may split into. Each divisi staff has its
    /// own variable and is hidden by `\RemoveAllEmptyStaves` until it has music.
    #[serde(default, skip_serializing_if = "is_default")]
    pub divisi: u8,
    /// The instruments a player doubles on, by display name: named in the part's header.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub doubles: Vec<String>,
    /// The sounding pitch of a written `c'`, as a nederlands absolute pitch (`bes` for a B-flat
    /// clarinet, `f` for a horn in F, `c''` for a piccolo). `None` is a concert-pitch instrument.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transposition: Option<String>,
    /// The staff or staves the instrument is written on.
    #[serde(default)]
    pub staff: StaffSpec,
    /// The `\relative`/`\fixed` reference pitch, as a nederlands absolute pitch. `None` derives it
    /// from the (first) clef.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    /// `midiInstrument`, a General MIDI name LilyPond knows (`"flute"`, `"french horn"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midi_instrument: Option<String>,
    /// Whether each player gets an extracted part.
    #[serde(default = "yes")]
    pub part: bool,
}

const fn one() -> u8 {
    1
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// How several players of one instrument share the score.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum Combine {
    /// One staff per player.
    #[default]
    Separate,
    /// Two players on one staff, merged by `\partCombine`, which prints "a2", "Solo" and
    /// divided stems itself. Exactly two players.
    PartCombine,
}

/// Whether an instrument is a soloist or a section.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum Role {
    /// One player per staff.
    #[default]
    Solo,
    /// A section, which may be divided.
    Section,
}

/// The staff or staves an instrument is written on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", tag = "type", deny_unknown_fields)]
pub enum StaffSpec {
    /// One ordinary staff.
    Single {
        /// The clef, spelled as `\clef` takes it.
        #[serde(default = "treble")]
        clef: String,
    },
    /// A keyboard or harp: two staves in a `PianoStaff`, or three, the third (a pedal staff)
    /// beside it.
    Grand {
        /// One clef per staff, top first.
        staves: Vec<String>,
    },
    /// A `DrumStaff` entered in `\drummode`.
    Percussion {
        /// `5` for a drum kit, `1` for a single untuned instrument.
        #[serde(default = "five")]
        lines: u8,
    },
    /// A fretted instrument: a `TabStaff`, under an ordinary staff when `notation` is set.
    Tablature {
        /// The notation staff's clef.
        #[serde(default = "treble_8")]
        clef: String,
        /// A predefined LilyPond string tuning, without its `-tuning` suffix: `guitar`, `bass`,
        /// `ukulele`, …
        #[serde(default = "guitar")]
        tuning: String,
        /// Whether a notation staff is shown above the tablature.
        #[serde(default = "yes")]
        notation: bool,
    },
    /// A voice: a staff with a named `Voice` and, optionally, `Lyrics` set to it.
    Vocal {
        /// The clef.
        #[serde(default = "treble")]
        clef: String,
        /// Whether a `\lyricmode` variable and a `Lyrics` context are generated.
        #[serde(default = "yes")]
        lyrics: bool,
    },
}

impl Default for StaffSpec {
    fn default() -> Self {
        Self::Single { clef: treble() }
    }
}

fn treble() -> String {
    "treble".to_owned()
}

fn treble_8() -> String {
    "treble_8".to_owned()
}

fn guitar() -> String {
    "guitar".to_owned()
}

const fn five() -> u8 {
    5
}

/// A staff group: a bracket, a brace, a choir bracket, a square or no delimiter at all.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct GroupSpec {
    /// A stable id, in the same alphabet as an instrument's and never equal to one.
    pub id: String,
    /// The delimiter.
    #[serde(default)]
    pub kind: GroupKind,
    /// `instrumentName` for the group, when it has one ("Strings").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Instrument and group ids, in score order.
    pub members: Vec<String>,
}

/// A staff group's delimiter, and the LilyPond context that draws it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum GroupKind {
    /// `StaffGroup`: a bracket, bar lines connected.
    #[default]
    Bracket,
    /// `GrandStaff`: a brace, bar lines connected.
    Brace,
    /// `ChoirStaff`: a bracket, bar lines not connected.
    Choir,
    /// `StaffGroup` with `SystemStartSquare`.
    Square,
    /// Simultaneous music with no delimiter: only an ordering.
    None,
}

/// Why a specification file cannot be read.
#[derive(Debug, thiserror::Error)]
pub enum SpecReadError {
    /// The text is not TOML or JSON of the right shape.
    #[error("not an instrumentation specification: {reason}")]
    Malformed {
        /// The parser's message, which names the key and position.
        reason: String,
    },
    /// The file declares a format this build does not read.
    #[error(
        "instrumentation specification version {found} is newer than this LilyForge reads \
         (version {ENSEMBLE_SPEC_VERSION}); update LilyForge, or rewrite the file for version \
         {ENSEMBLE_SPEC_VERSION}"
    )]
    NewerVersion {
        /// The declared version.
        found: u32,
    },
    /// The file declares no version, or version `0`.
    #[error(
        "an instrumentation specification must declare `spec-version = {ENSEMBLE_SPEC_VERSION}`"
    )]
    MissingVersion,
}

impl EnsembleSpec {
    /// Read a specification from TOML text.
    ///
    /// # Errors
    ///
    /// [`SpecReadError`] when the text is not a specification this build reads.
    pub fn from_toml(text: &str) -> Result<Self, SpecReadError> {
        let value: toml::Value =
            toml::from_str(text).map_err(|error| SpecReadError::Malformed {
                reason: error.to_string(),
            })?;
        check_version(value.get("spec-version").and_then(toml::Value::as_integer))?;
        toml::from_str(text).map_err(|error| SpecReadError::Malformed {
            reason: error.to_string(),
        })
    }

    /// Read a specification from JSON text.
    ///
    /// # Errors
    ///
    /// [`SpecReadError`] when the text is not a specification this build reads.
    pub fn from_json(text: &str) -> Result<Self, SpecReadError> {
        let value: serde_json::Value =
            serde_json::from_str(text).map_err(|error| SpecReadError::Malformed {
                reason: error.to_string(),
            })?;
        check_version(
            value
                .get("spec-version")
                .and_then(serde_json::Value::as_i64),
        )?;
        serde_json::from_value(value).map_err(|error| SpecReadError::Malformed {
            reason: error.to_string(),
        })
    }

    /// This specification as TOML, in the key order of the model.
    ///
    /// # Errors
    ///
    /// Never in practice: every field is representable in TOML. A serialiser failure is reported
    /// rather than unwrapped.
    pub fn to_toml(&self) -> Result<String, SpecReadError> {
        toml::to_string(self).map_err(|error| SpecReadError::Malformed {
            reason: error.to_string(),
        })
    }
}

fn check_version(declared: Option<i64>) -> Result<(), SpecReadError> {
    match declared {
        None | Some(i64::MIN..=0) => Err(SpecReadError::MissingVersion),
        Some(version) if version > i64::from(ENSEMBLE_SPEC_VERSION) => {
            Err(SpecReadError::NewerVersion {
                found: u32::try_from(version).unwrap_or(u32::MAX),
            })
        }
        Some(_) => Ok(()),
    }
}
