// SPDX-License-Identifier: MIT OR Apache-2.0

//! The instrument catalogue and the ensemble presets built from it.
//!
//! The catalogue is a convenience, not a vocabulary: every entry is only a pre-filled
//! [`InstrumentSpec`], and a specification may describe an instrument the catalogue has never
//! heard of. Its facts are the ones LilyPond itself encodes — a `\transposition` pitch, a clef
//! name `\clef` accepts, a General MIDI name from `scm/lily/midi.scm`, a predefined string tuning
//! from `ly/string-tunings-init.ly` — never orchestration advice.

use super::spec::{
    Combine, EnsembleSpec, FileLayout, GroupKind, GroupSpec, InstrumentSpec, Orientation, Paper,
    ProjectInfo, Role, StaffSpec, TargetsSpec,
};

/// A family, for the catalogue's own grouping and for a preset's default brackets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
#[allow(missing_docs)]
pub enum Family {
    Woodwinds,
    Brass,
    Percussion,
    Keyboards,
    Plucked,
    Voices,
    Strings,
}

/// One catalogue entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogInstrument {
    /// The entry's id, which becomes [`InstrumentSpec::kind`] and the default instrument id.
    pub id: &'static str,
    /// Its family.
    pub family: Family,
    /// The instrument it describes.
    pub spec: InstrumentSpec,
}

struct Entry {
    id: &'static str,
    family: Family,
    name: &'static str,
    short: &'static str,
    transposition: Option<&'static str>,
    staff: Staff,
    midi: Option<&'static str>,
    role: Role,
}

