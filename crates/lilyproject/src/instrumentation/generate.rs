// SPDX-License-Identifier: MIT OR Apache-2.0

//! Turning a resolved specification into files.
//!
//! The output is meant to be read and edited by a person for years, so it follows a small number
//! of fixed rules rather than being clever (`docs/PROJECT-GENERATION.md` §4 states them with the
//! review criteria the golden fixtures are held to):
//!
//! - every music variable holds **written** pitch and starts with `\clef` (except on a
//!   tablature, whose `TabStaff` would print it) and `\global`, or `\transpose <t> c' \global`
//!   for a transposing instrument, so the key is written correctly without being repeated;
//! - `\transposition` belongs to the **staff** that shows written pitch, never to the variable:
//!   `\transpose` does not change `\transposition`, so a concert-pitch score reading a variable
//!   that carried one would sound transposed twice (observed in LilyPond 2.24.4's MIDI output);
//! - every entry file includes only what it reads, with paths relative to itself, so it compiles
//!   with a bare `lilypond` as well as with LilyForge;
//! - nothing is emitted that says nothing — no empty `\with`, no empty header field.

use lilyparse::music::Pitch;
use lilytool::{LilyPondVersion, VersionRequirement};
use serde::{Deserialize, Serialize};

use super::names::divisi_letter;
use super::spec::{
    Combine, EnsembleSpec, FileLayout, GroupKind, HouseStyle, InstrumentSpec, Orientation, Paper,
    PitchEntry, ScorePitch, StaffSpec, SPEC_FILE_NAME,
};
use super::validate::{resolve, Player, Resolved, ResolvedInstrument, ScoreNode, SpecProblem};
use crate::manifest::{Manifest, ManifestEntry, TargetRole};

/// The generated style include, relative to the project root.
pub const HOUSE_STYLE_PATH: &str = "style/house-style.ily";

/// What a generated file is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum GeneratedFileKind {
    /// `lilyforge.toml`.
    Manifest,
    /// The saved `instrumentation.toml`.
    Specification,
    /// `score.ly`.
    FullScore,
    /// `study-score.ly`.
    StudyScore,
    /// `parts/<player>.ly`.
    Part,
    /// A file of music variables.
    Music,
    /// The generated house style.
    Style,
}

/// One generated file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub struct GeneratedFile {
    /// Its path relative to the project root, with `/` separators.
    pub path: String,
    /// What it is for.
    pub kind: GeneratedFileKind,
    /// Its exact content.
    pub contents: String,
}

/// One build target the manifest declares.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub struct GeneratedTarget {
    /// The entry file, relative to the project root.
    pub entry: String,
    /// Its display name.
    pub name: String,
    /// `score`, `study-score` or `part`.
    pub role: String,
    /// Whether it is the project's default target.
    pub default: bool,
}

/// A generated project, not yet written anywhere.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub struct GeneratedProject {
    /// Every file, manifest first, then entry files, music and style.
    pub files: Vec<GeneratedFile>,
    /// The targets the manifest declares, default first.
    pub targets: Vec<GeneratedTarget>,
    /// Warnings the specification carries.
    pub warnings: Vec<SpecProblem>,
}

/// Choices that are about generating, not about the ensemble.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GenerateOptions {
    /// The project name when the specification gives none — normally the destination
    /// directory's name.
    pub name_fallback: String,
    /// Whether to write the specification into the project as [`SPEC_FILE_NAME`].
    pub save_spec: bool,
}

/// Generate the project `spec` describes.
///
/// Pure: reads no file and writes none.
///
/// # Errors
///
/// Every problem [`resolve`] finds, when at least one is an error.
pub fn generate(
    spec: &EnsembleSpec,
    options: &GenerateOptions,
) -> Result<GeneratedProject, Vec<SpecProblem>> {
    let resolved = resolve(spec)?;
    let generator = Generator { r: &resolved };
    Ok(generator.project(options))
}

/// Every variable identifier a player of `instrument` defines.
#[must_use]
pub fn variables_of(player: &Player, instrument: &InstrumentSpec) -> Vec<String> {
    let stem = &player.stem;
    match &instrument.staff {
        StaffSpec::Single { .. } => {
            let mut names = vec![format!("{stem}Music")];
            for index in 0..instrument.divisi {
                names.push(format!("{stem}Divisi{}Music", divisi_letter(index)));
            }
            names
        }
        StaffSpec::Grand { staves } => GRAND_STAVES
            .iter()
            .take(staves.len())
            .map(|(word, _)| format!("{stem}{word}Music"))
            .collect(),
        StaffSpec::Percussion { .. } | StaffSpec::Tablature { .. } => vec![format!("{stem}Music")],
        StaffSpec::Vocal { lyrics, .. } => {
            let mut names = vec![format!("{stem}Music")];
            if *lyrics {
                names.push(format!("{stem}Lyrics"));
            }
            names
        }
    }
}

