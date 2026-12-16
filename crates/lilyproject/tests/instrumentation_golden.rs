// SPDX-License-Identifier: MIT OR Apache-2.0

//! Generated projects, held to what a person reviewed.
//!
//! Each directory under `tests/instrumentation/` is a specification (`spec.toml`) and the exact
//! project it generates (`expected/`). The expected files are what a reviewer read against
//! `docs/PROJECT-GENERATION.md` §4's readability criteria; this test makes any change to them a
//! visible diff rather than a silent one. `LILYFORGE_BLESS=1` rewrites them — and, for fixtures
//! named after a preset, the specification too — after which the diff is what gets reviewed.
//!
//! The gated tests compile every entry file of every fixture with a real LilyPond and require no
//! warning at all, and check the two claims about pitch the generator makes that only LilyPond
//! can judge.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use lilyproject::instrumentation::{
    generate, preset, EnsembleSpec, GenerateOptions, GeneratedProject, ScorePitch, CLEFS,
    MIDI_INSTRUMENTS, PAPER_SIZES, TUNINGS,
};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/instrumentation")
}

fn bless() -> bool {
    std::env::var_os("LILYFORGE_BLESS").is_some()
}

fn fixture_names() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(fixtures())
        .unwrap()
        .filter_map(|entry| {
            let entry = entry.ok()?;
            entry
                .file_type()
                .ok()?
                .is_dir()
                .then(|| entry.file_name().to_string_lossy().into_owned())
        })
        .collect();
    names.sort();
    names
}

fn spec(name: &str) -> EnsembleSpec {
    let path = fixtures().join(name).join("spec.toml");
    if let Some(preset) = preset(name) {
        if bless() {
            let header =
                "# SPDX-License-Identifier: MIT OR Apache-2.0\n#\n# The preset of the same \
                          name, as `lilyforge project generate --preset` starts from it.\n\n";
            std::fs::write(&path, format!("{header}{}", preset.to_toml().unwrap())).unwrap();
        }
        let from_file = EnsembleSpec::from_toml(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            from_file, preset,
            "{name}/spec.toml is not the `{name}` preset"
        );
    }
    EnsembleSpec::from_toml(&std::fs::read_to_string(path).unwrap())
        .unwrap_or_else(|error| panic!("{name}/spec.toml: {error}"))
}

fn project(name: &str, spec: &EnsembleSpec) -> GeneratedProject {
    generate(
        spec,
        &GenerateOptions {
            name_fallback: name.to_owned(),
            save_spec: false,
        },
    )
    .unwrap_or_else(|problems| panic!("{name}: {problems:#?}"))
}

