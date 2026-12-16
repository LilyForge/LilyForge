// SPDX-License-Identifier: MIT OR Apache-2.0

//! Checking a specification, and resolving it into what the generator walks.
//!
//! Every problem carries a stable `code`, the kebab-case `path` of the field it is about
//! (`instruments[2].transposition`) and a message a person can act on. Errors refuse generation;
//! warnings accompany a generated project. A specification is resolved in one pass that both
//! reports problems and — when there are no errors — returns the [`Resolved`] form, so the two
//! can never disagree about what a specification means.
//!
//! # The score order
//!
//! Groups name their members; `order` names the top level. An empty `order` means declaration
//! order: instruments outside every group appear where they are declared, and each outermost
//! group appears where its first instrument (depth-first) is declared. Every instrument and group
//! appears in the tree exactly once, or the specification is refused.

use std::collections::{BTreeMap, BTreeSet};

use lilyparse::builtins::{BuiltinDb, BuiltinDbVersion};
use lilyparse::music::transpose::{spelling_for, Interval};
use lilyparse::music::{Pitch, Rational};
use serde::{Deserialize, Serialize};

use super::catalog::{CLEFS, MIDI_INSTRUMENTS, PAPER_SIZES, TUNINGS};
use super::names::{camel, capitalised, is_valid_id, MAX_ID_LEN};
use super::spec::{
    Combine, EnsembleSpec, FileLayout, GroupKind, HouseStyle, InstrumentSpec, Paper, Role,
    StaffSpec, ENSEMBLE_SPEC_VERSION, OLDEST_SUPPORTED_LILYPOND,
};

/// Most instruments a specification may declare.
pub const MAX_INSTRUMENTS: usize = 64;
/// Most numbered players of one instrument.
pub const MAX_COUNT: u8 = 8;
/// Deepest group nesting.
pub const MAX_GROUP_DEPTH: usize = 4;
/// MIDI channels left for pitched instruments once the drum channel is taken.
pub const MIDI_MELODIC_CHANNELS: usize = 15;
/// Longest display text (a name, a title).
pub const MAX_TEXT_LEN: usize = 200;

/// How serious a problem is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum Severity {
    /// Generation is refused.
    Error,
    /// Generation proceeds; the project is still worth a look.
    Warning,
}

/// One thing wrong with, or worth knowing about, a specification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub struct SpecProblem {
    /// Error or warning.
    pub severity: Severity,
    /// A stable identifier, `spec.<area>.<condition>`.
    pub code: String,
    /// The field it concerns, spelled as the specification spells it.
    pub path: String,
    /// What is wrong, and what would fix it.
    pub message: String,
}

impl std::fmt::Display for SpecProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} [{}]: {}", self.path, self.code, self.message)
    }
}

/// A node of the resolved score tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScoreNode {
    /// An instrument, by index into [`EnsembleSpec::instruments`].
    Instrument(usize),
    /// A group, by index into [`EnsembleSpec::groups`], with its resolved members.
    Group(usize, Vec<ScoreNode>),
}

/// One numbered player of an instrument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Player {
    /// `flute-1`, or the instrument id when it has one player. Names the part file and staff.
    pub id: String,
    /// `fluteOne`, the stem of every variable this player owns.
    pub stem: String,
    /// `Flute 1`, or the instrument's name when it has one player.
    pub name: String,
    /// `Fl. 1`, or the instrument's short name when it has one player.
    pub short_name: String,
}

/// An instrument, with everything the generator derives from its specification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedInstrument {
    /// Its index in [`EnsembleSpec::instruments`].
    pub index: usize,
    /// `clarinetBb`: the instrument id's own identifier stem.
    pub stem: String,
    /// Its players, in order.
    pub players: Vec<Player>,
    /// The sounding pitch of a written `c'`, when it transposes.
    pub transposition: Option<Pitch>,
    /// Whether the transposition is a whole number of octaves, which a concert score keeps.
    pub octave_transposition: bool,
    /// Where `\relative`/`\fixed` starts, one per staff (a grand staff has one per clef).
    pub references: Vec<Pitch>,
}

