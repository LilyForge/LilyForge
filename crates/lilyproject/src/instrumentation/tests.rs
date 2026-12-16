// SPDX-License-Identifier: MIT OR Apache-2.0

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lilycore::cancel::CancellationToken;
use lilycore::vfs::{Vfs, VfsPath};

use super::*;
use crate::manifest::TargetRole;
use crate::model::{OpenOptions, Project};

fn generated(spec: &EnsembleSpec) -> GeneratedProject {
    generate(
        spec,
        &GenerateOptions {
            name_fallback: "project".to_owned(),
            save_spec: false,
        },
    )
    .unwrap_or_else(|problems| panic!("{problems:#?}"))
}

fn file<'p>(project: &'p GeneratedProject, path: &str) -> &'p str {
    &project
        .files
        .iter()
        .find(|file| file.path == path)
        .unwrap_or_else(|| {
            let paths: Vec<&str> = project
                .files
                .iter()
                .map(|file| file.path.as_str())
                .collect();
            panic!("no {path} among {paths:?}")
        })
        .contents
}

fn spec_of(kinds: &[&str]) -> EnsembleSpec {
    EnsembleSpec {
        instruments: kinds
            .iter()
            .map(|kind| catalog_instrument(kind).expect("in the catalogue"))
            .collect(),
        ..EnsembleSpec::default()
    }
}

fn codes_of(problems: &[SpecProblem]) -> Vec<(&str, &str)> {
    problems
        .iter()
        .map(|problem| (problem.code.as_str(), problem.path.as_str()))
        .collect()
}

#[test]
fn every_preset_resolves_with_no_problem_at_all() {
    for preset in presets() {
        assert_eq!(validate(&preset.spec), Vec::new(), "{}", preset.id);
        let project = generated(&preset.spec);
        assert_eq!(project.targets.first().map(|t| t.default), Some(true));
        assert_eq!(project.targets.iter().filter(|t| t.default).count(), 1);
    }
}

#[test]
fn every_catalogue_instrument_generates_on_its_own() {
    for entry in catalog() {
        assert!(names::is_valid_id(entry.id), "{}", entry.id);
        let mut spec = EnsembleSpec::default();
        spec.instruments.push(entry.spec.clone());
        spec.targets.study_score.enabled = true;
        let problems = validate(&spec);
        assert!(problems.is_empty(), "{}: {problems:#?}", entry.id);
        generated(&spec);
    }
}

#[test]
fn a_specification_round_trips_through_toml_and_json() {
    for preset in presets() {
        let toml = preset.spec.to_toml().unwrap();
        assert_eq!(
            EnsembleSpec::from_toml(&toml).unwrap(),
            preset.spec,
            "{}",
            preset.id
        );
        let json = serde_json::to_string(&preset.spec).unwrap();
        assert_eq!(
            EnsembleSpec::from_json(&json).unwrap(),
            preset.spec,
            "{}",
            preset.id
        );
    }
}

#[test]
fn a_file_this_build_cannot_read_is_refused_by_name() {
    let newer = EnsembleSpec::from_toml("spec-version = 2\n").unwrap_err();
    assert!(
        matches!(newer, SpecReadError::NewerVersion { found: 2 }),
        "{newer}"
    );
    assert!(newer.to_string().contains("update LilyForge"));

    let missing = EnsembleSpec::from_json("{}").unwrap_err();
    assert!(matches!(missing, SpecReadError::MissingVersion));

    let unknown = EnsembleSpec::from_toml(
        "spec-version = 1\n[[instruments]]\nid = \"flute\"\nname = \"Flute\"\ntranspose = \"bes\"\n",
    )
    .unwrap_err();
    assert!(matches!(unknown, SpecReadError::Malformed { .. }));
    assert!(unknown.to_string().contains("transpose"), "{unknown}");

    let minimal = EnsembleSpec::from_toml(
        "spec-version = 1\n[[instruments]]\nid = \"flute\"\nname = \"Flute\"\n",
    )
    .unwrap();
    assert_eq!(minimal.music, MusicSettings::default());
    assert_eq!(minimal.instruments[0].staff, StaffSpec::default());
    assert!(minimal.instruments[0].part);
}