/// The variable holding two players merged by `\partCombine`, named for the instrument, when it
/// has one.
fn combined_variable(instrument: &InstrumentSpec, resolved: &ResolvedInstrument) -> Option<String> {
    (instrument.combine == Combine::PartCombine && resolved.players.len() == 2)
        .then(|| format!("{}Music", resolved.stem))
}

/// Every variable an instrument defines beyond its players' own: the `\partCombine` merge.
#[must_use]
pub(super) fn instrument_variables(instrument: &InstrumentSpec, stem: &str) -> Vec<String> {
    if instrument.combine == Combine::PartCombine && instrument.count == 2 {
        vec![format!("{stem}Music")]
    } else {
        Vec::new()
    }
}

/// The staves of a grand staff: identifier word and staff-name suffix.
const GRAND_STAVES: [(&str, &str); 3] =
    [("Upper", "upper"), ("Lower", "lower"), ("Pedal", "pedal")];

/// Lines of LilyPond at one indentation.
#[derive(Default)]
struct Src {
    out: String,
    indent: usize,
}

impl Src {
    fn line(&mut self, text: impl AsRef<str>) {
        let text = text.as_ref();
        if !text.is_empty() {
            self.out.push_str(&"  ".repeat(self.indent));
            self.out.push_str(text);
        }
        self.out.push('\n');
    }

    fn blank(&mut self) {
        if !self.out.is_empty() && !self.out.ends_with("\n\n") {
            self.out.push('\n');
        }
    }

    fn open(&mut self, text: impl AsRef<str>) {
        self.line(text);
        self.indent += 1;
    }

    fn close(&mut self, text: impl AsRef<str>) {
        self.indent = self.indent.saturating_sub(1);
        self.line(text);
    }

    fn finish(mut self) -> String {
        while self.out.ends_with("\n\n") {
            self.out.pop();
        }
        self.out
    }
}

/// A LilyPond string literal.
fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// A `\clef` argument: bare when LilyPond reads it as a word, quoted otherwise.
fn clef_argument(clef: &str) -> String {
    if clef.bytes().all(|byte| byte.is_ascii_alphabetic()) {
        clef.to_owned()
    } else {
        quoted(clef)
    }
}

/// Which rendering a staff is written for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Rendering {
    /// A score, at written or sounding pitch.
    Score(ScorePitch),
    /// An extracted part: written pitch, no names, compressed rests when asked.
    Part,
}

/// A piece of music written either on one line or as a block of lines after an opener.
enum Music {
    Inline(String),
    Block(String, Vec<String>),
}

struct Generator<'r, 'spec> {
    r: &'r Resolved<'spec>,
}

impl Generator<'_, '_> {
    fn spec(&self) -> &EnsembleSpec {
        self.r.spec
    }

    fn instrument(&self, index: usize) -> (&InstrumentSpec, &ResolvedInstrument) {
        let resolved = self
            .r
            .instruments
            .iter()
            .find(|instrument| instrument.index == index)
            .unwrap_or(&self.r.instruments[0]);
        (&self.spec().instruments[resolved.index], resolved)
    }