/// A specification with no errors, resolved.
#[derive(Debug)]
pub struct Resolved<'spec> {
    /// The specification.
    pub spec: &'spec EnsembleSpec,
    /// The builtin database whose pitch names spell the output.
    pub db: &'static BuiltinDb,
    /// The score tree, top level first.
    pub tree: Vec<ScoreNode>,
    /// Every instrument, in declaration order.
    pub instruments: Vec<ResolvedInstrument>,
    /// The concert key's tonic.
    pub key_tonic: Pitch,
    /// The time signature, numerator and denominator.
    pub time: (u32, u32),
    /// The warnings the specification carries.
    pub warnings: Vec<SpecProblem>,
}

impl Resolved<'_> {
    /// The pitch spelled in the output language, with LilyPond's absolute octave marks.
    #[must_use]
    pub fn spell(&self, pitch: Pitch) -> String {
        let table = self.db.pitch_names(&self.spec.music.language);
        let word = table
            .and_then(|table| spelling_for(table, pitch))
            .unwrap_or("c");
        let marks = pitch.octave + 1;
        let mut out = word.to_owned();
        if marks > 0 {
            out.push_str(&"'".repeat(usize::try_from(marks).unwrap_or(0)));
        } else {
            out.push_str(&",".repeat(usize::try_from(-marks).unwrap_or(0)));
        }
        out
    }
}

/// Check `spec`, resolving it when it has no errors.
///
/// # Errors
///
/// Every problem found — warnings included — when at least one is an error.
pub fn resolve(spec: &EnsembleSpec) -> Result<Resolved<'_>, Vec<SpecProblem>> {
    let mut checker = Checker::default();
    let db = checker.settings(spec);
    let instruments = checker.instruments(spec, db);
    checker.groups_and_order(spec);
    checker.targets(spec);
    checker.house_style(spec);

    let tree = checker.tree(spec);
    if checker
        .problems
        .iter()
        .any(|p| p.severity == Severity::Error)
    {
        return Err(checker.problems);
    }
    let (Some(db), Some(key_tonic), Some(time), Some(tree)) =
        (db, checker.key_tonic, checker.time, tree)
    else {
        return Err(checker.problems);
    };
    Ok(Resolved {
        spec,
        db,
        tree,
        instruments,
        key_tonic,
        time,
        warnings: checker.problems,
    })
}

/// Every problem `spec` has, errors and warnings, without generating anything.
#[must_use]
pub fn validate(spec: &EnsembleSpec) -> Vec<SpecProblem> {
    match resolve(spec) {
        Ok(resolved) => resolved.warnings,
        Err(problems) => problems,
    }
}

#[derive(Default)]
struct Checker {
    problems: Vec<SpecProblem>,
    key_tonic: Option<Pitch>,
    time: Option<(u32, u32)>,
    /// `id → (is_group, index)`.
    ids: BTreeMap<String, (bool, usize)>,
    /// `id → the group that lists it`.
    parents: BTreeMap<String, usize>,
}

impl Checker {
    fn error(&mut self, code: &str, path: impl Into<String>, message: impl Into<String>) {
        self.push(Severity::Error, code, path, message);
    }

    fn warning(&mut self, code: &str, path: impl Into<String>, message: impl Into<String>) {
        self.push(Severity::Warning, code, path, message);
    }

    fn push(
        &mut self,
        severity: Severity,
        code: &str,
        path: impl Into<String>,
        message: impl Into<String>,
    ) {
        self.problems.push(SpecProblem {
            severity,
            code: code.to_owned(),
            path: path.into(),
            message: message.into(),
        });
    }