enum Staff {
    Single(&'static str),
    Grand(&'static [&'static str]),
    Percussion(u8),
    Tablature(&'static str, &'static str),
    Vocal(&'static str),
}

const fn e(
    id: &'static str,
    family: Family,
    name: &'static str,
    short: &'static str,
    transposition: Option<&'static str>,
    staff: Staff,
    midi: Option<&'static str>,
) -> Entry {
    Entry {
        id,
        family,
        name,
        short,
        transposition,
        staff,
        midi,
        role: Role::Solo,
    }
}

const fn section(entry: Entry) -> Entry {
    Entry {
        role: Role::Section,
        ..entry
    }
}

use Family::{Brass, Keyboards, Percussion, Plucked, Strings, Voices, Woodwinds};
use Staff::{Grand, Single, Tablature, Vocal};

#[rustfmt::skip]
const ENTRIES: &[Entry] = &[
    e("piccolo", Woodwinds, "Piccolo", "Picc.", Some("c''"), Single("treble"), Some("piccolo")),
    e("flute", Woodwinds, "Flute", "Fl.", None, Single("treble"), Some("flute")),
    e("alto-flute", Woodwinds, "Alto Flute", "A. Fl.", Some("g"), Single("treble"), Some("flute")),
    e("oboe", Woodwinds, "Oboe", "Ob.", None, Single("treble"), Some("oboe")),
    e("english-horn", Woodwinds, "English Horn", "E. H.", Some("f"), Single("treble"), Some("english horn")),
    e("clarinet-eb", Woodwinds, "Clarinet in E♭", "E♭ Cl.", Some("ees'"), Single("treble"), Some("clarinet")),
    e("clarinet-bb", Woodwinds, "Clarinet in B♭", "Cl.", Some("bes"), Single("treble"), Some("clarinet")),
    e("clarinet-a", Woodwinds, "Clarinet in A", "Cl.", Some("a"), Single("treble"), Some("clarinet")),
    e("bass-clarinet", Woodwinds, "Bass Clarinet in B♭", "B. Cl.", Some("bes,"), Single("treble"), Some("clarinet")),
    e("bassoon", Woodwinds, "Bassoon", "Bsn.", None, Single("bass"), Some("bassoon")),
    e("contrabassoon", Woodwinds, "Contrabassoon", "Cbsn.", Some("c"), Single("bass"), Some("bassoon")),
    e("soprano-sax", Woodwinds, "Soprano Saxophone", "S. Sax.", Some("bes"), Single("treble"), Some("soprano sax")),
    e("alto-sax", Woodwinds, "Alto Saxophone", "A. Sax.", Some("ees"), Single("treble"), Some("alto sax")),
    e("tenor-sax", Woodwinds, "Tenor Saxophone", "T. Sax.", Some("bes,"), Single("treble"), Some("tenor sax")),
    e("baritone-sax", Woodwinds, "Baritone Saxophone", "B. Sax.", Some("ees,"), Single("treble"), Some("baritone sax")),
    e("horn-f", Brass, "Horn in F", "Hn.", Some("f"), Single("treble"), Some("french horn")),
    e("trumpet-bb", Brass, "Trumpet in B♭", "Tpt.", Some("bes"), Single("treble"), Some("trumpet")),
    e("trumpet-c", Brass, "Trumpet in C", "Tpt.", None, Single("treble"), Some("trumpet")),
    e("trombone", Brass, "Trombone", "Tbn.", None, Single("bass"), Some("trombone")),
    e("bass-trombone", Brass, "Bass Trombone", "B. Tbn.", None, Single("bass"), Some("trombone")),
    e("tuba", Brass, "Tuba", "Tba.", None, Single("bass"), Some("tuba")),
    e("timpani", Percussion, "Timpani", "Timp.", None, Single("bass"), Some("timpani")),
    e("percussion", Percussion, "Percussion", "Perc.", None, Staff::Percussion(5), None),
    e("triangle", Percussion, "Triangle", "Tri.", None, Staff::Percussion(1), None),
    e("glockenspiel", Percussion, "Glockenspiel", "Glock.", Some("c'''"), Single("treble"), Some("glockenspiel")),
    e("xylophone", Percussion, "Xylophone", "Xyl.", Some("c''"), Single("treble"), Some("xylophone")),
    e("vibraphone", Percussion, "Vibraphone", "Vib.", None, Single("treble"), Some("vibraphone")),
    e("marimba", Percussion, "Marimba", "Mar.", None, Grand(&["treble", "bass"]), Some("marimba")),
    e("piano", Keyboards, "Piano", "Pno.", None, Grand(&["treble", "bass"]), Some("acoustic grand")),
    e("celesta", Keyboards, "Celesta", "Cel.", Some("c''"), Grand(&["treble", "bass"]), Some("celesta")),
    e("harpsichord", Keyboards, "Harpsichord", "Hpd.", None, Grand(&["treble", "bass"]), Some("harpsichord")),
    e("organ", Keyboards, "Organ", "Org.", None, Grand(&["treble", "bass", "bass"]), Some("church organ")),
    e("harp", Plucked, "Harp", "Hp.", None, Grand(&["treble", "bass"]), Some("orchestral harp")),
    e("guitar", Plucked, "Guitar", "Gtr.", None, Tablature("treble_8", "guitar"), Some("acoustic guitar (nylon)")),
    e("bass-guitar", Plucked, "Bass Guitar", "Bass", None, Tablature("bass_8", "bass"), Some("electric bass (finger)")),
    e("soprano", Voices, "Soprano", "S.", None, Vocal("treble"), Some("choir aahs")),
    e("mezzo-soprano", Voices, "Mezzo-soprano", "Mz.", None, Vocal("treble"), Some("choir aahs")),
    e("alto", Voices, "Alto", "A.", None, Vocal("treble"), Some("choir aahs")),
    e("tenor", Voices, "Tenor", "T.", None, Vocal("treble_8"), Some("choir aahs")),
    e("baritone", Voices, "Baritone", "Bar.", None, Vocal("bass"), Some("choir aahs")),
    e("bass", Voices, "Bass", "B.", None, Vocal("bass"), Some("choir aahs")),
    section(e("violin", Strings, "Violin", "Vln.", None, Single("treble"), Some("violin"))),
    section(e("viola", Strings, "Viola", "Vla.", None, Single("alto"), Some("viola"))),
    section(e("cello", Strings, "Cello", "Vc.", None, Single("bass"), Some("cello"))),
    section(e("contrabass", Strings, "Contrabass", "Cb.", Some("c"), Single("bass"), Some("contrabass"))),
];

impl Entry {
    fn instrument(&self) -> InstrumentSpec {
        let owned = |values: &[&str]| values.iter().map(|value| (*value).to_owned()).collect();
        let staff = match self.staff {
            Single(clef) => StaffSpec::Single {
                clef: clef.to_owned(),
            },
            Grand(clefs) => StaffSpec::Grand {
                staves: owned(clefs),
            },
            Staff::Percussion(lines) => StaffSpec::Percussion { lines },
            Tablature(clef, tuning) => StaffSpec::Tablature {
                clef: clef.to_owned(),
                tuning: tuning.to_owned(),
                notation: true,
            },
            Vocal(clef) => StaffSpec::Vocal {
                clef: clef.to_owned(),
                lyrics: true,
            },
        };
        InstrumentSpec {
            id: self.id.to_owned(),
            kind: Some(self.id.to_owned()),
            name: self.name.to_owned(),
            short_name: self.short.to_owned(),
            count: 1,
            combine: Combine::Separate,
            role: self.role,
            divisi: 0,
            doubles: Vec::new(),
            transposition: self.transposition.map(str::to_owned),
            staff,
            reference: None,
            midi_instrument: self.midi.map(str::to_owned),
            part: true,
        }
    }
}

/// Every catalogue entry, in score order within each family.
#[must_use]
pub fn catalog() -> Vec<CatalogInstrument> {
    ENTRIES
        .iter()
        .map(|entry| CatalogInstrument {
            id: entry.id,
            family: entry.family,
            spec: entry.instrument(),
        })
        .collect()
}

/// The catalogue entry `id`, as a fresh instrument.
#[must_use]
pub fn catalog_instrument(id: &str) -> Option<InstrumentSpec> {
    ENTRIES
        .iter()
        .find(|entry| entry.id == id)
        .map(Entry::instrument)
}

/// One named starting point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preset {
    /// Its id, as `lilyforge project generate --preset` takes it.
    pub id: &'static str,
    /// Its display name.
    pub name: &'static str,
    /// A one-line description.
    pub description: &'static str,
    /// The specification it starts from.
    pub spec: EnsembleSpec,
}