    /// Instruments in score order: the tree, depth first.
    fn score_order(&self) -> Vec<usize> {
        fn walk(nodes: &[ScoreNode], out: &mut Vec<usize>) {
            for node in nodes {
                match node {
                    ScoreNode::Instrument(index) => out.push(*index),
                    ScoreNode::Group(_, children) => walk(children, out),
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.r.tree, &mut out);
        out
    }

    fn project(&self, options: &GenerateOptions) -> GeneratedProject {
        let spec = self.spec();
        let targets = &spec.targets;
        let mut files = Vec::new();
        let mut entries = Vec::new();

        if targets.full_score.enabled {
            files.push(GeneratedFile {
                path: "score.ly".to_owned(),
                kind: GeneratedFileKind::FullScore,
                contents: self.score_file(false),
            });
            entries.push((
                "score.ly".to_owned(),
                "Full score".to_owned(),
                TargetRole::Score,
            ));
        }
        if targets.study_score.enabled {
            files.push(GeneratedFile {
                path: "study-score.ly".to_owned(),
                kind: GeneratedFileKind::StudyScore,
                contents: self.score_file(true),
            });
            entries.push((
                "study-score.ly".to_owned(),
                "Study score".to_owned(),
                TargetRole::StudyScore,
            ));
        }
        if targets.parts.enabled {
            for index in self.score_order() {
                let (instrument, resolved) = self.instrument(index);
                if !instrument.part {
                    continue;
                }
                for player in &resolved.players {
                    let path = format!("parts/{}.ly", player.id);
                    files.push(GeneratedFile {
                        path: path.clone(),
                        kind: GeneratedFileKind::Part,
                        contents: self.part_file(instrument, resolved, player),
                    });
                    entries.push((path, player.name.clone(), TargetRole::Part));
                }
            }
        }

        files.extend(self.music_files());
        if spec.house_style == Some(HouseStyle::Generate) {
            files.push(GeneratedFile {
                path: HOUSE_STYLE_PATH.to_owned(),
                kind: GeneratedFileKind::Style,
                contents: self.house_style_file(),
            });
        }

        let targets: Vec<GeneratedTarget> = entries
            .iter()
            .enumerate()
            .map(|(position, (entry, name, role))| GeneratedTarget {
                entry: entry.clone(),
                name: name.clone(),
                role: role.as_str().to_owned(),
                default: position == 0,
            })
            .collect();

        let mut head = vec![GeneratedFile {
            path: crate::manifest::MANIFEST_FILE_NAME.to_owned(),
            kind: GeneratedFileKind::Manifest,
            contents: self.manifest(options, &entries),
        }];
        if options.save_spec {
            if let Ok(contents) = spec.to_toml() {
                head.push(GeneratedFile {
                    path: SPEC_FILE_NAME.to_owned(),
                    kind: GeneratedFileKind::Specification,
                    contents,
                });
            }
        }
        head.extend(files);

        GeneratedProject {
            files: head,
            targets,
            warnings: self.r.warnings.clone(),
        }
    }

    /// The files holding music variables, as the layout distributes them.
    fn music_files(&self) -> Vec<GeneratedFile> {
        match self.spec().layout {
            FileLayout::PerInstrument => {
                let mut files = vec![GeneratedFile {
                    path: "music/global.ily".to_owned(),
                    kind: GeneratedFileKind::Music,
                    contents: self.music_file(&[]),
                }];
                for index in self.score_order() {
                    let (instrument, _) = self.instrument(index);
                    files.push(GeneratedFile {
                        path: format!("music/{}.ily", instrument.id),
                        kind: GeneratedFileKind::Music,
                        contents: self.music_file(&[index]),
                    });
                }
                files
            }
            FileLayout::SharedMusic => vec![GeneratedFile {
                path: "music.ily".to_owned(),
                kind: GeneratedFileKind::Music,
                contents: self.music_file(&self.score_order()),
            }],
            FileLayout::SingleFile => Vec::new(),
        }
    }

    fn manifest(
        &self,
        options: &GenerateOptions,
        entries: &[(String, String, TargetRole)],
    ) -> String {
        let spec = self.spec();
        let name = if spec.project.name.trim().is_empty() {
            options.name_fallback.as_str()
        } else {
            spec.project.name.as_str()
        };
        let mut manifest = Manifest::synthesise(name);
        let non_empty = |text: &str| (!text.trim().is_empty()).then(|| text.to_owned());
        manifest.set_title(non_empty(&spec.project.title));
        manifest.set_composer(non_empty(&spec.project.composer));
        manifest.set_lilypond_requirement(
            spec.music
                .lilypond_version
                .parse::<LilyPondVersion>()
                .ok()
                .map(VersionRequirement::AtLeast),
        );
        manifest.set_entries(
            entries
                .iter()
                .enumerate()
                .map(|(position, (path, name, role))| ManifestEntry {
                    path: path.into(),
                    name: Some(name.clone()),
                    default: position == 0,
                    role: Some(role.clone()),
                })
                .collect(),
        );
        manifest.write(None).unwrap_or_default()
    }

    // --- files -----------------------------------------------------------------------------

    fn preamble(&self, src: &mut Src) {
        let music = &self.spec().music;
        src.line(format!("\\version {}", quoted(&music.lilypond_version)));
        src.line(format!("\\language {}", quoted(&music.language)));
    }

    /// An include path written in a file at `depth` directories below the root.
    fn include(src: &mut Src, depth: usize, path: &str) {
        let absolute = path.starts_with('/') || path.get(1..3) == Some(":/");
        let prefix = if absolute {
            String::new()
        } else {
            "../".repeat(depth)
        };
        src.line(format!("\\include {}", quoted(&format!("{prefix}{path}"))));
    }

    fn style_include(&self, src: &mut Src, depth: usize) {
        match &self.spec().house_style {
            Some(HouseStyle::Generate) => {
                src.blank();
                Self::include(src, depth, HOUSE_STYLE_PATH);
            }
            Some(HouseStyle::Include { path }) => {
                src.blank();
                Self::include(src, depth, path);
            }
            None => {}
        }
    }

    fn music_includes(&self, src: &mut Src, depth: usize, instruments: &[usize]) {
        match self.spec().layout {
            FileLayout::PerInstrument => {
                src.blank();
                Self::include(src, depth, "music/global.ily");
                for index in instruments {
                    let (instrument, _) = self.instrument(*index);
                    Self::include(src, depth, &format!("music/{}.ily", instrument.id));
                }
            }
            FileLayout::SharedMusic => {
                src.blank();
                Self::include(src, depth, "music.ily");
            }
            FileLayout::SingleFile => {}
        }
    }

    fn header(&self, src: &mut Src, instrument: Option<String>, subtitle: bool) {
        let project = &self.spec().project;
        let mut fields = Vec::new();
        if !project.title.is_empty() {
            fields.push(("title", project.title.clone()));
        }
        if subtitle && !project.subtitle.is_empty() {
            fields.push(("subtitle", project.subtitle.clone()));
        }
        if !project.composer.is_empty() {
            fields.push(("composer", project.composer.clone()));
        }
        if let Some(instrument) = instrument {
            fields.push(("instrument", instrument));
        }
        src.blank();
        src.open("\\header {");
        for (key, value) in fields {
            src.line(format!("{key} = {}", quoted(&value)));
        }
        src.line("tagline = ##f");
        src.close("}");
    }

    fn paper(src: &mut Src, paper: &Paper, indents: Option<(u32, u32)>) {
        let name = match paper.orientation {
            Orientation::Portrait => paper.size.clone(),
            Orientation::Landscape => format!("{}landscape", paper.size),
        };
        src.blank();
        src.open("\\paper {");
        src.line(format!("#(set-paper-size {})", quoted(&name)));
        if let Some((indent, short_indent)) = indents {
            src.line(format!("indent = {indent}\\mm"));
            if short_indent > 0 {
                src.line(format!("short-indent = {short_indent}\\mm"));
            }
        }
        src.close("}");
    }

    /// `indent` and `short-indent`, in millimetres, wide enough for the longest instrument and
    /// short name a score prints.
    ///
    /// LilyPond does not widen the indent for a long name: `Tenor Saxophone` at the default
    /// 15 mm runs off an A4 page, and every short name runs into the margin, since the default
    /// `short-indent` is 0. The width is estimated at 1.9 mm per character at staff size 20 —
    /// measured against the default text font, and deliberately generous — scaled by the staff
    /// size, plus 3 mm between the name and the staff.
    fn indents(&self, staff_size: Option<u8>) -> (u32, u32) {
        let mut longest = 0;
        let mut longest_short = 0;
        let mut measure = |name: &str, short: &str| {
            longest = longest.max(name.chars().count());
            longest_short = longest_short.max(short.chars().count());
        };
        for index in self.score_order() {
            let (instrument, resolved) = self.instrument(index);
            if instrument.combine == Combine::PartCombine && resolved.players.len() == 2 {
                measure(
                    &format!("{} 1, 2", instrument.name),
                    &if instrument.short_name.is_empty() {
                        String::new()
                    } else {
                        format!("{} 1, 2", instrument.short_name)
                    },
                );
            } else {
                for player in &resolved.players {
                    let divisi = if instrument.divisi > 0 { 2 } else { 0 };
                    measure(
                        &format!("{}{}", player.name, " ".repeat(divisi)),
                        &player.short_name,
                    );
                }
            }
        }
        for group in &self.spec().groups {
            measure(&group.name, "");
        }
        let scale = f64::from(staff_size.unwrap_or(20)) / 20.0;
        let width = |chars: usize| {
            if chars == 0 {
                return 0;
            }
            #[allow(
                clippy::cast_precision_loss,
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss
            )]
            let millimetres = (chars as f64 * 1.9 * scale + 3.0).ceil() as u32;
            millimetres
        };
        (width(longest).max(15), width(longest_short))
    }