#[test]
fn every_problem_names_its_field_with_a_stable_code() {
    let mut spec = spec_of(&["flute", "clarinet-bb", "violin"]);
    spec.music.lilypond_version = "2.22.1".to_owned();
    spec.music.time = "5/6".to_owned();
    spec.instruments[0].id = "Flute".to_owned();
    spec.instruments[1].transposition = Some("h".to_owned());
    spec.instruments[1].count = 3;
    spec.instruments[1].combine = Combine::PartCombine;
    spec.instruments[2].role = Role::Solo;
    spec.instruments[2].divisi = 2;
    spec.instruments[2].staff = StaffSpec::Single {
        clef: "treble_15".to_owned(),
    };
    spec.instruments[2].midi_instrument = Some("stradivarius".to_owned());
    spec.targets.parts.paper.size = "a13".to_owned();
    spec.layout = FileLayout::SingleFile;

    let problems = validate(&spec);
    let codes = codes_of(&problems);
    for expected in [
        ("spec.lilypond.too-old", "music.lilypond-version"),
        ("spec.time.invalid", "music.time"),
        ("spec.id.invalid", "instruments[0].id"),
        ("spec.combine.count", "instruments[1].combine"),
        ("spec.divisi.solo", "instruments[2].divisi"),
        ("spec.clef.unknown", "instruments[2].staff.clef"),
        ("spec.midi.unknown", "instruments[2].midi-instrument"),
        ("spec.paper.unknown", "targets.parts.paper.size"),
        ("spec.layout.single-file", "layout"),
    ] {
        assert!(codes.contains(&expected), "{expected:?} not in {codes:#?}");
    }
    assert!(problems.iter().all(|problem| !problem.message.is_empty()));

    // With a release to spell against, a bad pitch and an unknown language are found too.
    spec.music.lilypond_version = "2.24.0".to_owned();
    spec.music.language = "klingon".to_owned();
    let problems = validate(&spec);
    let codes = codes_of(&problems);
    assert!(codes.contains(&("spec.pitch.invalid", "instruments[1].transposition")));
    assert!(codes.contains(&("spec.language.unknown", "music.language")));
    let language = problems
        .iter()
        .find(|p| p.code == "spec.language.unknown")
        .unwrap();
    assert!(
        language.message.contains("italiano"),
        "{}",
        language.message
    );
}

#[test]
fn groups_and_order_are_checked_before_anything_is_placed() {
    let mut spec = spec_of(&["flute", "oboe", "violin"]);
    spec.groups = vec![
        GroupSpec {
            id: "a".to_owned(),
            kind: GroupKind::Bracket,
            name: String::new(),
            members: vec!["b".to_owned(), "flute".to_owned()],
        },
        GroupSpec {
            id: "b".to_owned(),
            kind: GroupKind::Bracket,
            name: String::new(),
            members: vec!["a".to_owned(), "flute".to_owned(), "cello".to_owned()],
        },
    ];
    let codes_found = validate(&spec);
    let codes = codes_of(&codes_found);
    assert!(codes.contains(&("spec.group.member-repeated", "groups[1].members[1]")));
    assert!(codes.contains(&("spec.group.member-unknown", "groups[1].members[2]")));

    // A cycle with nothing else wrong is refused rather than walked forever.
    spec.groups[1].members = vec!["a".to_owned()];
    let problems = validate(&spec);
    assert!(
        problems.iter().any(|p| p.code == "spec.group.cycle"),
        "{problems:#?}"
    );

    spec.groups = vec![GroupSpec {
        id: "winds".to_owned(),
        kind: GroupKind::Bracket,
        name: String::new(),
        members: vec!["flute".to_owned(), "oboe".to_owned()],
    }];
    spec.order = vec!["violin".to_owned(), "flute".to_owned()];
    let problems = validate(&spec);
    let codes = codes_of(&problems);
    assert!(codes.contains(&("spec.order.nested", "order[1]")));
    assert!(codes.contains(&("spec.order.incomplete", "order")));
}