    fn text(&mut self, path: &str, value: &str, required: bool) {
        if required && value.trim().is_empty() {
            self.error("spec.text.empty", path, "must not be empty");
        }
        if value.chars().count() > MAX_TEXT_LEN {
            self.error(
                "spec.text.too-long",
                path,
                format!("is longer than {MAX_TEXT_LEN} characters"),
            );
        }
        if value.chars().any(char::is_control) {
            self.error(
                "spec.text.control",
                path,
                "must be one line with no control characters",
            );
        }
    }

    fn settings(&mut self, spec: &EnsembleSpec) -> Option<&'static BuiltinDb> {
        if spec.spec_version != ENSEMBLE_SPEC_VERSION {
            self.error(
                "spec.version.unsupported",
                "spec-version",
                format!("this build reads version {ENSEMBLE_SPEC_VERSION}"),
            );
        }
        let project = &spec.project;
        self.text("project.name", &project.name, false);
        self.text("project.title", &project.title, false);
        self.text("project.subtitle", &project.subtitle, false);
        self.text("project.composer", &project.composer, false);
        if project.name.contains(['/', '\\']) {
            self.error(
                "spec.text.path-separator",
                "project.name",
                "a project name must not contain a path separator",
            );
        }

        let music = &spec.music;
        let oldest = BuiltinDbVersion::parse(OLDEST_SUPPORTED_LILYPOND);
        let db = match BuiltinDbVersion::parse(&music.lilypond_version) {
            Some(version) if oldest.is_some_and(|oldest| version < oldest) => {
                self.error(
                    "spec.lilypond.too-old",
                    "music.lilypond-version",
                    format!(
                        "generated source is verified from LilyPond {OLDEST_SUPPORTED_LILYPOND} \
                         on; `{}` is older",
                        music.lilypond_version
                    ),
                );
                None
            }
            Some(version) => BuiltinDb::for_version(version),
            None => {
                self.error(
                    "spec.lilypond.invalid",
                    "music.lilypond-version",
                    format!(
                        "`{}` is not a LilyPond release such as `2.24.0`",
                        music.lilypond_version
                    ),
                );
                None
            }
        };

        if let Some(db) = db {
            if db.pitch_names(&music.language).is_none() {
                let languages = db.pitch_languages().join(", ");
                self.error(
                    "spec.language.unknown",
                    "music.language",
                    format!(
                        "LilyPond {} has no note-name language `{}`; it has {languages}",
                        db.version(),
                        music.language
                    ),
                );
            }
            self.key_tonic = self.pitch(db, "music.key-tonic", &music.key_tonic);
        }