    fn staff_size(src: &mut Src, size: Option<u8>) {
        if let Some(size) = size {
            src.blank();
            src.line(format!("#(set-global-staff-size {size})"));
        }
    }

    fn score_file(&self, study: bool) -> String {
        let spec = self.spec();
        let target = if study {
            &spec.targets.study_score
        } else {
            &spec.targets.full_score
        };
        let mut src = Src::default();
        self.preamble(&mut src);
        Self::staff_size(&mut src, target.staff_size);
        self.style_include(&mut src, 0);
        self.music_includes(&mut src, 0, &self.score_order());
        self.header(&mut src, None, true);
        Self::paper(
            &mut src,
            &target.paper,
            Some(self.indents(target.staff_size)),
        );
        if spec.layout == FileLayout::SingleFile {
            src.blank();
            self.definitions(&mut src, &self.score_order());
        }
        src.blank();
        src.open("\\score {");
        src.open("<<");
        for node in &self.r.tree {
            self.node(&mut src, node, Rendering::Score(target.pitch));
        }
        src.close(">>");
        src.line("\\layout { }");
        if target.midi {
            // One MIDI channel per instrument rather than per staff: an orchestra has more staves
            // than MIDI has channels, and LilyPond otherwise wraps them round with a warning.
            src.open("\\midi {");
            src.open("\\context {");
            src.line("\\Score");
            src.line("midiChannelMapping = #'instrument");
            src.close("}");
            src.close("}");
        }
        src.close("}");
        src.finish()
    }