/// Every preset, in a fixed order.
#[must_use]
pub fn presets() -> Vec<Preset> {
    vec![
        Preset {
            id: "orchestra",
            name: "Orchestra",
            description: "Paired winds, four horns, brass, timpani, percussion, harp and divided \
                          strings, with a study score and parts",
            spec: orchestra(),
        },
        Preset {
            id: "string-quartet",
            name: "String quartet",
            description: "Two violins, viola and cello in a bracket, with parts",
            spec: string_quartet(),
        },
        Preset {
            id: "wind-quintet",
            name: "Wind quintet",
            description: "Flute, oboe, clarinet in B♭, horn in F and bassoon, with parts",
            spec: wind_quintet(),
        },
        Preset {
            id: "satb-piano",
            name: "SATB choir and piano",
            description: "Four voices with lyrics in a choir staff, and a piano",
            spec: satb_piano(),
        },
        Preset {
            id: "jazz-combo",
            name: "Jazz combo",
            description: "Trumpet, tenor saxophone, guitar and bass with tablature, and drums",
            spec: jazz_combo(),
        },
    ]
}

/// The preset `id`'s specification.
#[must_use]
pub fn preset(id: &str) -> Option<EnsembleSpec> {
    presets()
        .into_iter()
        .find(|preset| preset.id == id)
        .map(|preset| preset.spec)
}

fn instrument(kind: &str) -> InstrumentSpec {
    catalog_instrument(kind).unwrap_or_else(|| InstrumentSpec {
        id: kind.to_owned(),
        kind: None,
        name: kind.to_owned(),
        short_name: String::new(),
        count: 1,
        combine: Combine::Separate,
        role: Role::Solo,
        divisi: 0,
        doubles: Vec::new(),
        transposition: None,
        staff: StaffSpec::default(),
        reference: None,
        midi_instrument: None,
        part: true,
    })
}

fn with_id(mut spec: InstrumentSpec, id: &str, name: &str, short: &str) -> InstrumentSpec {
    id.clone_into(&mut spec.id);
    name.clone_into(&mut spec.name);
    short.clone_into(&mut spec.short_name);
    spec
}

fn players(mut spec: InstrumentSpec, count: u8, combine: Combine) -> InstrumentSpec {
    spec.count = count;
    spec.combine = combine;
    spec
}

fn group(id: &str, kind: GroupKind, name: &str, members: &[&str]) -> GroupSpec {
    GroupSpec {
        id: id.to_owned(),
        kind,
        name: name.to_owned(),
        members: members.iter().map(|member| (*member).to_owned()).collect(),
    }
}

fn base(title: &str) -> EnsembleSpec {
    EnsembleSpec {
        project: ProjectInfo {
            title: title.to_owned(),
            ..ProjectInfo::default()
        },
        ..EnsembleSpec::default()
    }
}