#[test]
fn declaration_order_places_each_group_where_its_first_instrument_is() {
    let mut spec = spec_of(&["timpani", "flute", "violin", "oboe"]);
    spec.groups = vec![GroupSpec {
        id: "winds".to_owned(),
        kind: GroupKind::Bracket,
        name: String::new(),
        members: vec!["oboe".to_owned(), "flute".to_owned()],
    }];
    let resolved = resolve(&spec).unwrap();
    assert_eq!(
        resolved.tree,
        vec![
            ScoreNode::Instrument(0),
            ScoreNode::Group(0, vec![ScoreNode::Instrument(3), ScoreNode::Instrument(1)]),
            ScoreNode::Instrument(2),
        ]
    );

    spec.order = vec![
        "violin".to_owned(),
        "winds".to_owned(),
        "timpani".to_owned(),
    ];
    let score = file(&generated(&spec), "score.ly").to_owned();
    let position = |needle: &str| score.find(needle).unwrap_or_else(|| panic!("{needle}"));
    assert!(position("\"violin\"") < position("\"winds\""));
    assert!(position("\"oboe\"") < position("\"flute\""));
    assert!(position("\"flute\"") < position("\"timpani\""));
}

#[test]
fn identifiers_that_would_collide_are_refused() {
    let mut spec = spec_of(&["violin", "violin"]);
    spec.instruments[0].count = 2;
    spec.instruments[1].id = "violin-1".to_owned();
    let problems = validate(&spec);
    assert!(
        problems
            .iter()
            .any(|p| p.code == "spec.names.collision" && p.message.contains("violinOneMusic")),
        "{problems:#?}"
    );
}

#[test]
fn a_transposition_belongs_to_the_staff_and_the_key_to_the_variable() {
    let mut spec = spec_of(&["clarinet-bb", "piccolo"]);
    spec.music.key_tonic = "ees".to_owned();
    spec.targets.study_score.enabled = true;
    let project = generated(&spec);

    let clarinet = file(&project, "music/clarinet-bb.ily");
    assert!(
        clarinet.contains("\\transpose bes c' \\global"),
        "{clarinet}"
    );
    assert!(!clarinet.contains("  \\transposition"), "{clarinet}");
    assert!(file(&project, "music/global.ily").contains("\\key es \\major"));

    let score = file(&project, "score.ly");
    assert!(
        score.contains("\\transposition bes\n      \\clarinetBbMusic"),
        "{score}"
    );

    // The study score is at concert pitch: the clarinet is transposed back and carries no
    // `\transposition`, which `\transpose` would not undo; the piccolo's octave stays written.
    let study = file(&project, "study-score.ly");
    assert!(
        study.contains("} \\transpose c' bes \\clarinetBbMusic"),
        "{study}"
    );
    assert!(!study.contains("\\transposition bes"), "{study}");
    assert!(study.contains("\\transposition c''"), "{study}");
    let piccolo = file(&project, "music/piccolo.ily");
    assert!(
        piccolo.contains("  \\global\n"),
        "an octave transposition needs no key: {piccolo}"
    );

    let part = file(&project, "parts/clarinet-bb.ly");
    assert!(
        part.contains("\\new Staff {\n    \\transposition bes\n    \\clarinetBbMusic\n  }"),
        "{part}"
    );
    assert!(part.contains("skipBars = ##t"), "{part}");
}