    fn part_file(
        &self,
        instrument: &InstrumentSpec,
        resolved: &ResolvedInstrument,
        player: &Player,
    ) -> String {
        let parts = &self.spec().targets.parts;
        let mut src = Src::default();
        self.preamble(&mut src);
        Self::staff_size(&mut src, parts.staff_size);
        self.style_include(&mut src, 1);
        self.music_includes(&mut src, 1, &[resolved.index]);
        let mut name = player.name.clone();
        if !instrument.doubles.is_empty() {
            name = format!("{name}, doubling {}", instrument.doubles.join(", "));
        }
        self.header(&mut src, Some(name), false);
        Self::paper(&mut src, &parts.paper, None);
        src.blank();
        src.open("\\score {");
        self.player(&mut src, instrument, resolved, player, Rendering::Part);
        if parts.compress_rests {
            // `\compressMMRests` over the whole part, said once: consecutive empty bars print as
            // one multi-measure rest.
            src.open("\\layout {");
            src.open("\\context {");
            src.line("\\Score");
            src.line("skipBars = ##t");
            src.close("}");
            src.close("}");
        } else {
            src.line("\\layout { }");
        }
        src.close("}");
        src.finish()
    }

    fn music_file(&self, instruments: &[usize]) -> String {
        let mut src = Src::default();
        self.preamble(&mut src);
        src.blank();
        let all = self.spec().layout == FileLayout::SharedMusic;
        if instruments.is_empty() || all {
            self.global(&mut src);
        }
        self.variables(&mut src, instruments, all);
        src.finish()
    }

    fn definitions(&self, src: &mut Src, instruments: &[usize]) {
        self.global(src);
        self.variables(src, instruments, true);
    }

    fn house_style_file(&self) -> String {
        let mut src = Src::default();
        src.line(format!(
            "\\version {}",
            quoted(&self.spec().music.lilypond_version)
        ));
        src.blank();
        src.line("% The house style every score and part of this project reads, before its own");
        src.line("% \\paper block. Fonts, spacing and context settings shared by all of them");
        src.line("% belong here.");
        src.blank();
        src.open("\\paper {");
        src.close("}");
        src.blank();
        src.open("\\layout {");
        src.close("}");
        src.finish()
    }

    // --- definitions -----------------------------------------------------------------------

    fn global(&self, src: &mut Src) {
        let music = &self.spec().music;
        let (numerator, denominator) = self.r.time;
        src.open("global = {");
        src.line(format!(
            "\\key {} \\{}",
            self.r.spell(Pitch {
                octave: -1,
                ..self.r.key_tonic
            }),
            music.key_mode.command()
        ));
        src.line(format!("\\time {numerator}/{denominator}"));
        src.close("}");
    }

    fn variables(&self, src: &mut Src, instruments: &[usize], labelled: bool) {
        for index in instruments {
            let (instrument, resolved) = self.instrument(*index);
            src.blank();
            let mut notes = Vec::new();
            if labelled {
                notes.push(instrument.name.clone());
            }
            if let Some(pitch) = resolved.transposition {
                notes.push(format!(
                    "Written pitch: a written {} sounds {} (\\transposition {}).",
                    self.r.spell(middle_c()),
                    self.r.spell(pitch),
                    self.r.spell(pitch)
                ));
            }
            if !instrument.doubles.is_empty() {
                notes.push(format!("Doubles {}.", instrument.doubles.join(", ")));
            }
            for note in &notes {
                src.line(format!("% {note}"));
            }
            for (position, player) in resolved.players.iter().enumerate() {
                if position > 0 {
                    src.blank();
                }
                self.player_variables(src, instrument, resolved, player);
            }
            if let Some(combined) = combined_variable(instrument, resolved) {
                let (first, second) = (&resolved.players[0], &resolved.players[1]);
                src.blank();
                src.line(format!(
                    "{combined} = {{ \\partCombine \\{}Music \\{}Music }}",
                    first.stem, second.stem
                ));
            }
        }
    }