fn orchestra() -> EnsembleSpec {
    let mut violin_one = with_id(instrument("violin"), "violin-1", "Violin I", "Vln. I");
    violin_one.divisi = 2;
    let violin_two = with_id(instrument("violin"), "violin-2", "Violin II", "Vln. II");
    let mut spec = base("Orchestra");
    spec.instruments = vec![
        players(instrument("flute"), 2, Combine::PartCombine),
        players(instrument("oboe"), 2, Combine::PartCombine),
        players(instrument("clarinet-bb"), 2, Combine::PartCombine),
        players(instrument("bassoon"), 2, Combine::PartCombine),
        players(instrument("horn-f"), 4, Combine::Separate),
        players(instrument("trumpet-bb"), 2, Combine::PartCombine),
        players(instrument("trombone"), 2, Combine::Separate),
        instrument("tuba"),
        instrument("timpani"),
        instrument("percussion"),
        instrument("harp"),
        violin_one,
        violin_two,
        instrument("viola"),
        instrument("cello"),
        instrument("contrabass"),
    ];
    spec.groups = vec![
        group(
            "woodwinds",
            GroupKind::Bracket,
            "",
            &["flute", "oboe", "clarinet-bb", "bassoon"],
        ),
        group(
            "brass",
            GroupKind::Bracket,
            "",
            &["horn-f", "trumpet-bb", "trombone", "tuba"],
        ),
        group("violins", GroupKind::Brace, "", &["violin-1", "violin-2"]),
        group(
            "strings",
            GroupKind::Bracket,
            "",
            &["violins", "viola", "cello", "contrabass"],
        ),
    ];
    spec.targets = TargetsSpec {
        full_score: super::spec::ScoreTarget {
            paper: Paper {
                size: "a3".to_owned(),
                orientation: Orientation::Portrait,
            },
            ..super::spec::ScoreTarget::full_score()
        },
        study_score: super::spec::ScoreTarget {
            enabled: true,
            ..super::spec::ScoreTarget::study_score()
        },
        ..TargetsSpec::default()
    };
    spec
}

fn string_quartet() -> EnsembleSpec {
    let solo = |mut spec: InstrumentSpec| {
        spec.role = Role::Solo;
        spec
    };
    let mut spec = base("String Quartet");
    spec.instruments = vec![
        solo(with_id(
            instrument("violin"),
            "violin-1",
            "Violin I",
            "Vln. I",
        )),
        solo(with_id(
            instrument("violin"),
            "violin-2",
            "Violin II",
            "Vln. II",
        )),
        solo(instrument("viola")),
        solo(instrument("cello")),
    ];
    spec.groups = vec![group(
        "quartet",
        GroupKind::Bracket,
        "",
        &["violin-1", "violin-2", "viola", "cello"],
    )];
    spec
}

fn wind_quintet() -> EnsembleSpec {
    let mut spec = base("Wind Quintet");
    spec.instruments = vec![
        instrument("flute"),
        instrument("oboe"),
        instrument("clarinet-bb"),
        instrument("horn-f"),
        instrument("bassoon"),
    ];
    spec.groups = vec![group(
        "quintet",
        GroupKind::Bracket,
        "",
        &["flute", "oboe", "clarinet-bb", "horn-f", "bassoon"],
    )];
    spec
}

fn satb_piano() -> EnsembleSpec {
    let mut spec = base("Anthem");
    let mut piano = instrument("piano");
    piano.part = false;
    spec.instruments = vec![
        instrument("soprano"),
        instrument("alto"),
        instrument("tenor"),
        instrument("bass"),
        piano,
    ];
    spec.groups = vec![group(
        "choir",
        GroupKind::Choir,
        "",
        &["soprano", "alto", "tenor", "bass"],
    )];
    spec
}

fn jazz_combo() -> EnsembleSpec {
    let mut spec = base("Tune");
    spec.layout = FileLayout::SharedMusic;
    let mut drums = with_id(instrument("percussion"), "drums", "Drums", "Dr.");
    drums.kind = Some("percussion".to_owned());
    spec.instruments = vec![
        instrument("trumpet-bb"),
        instrument("tenor-sax"),
        instrument("guitar"),
        instrument("bass-guitar"),
        drums,
    ];
    spec.groups = vec![
        group(
            "horns",
            GroupKind::Bracket,
            "",
            &["trumpet-bb", "tenor-sax"],
        ),
        group(
            "rhythm",
            GroupKind::None,
            "",
            &["guitar", "bass-guitar", "drums"],
        ),
    ];
    spec
}

/// Every clef name the generator accepts, with the reference pitch (nederlands, absolute) a
/// `\relative` or `\fixed` block under it starts from.
pub const CLEFS: &[(&str, &str)] = &[
    ("treble", "c''"),
    ("violin", "c''"),
    ("G", "c''"),
    ("french", "c''"),
    ("soprano", "c''"),
    ("mezzosoprano", "c'"),
    ("alto", "c'"),
    ("C", "c'"),
    ("tenor", "c'"),
    ("baritone", "c"),
    ("varbaritone", "c"),
    ("bass", "c"),
    ("F", "c"),
    ("subbass", "c"),
    ("treble_8", "c'"),
    ("treble^8", "c'''"),
    ("G_8", "c'"),
    ("bass_8", "c,"),
    ("bass^8", "c'"),
];