        self.time = parse_time(&music.time);
        if self.time.is_none() {
            self.error(
                "spec.time.invalid",
                "music.time",
                format!(
                    "`{}` is not a time signature: expected `n/d`, `n` from 1 to 64 and `d` a \
                     power of two up to 64",
                    music.time
                ),
            );
        }
        db
    }

    fn pitch(&mut self, db: &BuiltinDb, path: &str, text: &str) -> Option<Pitch> {
        let parsed = parse_pitch(db, text);
        if parsed.is_none() {
            self.error(
                "spec.pitch.invalid",
                path,
                format!(
                    "`{text}` is not a pitch: write it as LilyPond's default (nederlands) \
                     language writes an absolute pitch, e.g. `bes`, `f`, `c''`, `ees,`"
                ),
            );
        }
        parsed
    }

    fn instruments(
        &mut self,
        spec: &EnsembleSpec,
        db: Option<&'static BuiltinDb>,
    ) -> Vec<ResolvedInstrument> {
        if spec.instruments.is_empty() {
            self.error(
                "spec.instruments.empty",
                "instruments",
                "a specification needs at least one instrument",
            );
        }
        if spec.instruments.len() > MAX_INSTRUMENTS {
            self.error(
                "spec.instruments.too-many",
                "instruments",
                format!("at most {MAX_INSTRUMENTS} instruments are supported"),
            );
        }
        let mut resolved = Vec::new();
        let mut identifiers: BTreeMap<String, String> = BTreeMap::new();
        let mut player_ids: BTreeMap<String, String> = BTreeMap::new();
        for (index, instrument) in spec.instruments.iter().enumerate() {
            let path = format!("instruments[{index}]");
            self.id(&format!("{path}.id"), &instrument.id, false, index);
            if let Some(item) = self.instrument(db, &path, index, instrument) {
                for (identifier, owner) in identifiers_of(&item, instrument) {
                    if let Some(previous) = identifiers.insert(identifier.clone(), owner.clone()) {
                        self.error(
                            "spec.names.collision",
                            format!("{path}.id"),
                            format!(
                                "the variable `{identifier}` would be defined for both \
                                 `{previous}` and `{owner}`; rename one of them"
                            ),
                        );
                    }
                }
                for player in &item.players {
                    if let Some(previous) =
                        player_ids.insert(player.id.clone(), instrument.id.clone())
                    {
                        if previous != instrument.id {
                            self.error(
                                "spec.names.collision",
                                format!("{path}.id"),
                                format!(
                                    "the player `{}` of `{}` has the same file name as a player \
                                     of `{previous}`; rename one of them",
                                    player.id, instrument.id
                                ),
                            );
                        }
                    }
                }
                resolved.push(item);
            }
        }
        resolved
    }

    fn id(&mut self, path: &str, id: &str, is_group: bool, index: usize) {
        if !is_valid_id(id) {
            self.error(
                "spec.id.invalid",
                path,
                format!(
                    "`{id}` is not an id: use lowercase letters, digits and single hyphens, \
                     starting with a letter, at most {MAX_ID_LEN} characters"
                ),
            );
            return;
        }
        if camel(id).is_none() {
            self.error(
                "spec.id.invalid",
                path,
                format!("`{id}` contains a number above 99"),
            );
            return;
        }
        if self.ids.insert(id.to_owned(), (is_group, index)).is_some() {
            self.error(
                "spec.id.duplicate",
                path,
                format!("`{id}` is already the id of another instrument or group"),
            );
        }
    }

    fn clef(&mut self, path: &str, clef: &str) {
        if !CLEFS.iter().any(|(name, _)| *name == clef) {
            let known: Vec<&str> = CLEFS.iter().map(|(name, _)| *name).collect();
            self.error(
                "spec.clef.unknown",
                path,
                format!(
                    "`{clef}` is not a clef this generator writes; use one of {}",
                    known.join(", ")
                ),
            );
        }
    }

    #[allow(clippy::too_many_lines)]
    fn instrument(
        &mut self,
        db: Option<&'static BuiltinDb>,
        path: &str,
        index: usize,
        instrument: &InstrumentSpec,
    ) -> Option<ResolvedInstrument> {
        self.text(&format!("{path}.name"), &instrument.name, true);
        self.text(&format!("{path}.short-name"), &instrument.short_name, false);
        for (position, double) in instrument.doubles.iter().enumerate() {
            self.text(&format!("{path}.doubles[{position}]"), double, true);
        }

        if !(1..=MAX_COUNT).contains(&instrument.count) {
            self.error(
                "spec.count.range",
                format!("{path}.count"),
                format!("an instrument has from 1 to {MAX_COUNT} players"),
            );
        }
        let single_staff = matches!(instrument.staff, StaffSpec::Single { .. });
        if instrument.combine == Combine::PartCombine {
            if instrument.count != 2 {
                self.error(
                    "spec.combine.count",
                    format!("{path}.combine"),
                    "`part-combine` merges exactly two players; set `count = 2` or `combine = \
                     \"separate\"`",
                );
            }
            if !single_staff {
                self.error(
                    "spec.combine.staff",
                    format!("{path}.combine"),
                    "`part-combine` needs a single ordinary staff",
                );
            }
        }
        if instrument.divisi != 0 {
            if !(2..=4).contains(&instrument.divisi) {
                self.error(
                    "spec.divisi.range",
                    format!("{path}.divisi"),
                    "divisi is 0, or from 2 to 4 staves",
                );
            }
            if instrument.role != Role::Section {
                self.error(
                    "spec.divisi.solo",
                    format!("{path}.divisi"),
                    "only a section can be divided; set `role = \"section\"`",
                );
            }
            if !single_staff || instrument.count != 1 {
                self.error(
                    "spec.divisi.staff",
                    format!("{path}.divisi"),
                    "divisi needs one player on a single ordinary staff",
                );
            }
        }

        let clefs: Vec<&str> = match &instrument.staff {
            StaffSpec::Single { clef }
            | StaffSpec::Tablature { clef, .. }
            | StaffSpec::Vocal { clef, .. } => vec![clef.as_str()],
            StaffSpec::Grand { staves } => {
                if !(2..=3).contains(&staves.len()) {
                    self.error(
                        "spec.staff.grand-count",
                        format!("{path}.staff.staves"),
                        "a grand staff has two staves, or three with a pedal staff",
                    );
                }
                staves.iter().map(String::as_str).collect()
            }
            StaffSpec::Percussion { lines } => {
                if !matches!(lines, 1 | 5) {
                    self.error(
                        "spec.staff.percussion-lines",
                        format!("{path}.staff.lines"),
                        "a percussion staff has 5 lines, or 1 for a single instrument",
                    );
                }
                Vec::new()
            }
        };
        for (position, clef) in clefs.iter().enumerate() {
            let clef_path = if matches!(instrument.staff, StaffSpec::Grand { .. }) {
                format!("{path}.staff.staves[{position}]")
            } else {
                format!("{path}.staff.clef")
            };
            self.clef(&clef_path, clef);
        }
        if let StaffSpec::Tablature { tuning, .. } = &instrument.staff {
            if !TUNINGS.contains(&tuning.as_str()) {
                self.error(
                    "spec.staff.tuning",
                    format!("{path}.staff.tuning"),
                    format!(
                        "`{tuning}` is not a predefined LilyPond string tuning; use one of {}",
                        TUNINGS.join(", ")
                    ),
                );
            }
        }
        let percussion = matches!(instrument.staff, StaffSpec::Percussion { .. });
        if let Some(midi) = &instrument.midi_instrument {
            if percussion {
                self.warning(
                    "spec.midi.percussion",
                    format!("{path}.midi-instrument"),
                    "a percussion staff plays on the MIDI drum channel; `midi-instrument` is not \
                     written",
                );
            } else if !MIDI_INSTRUMENTS.contains(&midi.as_str()) {
                self.error(
                    "spec.midi.unknown",
                    format!("{path}.midi-instrument"),
                    format!("`{midi}` is not a MIDI instrument name LilyPond knows"),
                );
            }
        }
        if percussion && (instrument.transposition.is_some() || instrument.reference.is_some()) {
            self.warning(
                "spec.pitch.percussion",
                format!("{path}.staff"),
                "a percussion staff has no pitches; `transposition` and `reference` are ignored",
            );
        }

        let db = db?;
        let transposition = match (&instrument.transposition, percussion) {
            (Some(text), false) => Some(self.pitch(db, &format!("{path}.transposition"), text)?),
            _ => None,
        };
        let mut references = Vec::new();
        if !percussion {
            if let Some(text) = &instrument.reference {
                let reference = self.pitch(db, &format!("{path}.reference"), text)?;
                references = vec![reference; clefs.len().max(1)];
            } else {
                for clef in &clefs {
                    let default = CLEFS
                        .iter()
                        .find(|(name, _)| name == clef)
                        .map_or("c'", |(_, pitch)| pitch);
                    references.push(parse_pitch(db, default)?);
                }
            }
        }
        let octave_transposition = transposition.is_some_and(|pitch| {
            let interval = Interval::between(middle_c(), pitch);
            interval.steps.rem_euclid(7) == 0
                && interval.semitones == Rational::from_integer(12 * i64::from(interval.steps / 7))
        });

        let stem = camel(&instrument.id)?;
        let players = players(instrument, &stem)?;
        Some(ResolvedInstrument {
            index,
            stem,
            players,
            transposition,
            octave_transposition,
            references,
        })
    }

    fn groups_and_order(&mut self, spec: &EnsembleSpec) {
        for (index, group) in spec.groups.iter().enumerate() {
            let path = format!("groups[{index}]");
            self.id(&format!("{path}.id"), &group.id, true, index);
            self.text(&format!("{path}.name"), &group.name, false);
            if group.members.is_empty() {
                self.error(
                    "spec.group.empty",
                    format!("{path}.members"),
                    "a group needs at least one member",
                );
            }
        }
        for (index, group) in spec.groups.iter().enumerate() {
            for (position, member) in group.members.iter().enumerate() {
                let path = format!("groups[{index}].members[{position}]");
                if !self.ids.contains_key(member) {
                    self.error(
                        "spec.group.member-unknown",
                        path,
                        format!("no instrument or group has the id `{member}`"),
                    );
                } else if *member == group.id {
                    self.error("spec.group.cycle", path, "a group cannot contain itself");
                } else if let Some(previous) = self.parents.insert(member.clone(), index) {
                    let previous = spec.groups[previous].id.clone();
                    self.error(
                        "spec.group.member-repeated",
                        path,
                        format!("`{member}` is already a member of `{previous}`"),
                    );
                }
            }
        }
        let mut seen = BTreeSet::new();
        for (position, id) in spec.order.iter().enumerate() {
            let path = format!("order[{position}]");
            if !self.ids.contains_key(id) {
                self.error(
                    "spec.order.unknown",
                    path,
                    format!("no instrument or group has the id `{id}`"),
                );
            } else if let Some(parent) = self.parents.get(id) {
                let parent = spec.groups[*parent].id.clone();
                self.error(
                    "spec.order.nested",
                    path,
                    format!("`{id}` is a member of `{parent}`, which places it"),
                );
            } else if !seen.insert(id.clone()) {
                self.error(
                    "spec.order.repeated",
                    path,
                    format!("`{id}` is listed twice"),
                );
            }
        }
        if !spec.order.is_empty() {
            let missing: Vec<String> = self
                .ids
                .keys()
                .filter(|id| !self.parents.contains_key(*id) && !seen.contains(*id))
                .cloned()
                .collect();
            if !missing.is_empty() {
                self.error(
                    "spec.order.incomplete",
                    "order",
                    format!(
                        "`order` does not place {}; list every instrument and group that is not \
                         a member of a group",
                        missing.join(", ")
                    ),
                );
            }
        }
    }

    fn targets(&mut self, spec: &EnsembleSpec) {
        let targets = &spec.targets;
        if !targets.full_score.enabled && !targets.study_score.enabled && !targets.parts.enabled {
            self.error(
                "spec.targets.none",
                "targets",
                "enable at least one of the full score, the study score and the parts",
            );
        }
        if spec.layout == FileLayout::SingleFile
            && (targets.parts.enabled || targets.study_score.enabled || !targets.full_score.enabled)
        {
            self.error(
                "spec.layout.single-file",
                "layout",
                "a single file holds the full score only; parts and a study score need their own \
                 entry files reading shared music — choose `per-instrument` or `shared-music`",
            );
        }
        if targets.parts.enabled && spec.instruments.iter().all(|instrument| !instrument.part) {
            self.warning(
                "spec.parts.none-selected",
                "targets.parts",
                "parts are enabled but no instrument has `part = true`, so none is generated",
            );
        }
        self.midi_channels(spec);
        self.paper("targets.full-score.paper", &targets.full_score.paper);
        self.paper("targets.study-score.paper", &targets.study_score.paper);
        self.paper("targets.parts.paper", &targets.parts.paper);
        for (path, size) in [
            (
                "targets.full-score.staff-size",
                targets.full_score.staff_size,
            ),
            (
                "targets.study-score.staff-size",
                targets.study_score.staff_size,
            ),
            ("targets.parts.staff-size", targets.parts.staff_size),
        ] {
            if size.is_some_and(|size| !(8..=40).contains(&size)) {
                self.error(
                    "spec.staff-size.range",
                    path,
                    "a staff size is from 8 to 40 points",
                );
            }
        }
    }

    fn midi_channels(&mut self, spec: &EnsembleSpec) {
        let midi = spec.targets.full_score.midi || spec.targets.study_score.midi;
        let names: BTreeSet<&str> = spec
            .instruments
            .iter()
            .filter(|instrument| !matches!(instrument.staff, StaffSpec::Percussion { .. }))
            .map(|instrument| {
                instrument
                    .midi_instrument
                    .as_deref()
                    .unwrap_or("acoustic grand")
            })
            .collect();
        if midi && names.len() > MIDI_MELODIC_CHANNELS {
            self.warning(
                "spec.midi.channels",
                "instruments",
                format!(
                    "{} different MIDI instruments share {MIDI_MELODIC_CHANNELS} channels; \
                     LilyPond reuses channels, so some instruments will play with another's sound",
                    names.len()
                ),
            );
        }
    }

    fn paper(&mut self, path: &str, paper: &Paper) {
        if !PAPER_SIZES.contains(&paper.size.as_str()) {
            self.error(
                "spec.paper.unknown",
                format!("{path}.size"),
                format!(
                    "`{}` is not a LilyPond paper size such as `a4` or `letter`",
                    paper.size
                ),
            );
        }
    }

    fn house_style(&mut self, spec: &EnsembleSpec) {
        if let Some(HouseStyle::Include { path }) = &spec.house_style {
            if path.trim().is_empty()
                || path.contains(['"', '\\'])
                || path.chars().any(char::is_control)
            {
                self.error(
                    "spec.house-style.path",
                    "house-style.path",
                    "the include path must be non-empty, use `/` and contain no quote",
                );
            } else if path.starts_with('/') || path.get(1..3) == Some(":/") {
                self.warning(
                    "spec.house-style.absolute",
                    "house-style.path",
                    "an absolute include path only works on this machine",
                );
            }
        }
    }

    fn tree(&mut self, spec: &EnsembleSpec) -> Option<Vec<ScoreNode>> {
        if self.problems.iter().any(|p| {
            p.severity == Severity::Error
                && (p.code.starts_with("spec.group")
                    || p.code.starts_with("spec.order")
                    || p.code.starts_with("spec.id"))
        }) {
            return None;
        }
        let top: Vec<String> = if spec.order.is_empty() {
            let mut top = Vec::new();
            for instrument in &spec.instruments {
                let mut root = instrument.id.clone();
                let mut steps = 0;
                while let Some(parent) = self.parents.get(&root) {
                    root.clone_from(&spec.groups[*parent].id);
                    steps += 1;
                    if steps > spec.groups.len() {
                        self.error(
                            "spec.group.cycle",
                            format!("groups[{parent}]"),
                            format!("`{root}` contains itself through its members"),
                        );
                        return None;
                    }
                }
                if !top.contains(&root) {
                    top.push(root);
                }
            }
            for group in &spec.groups {
                if !self.parents.contains_key(&group.id) && !top.contains(&group.id) {
                    top.push(group.id.clone());
                }
            }
            top
        } else {
            spec.order.clone()
        };
        let mut placed = BTreeSet::new();
        let mut tree = Vec::new();
        for id in &top {
            tree.push(self.node(spec, id, 1, &mut placed)?);
        }
        Some(tree)
    }

    fn node(
        &mut self,
        spec: &EnsembleSpec,
        id: &str,
        depth: usize,
        placed: &mut BTreeSet<String>,
    ) -> Option<ScoreNode> {
        let (is_group, index) = *self.ids.get(id)?;
        if !placed.insert(id.to_owned()) {
            self.error(
                "spec.group.cycle",
                format!("groups[{index}]"),
                format!("`{id}` contains itself through its members"),
            );
            return None;
        }
        if !is_group {
            return Some(ScoreNode::Instrument(index));
        }
        if depth > MAX_GROUP_DEPTH {
            self.error(
                "spec.group.depth",
                format!("groups[{index}]"),
                format!("groups nest at most {MAX_GROUP_DEPTH} deep"),
            );
            return None;
        }
        let group = &spec.groups[index];
        if group.kind == GroupKind::Brace
            && group
                .members
                .iter()
                .any(|member| self.ids.get(member).is_some_and(|(is_group, _)| *is_group))
        {
            self.warning(
                "spec.group.brace-nested",
                format!("groups[{index}].kind"),
                "a brace around groups draws a brace around their brackets; check the result",
            );
        }
        let mut children = Vec::new();
        for member in &group.members {
            children.push(self.node(spec, member, depth + 1, placed)?);
        }
        Some(ScoreNode::Group(index, children))
    }
}