fn files_under(root: &Path) -> BTreeMap<String, String> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let relative = path.strip_prefix(root).unwrap();
                let key = relative
                    .components()
                    .map(|component| component.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                out.insert(key, std::fs::read_to_string(&path).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

#[test]
fn every_fixture_generates_exactly_what_was_reviewed() {
    let names = fixture_names();
    assert!(names.len() >= 4, "{names:?}");
    for name in names {
        let generated = project(&name, &spec(&name));
        let expected_dir = fixtures().join(&name).join("expected");
        if bless() {
            let _ = std::fs::remove_dir_all(&expected_dir);
            for file in &generated.files {
                let path = expected_dir.join(&file.path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, &file.contents).unwrap();
            }
        }
        let expected = files_under(&expected_dir);
        let actual: BTreeMap<String, String> = generated
            .files
            .iter()
            .map(|file| (file.path.clone(), file.contents.clone()))
            .collect();
        assert_eq!(
            expected.keys().collect::<Vec<_>>(),
            actual.keys().collect::<Vec<_>>(),
            "{name}: the generated file tree changed; rerun with LILYFORGE_BLESS=1 and review"
        );
        for (path, contents) in &actual {
            assert!(
                expected[path] == *contents,
                "{name}/{path} changed; rerun with LILYFORGE_BLESS=1 and review the diff"
            );
        }
    }
}

/// Compile `entry` (relative to `root`) from its own directory, as a bare `lilypond` would.
fn compile(binary: &Path, root: &Path, entry: &str, out: &Path) -> (bool, String) {
    let path = root.join(entry);
    let output = lilyfixtures::run_lilypond(
        Command::new(binary)
            .arg("--loglevel=WARNING")
            .arg("-o")
            .arg(out)
            .arg(path.file_name().unwrap())
            .current_dir(path.parent().unwrap()),
    )
    .expect("spawns lilypond");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn write_project(project: &GeneratedProject, root: &Path) {
    for file in &project.files {
        let path = root.join(&file.path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, &file.contents).unwrap();
    }
}

#[test]
fn every_entry_file_of_every_fixture_compiles_without_a_warning() {
    let Some(toolchain) = lilyfixtures::require_lilypond() else {
        return;
    };
    for name in fixture_names() {
        let generated = project(&name, &spec(&name));
        let dir = tempfile::tempdir().unwrap();
        write_project(&generated, dir.path());
        for target in &generated.targets {
            let out = dir.path().join("out").join(target.entry.replace('/', "-"));
            std::fs::create_dir_all(dir.path().join("out")).unwrap();
            let (success, stderr) = compile(
                toolchain.binary().as_std_path(),
                dir.path(),
                &target.entry,
                &out,
            );
            assert!(success, "{name}/{} failed:\n{stderr}", target.entry);
            assert!(
                stderr.trim().is_empty(),
                "{name}/{} warned:\n{stderr}",
                target.entry
            );
        }
    }
}

/// The note events of a MIDI file: every track's bytes after its header, which carry the notes,
/// without the file header's creator text naming the LilyPond version.
fn midi_tracks(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut tracks = Vec::new();
    let mut rest = bytes;
    while let Some(position) = rest.windows(4).position(|window| window == b"MTrk") {
        rest = &rest[position + 4..];
        let length = u32::from_be_bytes([rest[0], rest[1], rest[2], rest[3]]) as usize;
        tracks.push(rest[4..4 + length].to_vec());
        rest = &rest[4 + length..];
    }
    tracks
}

/// A concert-pitch score sounds what a transposed score sounds. `\transpose` does not change
/// `\transposition`, so this holds only because the generator puts `\transposition` on staves that
/// show written pitch and never inside a variable a concert score also reads: with it inside, the
/// clarinet in A and the horn in F of this fixture would sound a minor third and a fifth low.
#[test]
fn a_concert_pitch_score_sounds_exactly_like_a_transposed_one() {
    let Some(toolchain) = lilyfixtures::require_lilypond() else {
        return;
    };
    let mut tracks = Vec::new();
    for pitch in [ScorePitch::Transposed, ScorePitch::Concert] {
        let mut spec = spec("chamber");
        spec.targets.full_score.pitch = pitch;
        spec.targets.study_score.enabled = false;
        spec.targets.parts.enabled = false;
        // Real notes, so there is something to sound: the placeholder rests would compare equal
        // even if every pitch were wrong.
        let mut generated = project("chamber", &spec);
        let music = generated
            .files
            .iter_mut()
            .find(|file| file.path == "music.ily")
            .unwrap();
        music.contents = music.contents.replace("  R2.\n", "  do'4 mi' sol'\n");
        let dir = tempfile::tempdir().unwrap();
        write_project(&generated, dir.path());
        let out = dir.path().join("score");
        let (success, stderr) = compile(
            toolchain.binary().as_std_path(),
            dir.path(),
            "score.ly",
            &out,
        );
        assert!(success && stderr.trim().is_empty(), "{stderr}");
        let bytes = std::fs::read(dir.path().join("score.midi"))
            .or_else(|_| std::fs::read(dir.path().join("score.mid")))
            .unwrap();
        tracks.push(midi_tracks(&bytes));
    }
    assert!(tracks[0].len() >= 4, "{} tracks", tracks[0].len());
    assert_eq!(tracks[0], tracks[1]);
}

/// Every clef, string tuning, paper size and MIDI instrument name the validator accepts is one the
/// installed LilyPond knows — checked by LilyPond itself, which warns on each it does not.
#[test]
fn every_name_the_validator_accepts_is_one_lilypond_knows() {
    let Some(toolchain) = lilyfixtures::require_lilypond() else {
        return;
    };
    let scheme_list = |names: &[&str]| {
        names
            .iter()
            .map(|name| format!("\"{name}\""))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let mut clefs = String::new();
    for (clef, _) in CLEFS {
        write!(clefs, "\\clef \"{clef}\" c'4 ").unwrap();
    }
    let mut tunings = String::new();
    for tuning in TUNINGS {
        writeln!(
            tunings,
            "\\score {{ \\new TabStaff \\with {{ stringTunings = #{tuning}-tuning }} {{ r4 }} }}"
        )
        .unwrap();
    }
    let source = format!(
        "\\version \"2.24.0\"\n\
         #(for-each (lambda (name) (if (not (assoc name paper-alist)) (ly:warning \"unknown paper ~a\" name))) (list {papers}))\n\
         #(for-each (lambda (name) (if (not (assoc name instrument-names-alist)) (ly:warning \"unknown MIDI instrument ~a\" name))) (list {midi}))\n\
         \\score {{ \\new Staff {{ {clefs} }} }}\n{tunings}",
        papers = scheme_list(PAPER_SIZES),
        midi = scheme_list(MIDI_INSTRUMENTS),
    );
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("names.ly"), source).unwrap();
    let (success, stderr) = compile(
        toolchain.binary().as_std_path(),
        dir.path(),
        "names.ly",
        &dir.path().join("names"),
    );
    assert!(success, "{stderr}");
    assert!(stderr.trim().is_empty(), "{stderr}");
}