/// The predefined string tunings of `ly/string-tunings-init.ly`, without their `-tuning` suffix,
/// present in every release from 2.24 on.
pub const TUNINGS: &[&str] = &[
    "guitar",
    "guitar-seven-string",
    "guitar-drop-d",
    "guitar-drop-c",
    "guitar-open-g",
    "guitar-open-d",
    "guitar-dadgad",
    "guitar-lute",
    "bass",
    "bass-four-string",
    "bass-drop-d",
    "bass-five-string",
    "bass-six-string",
    "mandolin",
    "banjo-open-g",
    "banjo-c",
    "banjo-modal",
    "banjo-open-d",
    "banjo-open-dm",
    "banjo-double-c",
    "banjo-double-d",
    "ukulele",
    "ukulele-d",
    "tenor-ukulele",
    "baritone-ukulele",
    "violin",
    "viola",
    "cello",
    "double-bass",
];

/// The paper names of `scm/lily/paper.scm`'s `paper-alist` that name a page (not a margin), as
/// of 2.24.
#[rustfmt::skip]
pub const PAPER_SIZES: &[&str] = &[
    "a0", "a1", "a2", "a3", "a4", "a5", "a6", "a7", "a8", "a9", "a10", "2a0", "4a0", "b0", "b1",
    "b2", "b3", "b4", "b5", "b6", "b7", "b8", "b9", "b10", "c0", "c1", "c2", "c3", "c4", "c5",
    "c6", "c7", "c8", "c9", "c10", "junior-legal", "legal", "ledger", "letter", "tabloid",
    "11x17", "17x11", "government-letter", "government-legal", "philippine-legal", "ansi a",
    "ansi b",
];

/// The instrument names of `scm/lily/midi.scm`'s `instrument-names-alist`, as of 2.24.
#[rustfmt::skip]
pub const MIDI_INSTRUMENTS: &[&str] = &[
    "acoustic grand", "bright acoustic", "electric grand", "honky-tonk", "electric piano 1",
    "electric piano 2", "harpsichord", "clav", "celesta", "glockenspiel", "music box",
    "vibraphone", "marimba", "xylophone", "tubular bells", "dulcimer", "drawbar organ",
    "percussive organ", "rock organ", "church organ", "reed organ", "accordion", "harmonica",
    "concertina", "acoustic guitar (nylon)", "acoustic guitar (steel)", "electric guitar (jazz)",
    "electric guitar (clean)", "electric guitar (muted)", "overdriven guitar", "distorted guitar",
    "guitar harmonics", "acoustic bass", "electric bass (finger)", "electric bass (pick)",
    "fretless bass", "slap bass 1", "slap bass 2", "synth bass 1", "synth bass 2", "violin",
    "viola", "cello", "contrabass", "tremolo strings", "pizzicato strings", "orchestral harp",
    "timpani", "string ensemble 1", "string ensemble 2", "synthstrings 1", "synthstrings 2",
    "choir aahs", "voice oohs", "synth voice", "orchestra hit", "trumpet", "trombone", "tuba",
    "muted trumpet", "french horn", "brass section", "synthbrass 1", "synthbrass 2",
    "soprano sax", "alto sax", "tenor sax", "baritone sax", "oboe", "english horn", "bassoon",
    "clarinet", "piccolo", "flute", "recorder", "pan flute", "blown bottle", "shakuhachi",
    "whistle", "ocarina", "lead 1 (square)", "lead 2 (sawtooth)", "lead 3 (calliope)",
    "lead 4 (chiff)", "lead 5 (charang)", "lead 6 (voice)", "lead 7 (fifths)",
    "lead 8 (bass+lead)", "pad 1 (new age)", "pad 2 (warm)", "pad 3 (polysynth)",
    "pad 4 (choir)", "pad 5 (bowed)", "pad 6 (metallic)", "pad 7 (halo)", "pad 8 (sweep)",
    "fx 1 (rain)", "fx 2 (soundtrack)", "fx 3 (crystal)", "fx 4 (atmosphere)",
    "fx 5 (brightness)", "fx 6 (goblins)", "fx 7 (echoes)", "fx 8 (sci-fi)", "sitar", "banjo",
    "shamisen", "koto", "kalimba", "bagpipe", "fiddle", "shanai", "tinkle bell", "agogo",
    "steel drums", "woodblock", "taiko drum", "melodic tom", "synth drum", "reverse cymbal",
    "guitar fret noise", "breath noise", "seashore", "bird tweet", "telephone ring",
    "helicopter", "applause", "gunshot",
];