#[test]
fn the_output_language_spells_every_pitch() {
    let mut spec = spec_of(&["clarinet-bb", "cello"]);
    spec.music.language = "italiano".to_owned();
    spec.music.key_tonic = "fis".to_owned();
    spec.music.key_mode = KeyMode::Minor;
    spec.music.pitch_entry = PitchEntry::Fixed;
    let project = generated(&spec);
    let clarinet = file(&project, "music/clarinet-bb.ily");
    assert!(clarinet.contains("\\language \"italiano\""), "{clarinet}");
    assert!(clarinet.contains("= \\fixed do'' {"), "{clarinet}");
    assert!(
        clarinet.contains("\\transpose sib do' \\global"),
        "{clarinet}"
    );
    assert!(file(&project, "music/global.ily").contains("\\key fad \\minor"));
    assert!(file(&project, "score.ly").contains("\\transposition sib"));
    assert!(file(&project, "music/cello.ily").contains("= \\fixed do {"));

    spec.music.language = "deutsch".to_owned();
    spec.music.pitch_entry = PitchEntry::Absolute;
    let project = generated(&spec);
    let clarinet = file(&project, "music/clarinet-bb.ily");
    assert!(clarinet.contains("clarinetBbMusic = {"), "{clarinet}");
    assert!(clarinet.contains("\\transpose b c' \\global"), "{clarinet}");
    assert!(file(&project, "music/global.ily").contains("\\key fis \\minor"));
}

#[test]
fn one_empty_bar_fills_any_time_signature() {
    for (time, rest) in [
        ("4/4", "R1\n"),
        ("2/2", "R1\n"),
        ("3/4", "R2.\n"),
        ("6/8", "R2.\n"),
        ("3/8", "R4.\n"),
        ("2/4", "R2\n"),
        ("5/4", "R1*5/4\n"),
        ("7/8", "R1*7/8\n"),
    ] {
        let mut spec = spec_of(&["flute"]);
        spec.music.time = time.to_owned();
        let project = generated(&spec);
        assert!(file(&project, "music/flute.ily").contains(rest), "{time}");
        assert!(file(&project, "music/global.ily").contains(&format!("\\time {time}")));
    }
}

#[test]
fn every_layout_distributes_the_same_music() {
    let mut spec = spec_of(&["flute", "piano"]);
    let paths = |project: &GeneratedProject| -> Vec<String> {
        project.files.iter().map(|file| file.path.clone()).collect()
    };

    let per_instrument = generated(&spec);
    assert_eq!(
        paths(&per_instrument),
        [
            "lilyforge.toml",
            "score.ly",
            "parts/flute.ly",
            "parts/piano.ly",
            "music/global.ily",
            "music/flute.ily",
            "music/piano.ily",
        ]
    );
    assert!(file(&per_instrument, "parts/piano.ly").contains("\\include \"../music/piano.ily\""));
    assert!(!file(&per_instrument, "parts/piano.ly").contains("flute.ily"));

    spec.layout = FileLayout::SharedMusic;
    let shared = generated(&spec);
    assert_eq!(
        paths(&shared),
        [
            "lilyforge.toml",
            "score.ly",
            "parts/flute.ly",
            "parts/piano.ly",
            "music.ily"
        ]
    );
    let music = file(&shared, "music.ily");
    assert!(music.contains("% Flute\nfluteMusic"), "{music}");
    assert!(music.contains("% Piano\npianoUpperMusic"), "{music}");

    spec.layout = FileLayout::SingleFile;
    spec.targets.parts.enabled = false;
    let single = generated(&spec);
    assert_eq!(paths(&single), ["lilyforge.toml", "score.ly"]);
    let score = file(&single, "score.ly");
    assert!(!score.contains("\\include"));
    assert!(score.find("global = {").unwrap() < score.find("\\score {").unwrap());
}