/// Every variable identifier `instrument` defines, with a label for collision messages.
fn identifiers_of(
    resolved: &ResolvedInstrument,
    instrument: &InstrumentSpec,
) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> =
        super::generate::instrument_variables(instrument, &resolved.stem)
            .into_iter()
            .map(|identifier| (identifier, instrument.id.clone()))
            .collect();
    for player in &resolved.players {
        for identifier in super::generate::variables_of(player, instrument) {
            out.push((identifier, instrument.id.clone()));
        }
    }
    out
}

fn players(instrument: &InstrumentSpec, stem: &str) -> Option<Vec<Player>> {
    if instrument.count <= 1 {
        return Some(vec![Player {
            id: instrument.id.clone(),
            stem: stem.to_owned(),
            name: instrument.name.clone(),
            short_name: instrument.short_name.clone(),
        }]);
    }
    (1..=u32::from(instrument.count))
        .map(|number| {
            Some(Player {
                id: format!("{}-{number}", instrument.id),
                stem: format!("{stem}{}", capitalised(&super::names::number_word(number)?)),
                name: format!("{} {number}", instrument.name),
                short_name: if instrument.short_name.is_empty() {
                    String::new()
                } else {
                    format!("{} {number}", instrument.short_name)
                },
            })
        })
        .collect()
}