    fn player_variables(
        &self,
        src: &mut Src,
        instrument: &InstrumentSpec,
        resolved: &ResolvedInstrument,
        player: &Player,
    ) {
        let stem = &player.stem;
        let reference = resolved.references.first().copied();
        match &instrument.staff {
            StaffSpec::Single { clef } => {
                self.pitched(
                    src,
                    &format!("{stem}Music"),
                    reference,
                    Some(clef),
                    resolved,
                );
                if instrument.divisi > 0 {
                    src.blank();
                    src.line("% Divisi staves, hidden while they contain only rests.");
                    for index in 0..instrument.divisi {
                        if index > 0 {
                            src.blank();
                        }
                        let name = format!("{stem}Divisi{}Music", divisi_letter(index));
                        self.pitched(src, &name, reference, Some(clef), resolved);
                    }
                }
            }
            StaffSpec::Grand { staves } => {
                for (position, (clef, (word, _))) in staves.iter().zip(GRAND_STAVES).enumerate() {
                    if position > 0 {
                        src.blank();
                    }
                    let reference = resolved.references.get(position).copied();
                    self.pitched(
                        src,
                        &format!("{stem}{word}Music"),
                        reference,
                        Some(clef),
                        resolved,
                    );
                }
            }
            StaffSpec::Percussion { .. } => {
                src.open(format!("{stem}Music = \\drummode {{"));
                src.line("\\global");
                src.line(self.placeholder());
                src.close("}");
            }
            StaffSpec::Tablature { .. } => {
                self.pitched(src, &format!("{stem}Music"), reference, None, resolved);
            }
            StaffSpec::Vocal { clef, lyrics } => {
                self.pitched(
                    src,
                    &format!("{stem}Music"),
                    reference,
                    Some(clef),
                    resolved,
                );
                if *lyrics {
                    src.blank();
                    src.open(format!("{stem}Lyrics = \\lyricmode {{"));
                    src.close("}");
                }
            }
        }
    }

    fn pitched(
        &self,
        src: &mut Src,
        name: &str,
        reference: Option<Pitch>,
        clef: Option<&String>,
        resolved: &ResolvedInstrument,
    ) {
        let reference = reference.unwrap_or_else(middle_c);
        let opening = match self.spec().music.pitch_entry {
            PitchEntry::Relative => format!("{name} = \\relative {} {{", self.r.spell(reference)),
            PitchEntry::Fixed => format!("{name} = \\fixed {} {{", self.r.spell(reference)),
            PitchEntry::Absolute => format!("{name} = {{"),
        };
        src.open(opening);
        if let Some(clef) = clef {
            src.line(format!("\\clef {}", clef_argument(clef)));
        }
        match resolved.transposition {
            Some(pitch) if !resolved.octave_transposition => src.line(format!(
                "\\transpose {} {} \\global",
                self.r.spell(pitch),
                self.r.spell(middle_c())
            )),
            _ => src.line("\\global"),
        }
        src.line(self.placeholder());
        src.close("}");
    }

    /// One empty bar of the time signature — with no bar check after it, which the formatter would
    /// put on a line of its own.
    fn placeholder(&self) -> String {
        let (numerator, denominator) = self.r.time;
        let length = |log: u32, dots: u32| {
            // (1 / 2^log) * (2 - 1 / 2^dots), as a fraction over 2^(log + dots).
            let base = 1_u64 << (log + dots);
            let value = (1_u64 << (dots + 1)) - 1;
            (value, base)
        };
        for log in 0..=6_u32 {
            for dots in 0..=1_u32 {
                let (value, base) = length(log, dots);
                if u64::from(numerator) * base == value * u64::from(denominator) {
                    let dot = if dots == 1 { "." } else { "" };
                    return format!("R{}{dot}", 1_u32 << log);
                }
            }
        }
        format!("R1*{numerator}/{denominator}")
    }

    // --- scores ----------------------------------------------------------------------------

    fn node(&self, src: &mut Src, node: &ScoreNode, rendering: Rendering) {
        match node {
            ScoreNode::Instrument(index) => {
                let (instrument, resolved) = self.instrument(*index);
                self.instrument_staves(src, instrument, resolved, rendering);
            }
            ScoreNode::Group(index, children) => {
                let group = &self.spec().groups[*index];
                let mut properties = Vec::new();
                if group.kind == GroupKind::Square {
                    properties.push("systemStartDelimiter = #'SystemStartSquare".to_owned());
                }
                if !group.name.is_empty() {
                    properties.push(format!("instrumentName = {}", quoted(&group.name)));
                }
                let context = match group.kind {
                    GroupKind::Bracket | GroupKind::Square => Some("StaffGroup"),
                    GroupKind::Brace => Some("GrandStaff"),
                    GroupKind::Choir => Some("ChoirStaff"),
                    GroupKind::None => None,
                };
                match context {
                    Some(context) => Self::open_context(
                        src,
                        &format!("\\new {context} = {}", quoted(&group.id)),
                        &properties,
                        "<<",
                    ),
                    None => src.open("<<"),
                }
                for child in children {
                    self.node(src, child, rendering);
                }
                src.close(">>");
            }
        }
    }

    /// `\new Context = "name" \with { … } <opener>`, leaving the indentation inside the opener.
    fn open_context(src: &mut Src, head: &str, properties: &[String], opener: &str) {
        if properties.is_empty() {
            src.open(format!("{head} {opener}"));
        } else {
            src.open(format!("{head} \\with {{"));
            for property in properties {
                src.line(property);
            }
            src.indent -= 1;
            src.open(format!("}} {opener}"));
        }
    }