#[test]
fn a_house_style_is_included_relative_to_each_entry_file() {
    let mut spec = spec_of(&["oboe"]);
    spec.house_style = Some(HouseStyle::Generate);
    let project = generated(&spec);
    assert!(file(&project, "score.ly").contains("\\include \"style/house-style.ily\""));
    assert!(file(&project, "parts/oboe.ly").contains("\\include \"../style/house-style.ily\""));
    assert!(file(&project, HOUSE_STYLE_PATH).contains("\\layout {"));

    spec.house_style = Some(HouseStyle::Include {
        path: "../shared/house.ily".to_owned(),
    });
    let project = generated(&spec);
    assert!(file(&project, "score.ly").contains("\\include \"../shared/house.ily\""));
    assert!(file(&project, "parts/oboe.ly").contains("\\include \"../../shared/house.ily\""));
    assert!(project
        .files
        .iter()
        .all(|file| file.path != HOUSE_STYLE_PATH));

    spec.house_style = Some(HouseStyle::Include {
        path: "/Users/me/house.ily".to_owned(),
    });
    let project = generated(&spec);
    assert!(file(&project, "parts/oboe.ly").contains("\\include \"/Users/me/house.ily\""));
    assert_eq!(project.warnings[0].code, "spec.house-style.absolute");
}