fn middle_c() -> Pitch {
    Pitch {
        octave: 0,
        notename: 0,
        alteration: Rational::from_integer(0),
    }
}

/// Parse a nederlands absolute pitch: a note name and `'`/`,` octave marks.
#[must_use]
pub fn parse_pitch(db: &BuiltinDb, text: &str) -> Option<Pitch> {
    let table = db.pitch_names(lilyparse::music::DEFAULT_LANGUAGE)?;
    let word_len = text.trim_end_matches(['\'', ',']).len();
    let (word, marks) = text.split_at(word_len);
    let up = i32::try_from(marks.matches('\'').count()).ok()?;
    let down = i32::try_from(marks.matches(',').count()).ok()?;
    if up > 0 && down > 0 {
        return None;
    }
    let base = table.get(word)?;
    if !matches!(*base.alteration.denom(), 1 | 2) {
        return None;
    }
    Some(Pitch {
        octave: base.octave + up - down,
        ..*base
    })
}

fn parse_time(text: &str) -> Option<(u32, u32)> {
    let (numerator, denominator) = text.trim().split_once('/')?;
    let numerator: u32 = numerator.trim().parse().ok()?;
    let denominator: u32 = denominator.trim().parse().ok()?;
    ((1..=64).contains(&numerator) && denominator.is_power_of_two() && denominator <= 64)
        .then_some((numerator, denominator))
}