    /// `\new Context = "name" \with { … } <music>`, for music that is one line or a block.
    fn context_with_music(src: &mut Src, head: &str, properties: &[String], music: Music) {
        match music {
            Music::Inline(expression) => {
                if properties.is_empty() {
                    src.line(format!("{head} {expression}"));
                } else {
                    src.open(format!("{head} \\with {{"));
                    for property in properties {
                        src.line(property);
                    }
                    src.close(format!("}} {expression}"));
                }
            }
            Music::Block(opener, lines) => {
                Self::open_context(src, head, properties, &opener);
                for line in lines {
                    src.line(line);
                }
                src.close("}");
            }
        }
    }

    fn names(player: &Player, rendering: Rendering) -> Vec<String> {
        if rendering == Rendering::Part {
            return Vec::new();
        }
        let mut properties = vec![format!("instrumentName = {}", quoted(&player.name))];
        if !player.short_name.is_empty() {
            properties.push(format!(
                "shortInstrumentName = {}",
                quoted(&player.short_name)
            ));
        }
        properties
    }

    fn midi(instrument: &InstrumentSpec, rendering: Rendering) -> Option<String> {
        if rendering == Rendering::Part {
            return None;
        }
        instrument
            .midi_instrument
            .as_ref()
            .map(|name| format!("midiInstrument = {}", quoted(name)))
    }

    /// The music expression reading `variables` on a staff under `rendering`.
    fn music(
        &self,
        resolved: &ResolvedInstrument,
        expression: &str,
        rendering: Rendering,
    ) -> Music {
        match resolved.transposition {
            Some(pitch)
                if rendering == Rendering::Score(ScorePitch::Concert)
                    && !resolved.octave_transposition =>
            {
                Music::Inline(format!(
                    "\\transpose {} {} {expression}",
                    self.r.spell(middle_c()),
                    self.r.spell(pitch)
                ))
            }
            Some(pitch) => {
                let lines = vec![
                    format!("\\transposition {}", self.r.spell(pitch)),
                    expression.to_owned(),
                ];
                Music::Block("{".to_owned(), lines)
            }
            None => Music::Inline(expression.to_owned()),
        }
    }

    fn instrument_staves(
        &self,
        src: &mut Src,
        instrument: &InstrumentSpec,
        resolved: &ResolvedInstrument,
        rendering: Rendering,
    ) {
        if instrument.combine == Combine::PartCombine && resolved.players.len() == 2 {
            let (first, second) = (&resolved.players[0], &resolved.players[1]);
            let mut properties = if rendering == Rendering::Part {
                Vec::new()
            } else {
                let mut names = vec![format!(
                    "instrumentName = {}",
                    quoted(&format!("{} 1, 2", instrument.name))
                )];
                if !instrument.short_name.is_empty() {
                    names.push(format!(
                        "shortInstrumentName = {}",
                        quoted(&format!("{} 1, 2", instrument.short_name))
                    ));
                }
                names
            };
            properties.extend(Self::midi(instrument, rendering));
            let _ = (first, second);
            let combined = combined_variable(instrument, resolved).unwrap_or_default();
            let music = self.music(resolved, &format!("\\{combined}"), rendering);
            Self::context_with_music(
                src,
                &format!("\\new Staff = {}", quoted(&instrument.id)),
                &properties,
                music,
            );
            return;
        }
        for player in &resolved.players {
            self.player(src, instrument, resolved, player, rendering);
        }
    }