#[test]
fn text_is_escaped_and_never_breaks_a_string() {
    let mut spec = spec_of(&["flute"]);
    spec.project.title = "Sonata \"Il \\ Cardellino\"".to_owned();
    let project = generated(&spec);
    assert!(file(&project, "score.ly").contains(r#"title = "Sonata \"Il \\ Cardellino\"""#));

    spec.project.title = "two\nlines".to_owned();
    assert_eq!(validate(&spec)[0].code, "spec.text.control");
}

#[test]
fn every_generated_source_parses_cleanly_and_is_already_formatted() {
    let mut specs: Vec<(String, EnsembleSpec)> = presets()
        .into_iter()
        .map(|preset| (preset.id.to_owned(), preset.spec))
        .collect();
    for (layout, entry, language) in [
        (FileLayout::SharedMusic, PitchEntry::Fixed, "english"),
        (FileLayout::PerInstrument, PitchEntry::Absolute, "italiano"),
    ] {
        let mut spec = presets().remove(0).spec;
        spec.layout = layout;
        spec.music.pitch_entry = entry;
        spec.music.language = language.to_owned();
        spec.house_style = Some(HouseStyle::Generate);
        spec.targets.full_score.pitch = ScorePitch::Concert;
        specs.push((format!("orchestra/{language}"), spec));
    }
    let options = lilyparse::fmt::FormatOptions::default();
    for (name, spec) in specs {
        for generated_file in generated(&spec).files {
            let extension = std::path::Path::new(&generated_file.path).extension();
            if !extension.is_some_and(|extension| extension == "ly" || extension == "ily") {
                continue;
            }
            let text = lilycore::text::Text::from_str(&generated_file.contents).unwrap();
            let parse = lilyparse::parse(&text);
            assert!(
                parse.errors().is_empty(),
                "{name}/{}: {:#?}\n{}",
                generated_file.path,
                parse.errors(),
                generated_file.contents
            );
            let formatted = lilyparse::fmt::format(&parse, &options);
            assert_eq!(
                formatted, generated_file.contents,
                "{name}/{} is not what `lilyforge fmt` writes",
                generated_file.path
            );
            // The language server parses with the release's builtins, which know every music
            // function's arity; its formatting must agree.
            let db = lilyparse::builtins::BuiltinDb::for_version(
                lilyparse::builtins::BuiltinDbVersion::parse(&spec.music.lilypond_version).unwrap(),
            )
            .unwrap();
            let parse = lilyparse::parse_with_builtins(&text, Some(db));
            assert!(parse.errors().is_empty(), "{name}/{}", generated_file.path);
            assert_eq!(
                lilyparse::fmt::format(&parse, &options),
                generated_file.contents,
                "{name}/{} is not what the language server formats",
                generated_file.path
            );
        }
    }
}

#[test]
fn the_generated_manifest_opens_as_a_project_with_its_targets_resolved() {
    let mut spec = preset("orchestra").unwrap();
    spec.project.composer = "A. Composer".to_owned();
    let project = generate(
        &spec,
        &GenerateOptions {
            name_fallback: "symphony".to_owned(),
            save_spec: true,
        },
    )
    .unwrap();
    assert!(project.files.iter().any(|file| file.path == SPEC_FILE_NAME));
    let saved = EnsembleSpec::from_toml(file(&project, SPEC_FILE_NAME)).unwrap();
    assert_eq!(saved, spec);

    let (mut vfs, fs) = Vfs::in_memory();
    let root = VfsPath::new("/scores/symphony").unwrap();
    for generated_file in &project.files {
        fs.insert_str(
            root.join(generated_file.path.as_str()).unwrap(),
            &generated_file.contents,
        );
    }
    let (opened, diagnostics) = Project::open(
        &root,
        &mut vfs,
        &OpenOptions::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert!(diagnostics.is_empty(), "{diagnostics:#?}");
    assert!(!opened.manifest().is_synthetic());
    assert_eq!(opened.manifest().name(), "symphony");
    assert_eq!(opened.manifest().composer(), Some("A. Composer"));
    assert_eq!(
        opened.manifest().lilypond_requirement().to_string(),
        ">=2.24.0"
    );

    let targets = crate::target::targets(&opened);
    assert_eq!(targets.len(), project.targets.len());
    let default = crate::target::default_target(&opened).unwrap();
    assert_eq!(default.id.entry().as_str(), "score.ly");
    assert_eq!(default.role, Some(TargetRole::Score));
    assert!(targets.iter().all(|target| target.unavailable.is_empty()));
    let parts = targets
        .iter()
        .filter(|target| target.role == Some(TargetRole::Part));
    assert_eq!(parts.count(), 25);
    let study = targets
        .iter()
        .find(|t| t.id.entry().as_str() == "study-score.ly")
        .unwrap();
    assert_eq!(study.role, Some(TargetRole::StudyScore));
    assert_eq!(study.name, "Study score");
}

// --- creation --------------------------------------------------------------------------------

fn destination(root: &tempfile::TempDir, name: &str) -> VfsPath {
    VfsPath::new(camino::Utf8Path::from_path(&root.path().join(name)).unwrap()).unwrap()
}

fn entries(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_project_is_created_whole_with_nothing_left_beside_it() {
    let root = tempfile::tempdir().unwrap();
    let project = generated(&spec_of(&["flute", "piano"]));
    let into = destination(&root, "sonata");
    let written = create_project(&project, &into).unwrap();
    assert_eq!(written.len(), project.files.len());
    for generated_file in &project.files {
        let on_disk =
            std::fs::read_to_string(root.path().join("sonata").join(&generated_file.path)).unwrap();
        assert_eq!(on_disk, generated_file.contents);
    }
    assert_eq!(entries(root.path()), ["sonata"]);

    // An existing empty folder is a valid destination too.
    std::fs::create_dir(root.path().join("empty")).unwrap();
    create_project(&project, &destination(&root, "empty")).unwrap();
    assert!(root.path().join("empty/score.ly").is_file());
}

#[test]
fn a_destination_that_is_not_free_is_refused_and_untouched() {
    let root = tempfile::tempdir().unwrap();
    let project = generated(&spec_of(&["flute"]));

    std::fs::create_dir(root.path().join("taken")).unwrap();
    std::fs::write(root.path().join("taken/notes.txt"), "mine").unwrap();
    let error = create_project(&project, &destination(&root, "taken")).unwrap_err();
    assert_eq!(error.code(), "project.create.not-empty");
    assert_eq!(entries(&root.path().join("taken")), ["notes.txt"]);
    assert!(check_destination(&destination(&root, "taken")).is_err());

    std::fs::write(root.path().join("file"), "x").unwrap();
    let error = create_project(&project, &destination(&root, "file")).unwrap_err();
    assert_eq!(error.code(), "project.create.not-a-directory");

    let error = create_project(&project, &destination(&root, "missing/sonata")).unwrap_err();
    assert_eq!(error.code(), "project.create.parent-missing");

    assert!(check_destination(&destination(&root, "free")).is_ok());
    assert_eq!(entries(root.path()), ["file", "taken"]);
}

#[test]
fn a_failure_while_staging_leaves_neither_the_project_nor_the_staging() {
    let root = tempfile::tempdir().unwrap();
    let project = generated(&spec_of(&["flute", "oboe"]));
    create::FAIL_STAGING_AFTER.with(|cell| cell.set(Some(3)));
    let error = create_project(&project, &destination(&root, "sonata")).unwrap_err();
    create::FAIL_STAGING_AFTER.with(|cell| cell.set(None));
    assert_eq!(error.code(), "project.create.io");
    assert!(error.to_string().contains("nothing was written"));
    assert!(
        entries(root.path()).is_empty(),
        "{:?}",
        entries(root.path())
    );

    std::fs::create_dir(root.path().join("empty")).unwrap();
    create::FAIL_STAGING_AFTER.with(|cell| cell.set(Some(0)));
    create_project(&project, &destination(&root, "empty")).unwrap_err();
    create::FAIL_STAGING_AFTER.with(|cell| cell.set(None));
    assert_eq!(entries(root.path()), ["empty"]);
    assert!(entries(&root.path().join("empty")).is_empty());
}

#[test]
fn a_destination_that_fills_while_staging_is_never_replaced() {
    let root = tempfile::tempdir().unwrap();
    let project = generated(&spec_of(&["flute"]));
    let appeared = root.path().join("sonata");
    create::BEFORE_RENAME.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || {
            std::fs::create_dir(&appeared).unwrap();
            std::fs::write(appeared.join("theirs.ly"), "{ c }").unwrap();
        }));
    });
    let error = create_project(&project, &destination(&root, "sonata")).unwrap_err();
    assert_eq!(error.code(), "project.create.not-empty");
    assert_eq!(entries(root.path()), ["sonata"]);
    assert_eq!(entries(&root.path().join("sonata")), ["theirs.ly"]);

    // The same race against a folder that was empty when checked.
    let into = root.path().join("was-empty");
    std::fs::create_dir(&into).unwrap();
    let filler = into.clone();
    create::BEFORE_RENAME.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || {
            std::fs::write(filler.join("theirs.ly"), "{ c }").unwrap();
        }));
    });
    let error = create_project(&project, &destination(&root, "was-empty")).unwrap_err();
    assert_eq!(error.code(), "project.create.not-empty");
    assert_eq!(entries(&into), ["theirs.ly"]);
    assert_eq!(entries(root.path()), ["sonata", "was-empty"]);
}

#[test]
fn a_generated_path_that_leaves_the_project_is_refused_before_writing() {
    let root = tempfile::tempdir().unwrap();
    let mut project = generated(&spec_of(&["flute"]));
    project.files[0].path = "../escape.ly".to_owned();
    let error = create_project(&project, &destination(&root, "sonata")).unwrap_err();
    assert_eq!(error.code(), "project.create.unsafe-path");
    assert!(entries(root.path()).is_empty());
}

/// `docs/instrumentation-spec.schema.json` is generated from the model it documents, so the two
/// cannot drift. `LILYFORGE_BLESS=1` rewrites it.
#[cfg(feature = "schema")]
#[test]
fn the_schema_document_is_the_model_s_own() {
    let schema = schemars::schema_for!(EnsembleSpec);
    let expected = format!("{}\n", serde_json::to_string_pretty(&schema).unwrap());
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/instrumentation-spec.schema.json");
    if std::env::var_os("LILYFORGE_BLESS").is_some() {
        std::fs::write(&path, &expected).unwrap();
    }
    let actual = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        actual == expected,
        "docs/instrumentation-spec.schema.json is stale; rerun with LILYFORGE_BLESS=1"
    );
}