    #[allow(clippy::too_many_lines)]
    fn player(
        &self,
        src: &mut Src,
        instrument: &InstrumentSpec,
        resolved: &ResolvedInstrument,
        player: &Player,
        rendering: Rendering,
    ) {
        let stem = &player.stem;
        let part = rendering == Rendering::Part;
        let named = |context: &str, suffix: &str| {
            if part {
                format!("\\new {context}")
            } else {
                format!(
                    "\\new {context} = {}",
                    quoted(&format!("{}{suffix}", player.id))
                )
            }
        };
        let mut properties = Self::names(player, rendering);
        properties.extend(Self::midi(instrument, rendering));

        match &instrument.staff {
            StaffSpec::Single { .. } if instrument.divisi > 0 => {
                if part {
                    src.open("\\new StaffGroup \\with {");
                } else {
                    src.open(format!(
                        "\\new StaffGroup = {} \\with {{",
                        quoted(&format!("{}-divisi", player.id))
                    ));
                }
                src.line("systemStartDelimiter = #'SystemStartSquare");
                src.indent -= 1;
                src.open("} <<");
                let music = self.music(resolved, &format!("\\{stem}Music"), rendering);
                Self::context_with_music(src, &named("Staff", ""), &properties, music);
                for index in 0..instrument.divisi {
                    let letter = divisi_letter(index);
                    let mut divisi = vec!["\\RemoveAllEmptyStaves".to_owned()];
                    if !part {
                        let lower = letter.to_ascii_lowercase();
                        divisi.push(format!(
                            "instrumentName = {}",
                            quoted(&format!("{} {lower}", player.name))
                        ));
                        if !player.short_name.is_empty() {
                            divisi.push(format!(
                                "shortInstrumentName = {}",
                                quoted(&format!("{} {lower}", player.short_name))
                            ));
                        }
                        divisi.extend(Self::midi(instrument, rendering));
                    }
                    let music =
                        self.music(resolved, &format!("\\{stem}Divisi{letter}Music"), rendering);
                    let suffix = format!("-{}", letter.to_ascii_lowercase());
                    Self::context_with_music(src, &named("Staff", &suffix), &divisi, music);
                }
                src.close(">>");
            }
            StaffSpec::Single { .. } => {
                let music = self.music(resolved, &format!("\\{stem}Music"), rendering);
                Self::context_with_music(src, &named("Staff", ""), &properties, music);
            }
            StaffSpec::Grand { staves } => {
                let pedal = staves.len() == 3;
                if pedal {
                    src.open("<<");
                }
                Self::open_context(src, &named("PianoStaff", ""), &properties, "<<");
                for (position, (_, (word, suffix))) in staves.iter().zip(GRAND_STAVES).enumerate() {
                    if position == 2 {
                        src.close(">>");
                    }
                    let music = self.music(resolved, &format!("\\{stem}{word}Music"), rendering);
                    let staff_properties = if position == 2 {
                        Self::midi(instrument, rendering).into_iter().collect()
                    } else {
                        Vec::new()
                    };
                    Self::context_with_music(
                        src,
                        &named("Staff", &format!("-{suffix}")),
                        &staff_properties,
                        music,
                    );
                }
                src.close(">>");
            }
            StaffSpec::Percussion { lines } => {
                let mut properties = Self::names(player, rendering);
                if *lines == 1 {
                    properties.push("drumStyleTable = #percussion-style".to_owned());
                    properties.push("\\override StaffSymbol.line-count = #1".to_owned());
                }
                let expression = format!("\\{stem}Music");
                Self::context_with_music(
                    src,
                    &named("DrumStaff", ""),
                    &properties,
                    Music::Inline(expression),
                );
            }
            StaffSpec::Tablature {
                clef,
                tuning,
                notation,
            } => {
                let tuning = format!("stringTunings = #{tuning}-tuning");
                let expression = format!("\\{stem}Music");
                if *notation {
                    Self::open_context(src, &named("StaffGroup", ""), &[], "<<");
                    Self::context_with_music(
                        src,
                        &named("Staff", "-notation"),
                        &properties,
                        Music::Block(
                            "{".to_owned(),
                            vec![
                                format!("\\clef {}", clef_argument(clef)),
                                expression.clone(),
                            ],
                        ),
                    );
                    // The tablature repeats the notation staff's notes; only one of them plays.
                    let tab_properties = vec![tuning, "\\remove Staff_performer".to_owned()];
                    Self::context_with_music(
                        src,
                        &named("TabStaff", "-tablature"),
                        &tab_properties,
                        Music::Inline(expression),
                    );
                    src.close(">>");
                } else {
                    properties.push(tuning);
                    Self::context_with_music(
                        src,
                        &named("TabStaff", ""),
                        &properties,
                        Music::Inline(expression),
                    );
                }
            }
            StaffSpec::Vocal { lyrics, .. } => {
                if part && *lyrics {
                    src.open("<<");
                }
                let music = self.music(resolved, &format!("\\{stem}Music"), rendering);
                let voice = format!("\\new Voice = {}", quoted(&player.id));
                let music = match music {
                    Music::Inline(expression) => Music::Inline(format!("{voice} {expression}")),
                    Music::Block(opener, lines) => {
                        let mut block = vec![format!("{voice} {opener}")];
                        block.extend(lines.into_iter().map(|line| format!("  {line}")));
                        block.push("}".to_owned());
                        Music::Block(String::new(), block)
                    }
                };
                match music {
                    Music::Inline(expression) => {
                        Self::context_with_music(
                            src,
                            &named("Staff", ""),
                            &properties,
                            Music::Inline(expression),
                        );
                    }
                    Music::Block(_, lines) => {
                        Self::open_context(src, &named("Staff", ""), &properties, "<<");
                        for line in lines {
                            src.line(line);
                        }
                        src.close(">>");
                    }
                }
                if *lyrics {
                    src.line(format!(
                        "\\new Lyrics \\lyricsto {} \\{stem}Lyrics",
                        quoted(&player.id)
                    ));
                }
                if part && *lyrics {
                    src.close(">>");
                }
            }
        }
    }
}

fn middle_c() -> Pitch {
    Pitch {
        octave: 0,
        notename: 0,
        alteration: lilyparse::music::Rational::from_integer(0),
    }
}
