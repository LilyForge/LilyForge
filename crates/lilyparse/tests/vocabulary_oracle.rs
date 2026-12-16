// SPDX-License-Identifier: MIT OR Apache-2.0

//! The condition on a curated vocabulary: a test asserts that every transcribed word is accepted by
//! a real compile of a generated probe file.
//!
//! [`BuiltinData::repeat_types`](lilyparse::builtins::schema::BuiltinData::repeat_types) is the one
//! curated list in the builtin database — `\repeat`'s type words, whose alist is written inline
//! inside `make-repeat` and bound to no name a probe can read. `xtask gen-builtins` already checks
//! each word against the installation it extracts from; this checks the committed database against
//! the installation a contributor or CI actually has, which is the stronger claim of the two,
//! because it fails when a *future* release drops a word without anybody regenerating anything.
//!
//! The two vocabularies that looked as though they would be curated alongside it — accidental
//! styles and key modes — are extracted rather than transcribed, because both turned out to have a
//! registry (`accidental-styles`, and `\key`'s own `number-pair-list?` admission test). They are
//! compiled here too, for the same reason and at the same cost: an extraction that a real LilyPond
//! rejects would be a bug in what the probe reads, and nothing else in the suite would notice.
//!
//! Every check below takes its words from the database for the release that is *installed* and
//! compiles them with that same release's binary, so a version skew can never make this suite pass
//! by comparing one release's words against another release's compiler.
//!
//! Gated by `require_lilypond`, and skipped with a visible message where no LilyPond is installed
//! — `docs/CONVENTIONS.md` §6.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::process::Command;

use lilyfixtures::require_lilypond;
use lilyparse::builtins::{BuiltinDb, BuiltinDbVersion};

/// The outcome of compiling one generated file: whether LilyPond succeeded, and everything it
/// wrote to either stream.
struct Compiled {
    succeeded: bool,
    output: String,
}

/// Compile `body` as a complete `.ly` file against `binary`, under `\version`.
///
/// `LC_ALL=C` matters for more than tidiness here: a warning this test looks for by its English
/// text is only in English if LilyPond is not translating its messages, and a contributor whose
/// shell speaks Italian would otherwise see this test pass on a warning it never recognised.
fn compile(binary: &camino::Utf8Path, version: &str, label: &str, body: &str) -> Compiled {
    let scratch = std::env::temp_dir().join(format!("lilyforge-vocabulary-oracle-{label}"));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).expect("scratch directory");
    let ly_file = scratch.join("probe.ly");
    std::fs::write(&ly_file, format!("\\version \"{version}\"\n{body}\n"))
        .expect("writing the probe file");

    let output = lilyfixtures::run_lilypond(
        Command::new(binary.as_str())
            .arg("-dno-point-and-click")
            .arg("-o")
            .arg("out")
            .arg("probe.ly")
            .current_dir(&scratch)
            .env("LC_ALL", "C")
            .env("LANG", "C")
            .env("LANGUAGE", ""),
    )
    .expect("running lilypond");
    let _ = std::fs::remove_dir_all(&scratch);

    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    Compiled {
        succeeded: output.status.success(),
        output: text,
    }
}

#[test]
fn every_curated_repeat_type_is_accepted_by_a_real_compile() {
    let Some(toolchain) = require_lilypond() else {
        return;
    };
    let version = toolchain.version();
    let db = BuiltinDb::for_version(BuiltinDbVersion::new(
        version.major,
        version.minor,
        version.patch,
    ))
    .expect("at least one embedded database");
    let version = version.to_string();
    let curated = db.repeat_types();
    assert!(
        !curated.words.is_empty(),
        "the installed release's database carries no repeat types"
    );
    assert!(
        !curated.citation.is_empty() && !curated.transcribed_for.is_empty(),
        "a curated vocabulary without its citation and its transcribed-for release is exactly \
         what the design forbids"
    );

    for word in &curated.words {
        let compiled = compile(
            toolchain.binary().as_utf8_path(),
            &version,
            &format!("repeat-{word}"),
            &format!("\\score {{ \\new Staff {{ \\repeat {word} 2 {{ c4 d4 }} }} }}"),
        );
        assert!(
            compiled.succeeded,
            "`\\repeat {word}` did not compile under LilyPond {version}:\n{}",
            compiled.output
        );
        // `make-repeat` does not fail on a type it does not know: it warns and falls back to
        // `volta`. A test that only looked at the exit status would pass for every word ever
        // invented.
        assert!(
            !compiled.output.contains("unknown repeat type"),
            "LilyPond {version} does not know the repeat type `{word}`:\n{}",
            compiled.output
        );
    }
}

#[test]
fn every_extracted_key_mode_is_accepted_by_a_real_compile() {
    let Some(toolchain) = require_lilypond() else {
        return;
    };
    let version = toolchain.version();
    let db = BuiltinDb::for_version(BuiltinDbVersion::new(
        version.major,
        version.minor,
        version.patch,
    ))
    .expect("at least one embedded database");
    let version = version.to_string();
    let modes = db.key_modes();
    assert!(
        !modes.is_empty(),
        "the installed release's database carries no key modes"
    );

    let music = modes
        .iter()
        .map(|mode| format!("\\key c \\{mode} c4"))
        .collect::<Vec<_>>()
        .join(" ");
    let compiled = compile(
        toolchain.binary().as_utf8_path(),
        &version,
        "key-modes",
        &format!("\\score {{ \\new Staff {{ {music} }} }}"),
    );
    assert!(
        compiled.succeeded,
        "one of the extracted key modes {modes:?} is not a key mode LilyPond {version} \
         accepts:\n{}",
        compiled.output
    );
    assert!(
        !compiled.output.contains("warning"),
        "LilyPond {version} warned while setting the extracted key modes {modes:?}:\n{}",
        compiled.output
    );
}

#[test]
fn every_extracted_accidental_style_is_accepted_by_a_real_compile() {
    let Some(toolchain) = require_lilypond() else {
        return;
    };
    let version = toolchain.version();
    let db = BuiltinDb::for_version(BuiltinDbVersion::new(
        version.major,
        version.minor,
        version.patch,
    ))
    .expect("at least one embedded database");
    let version = version.to_string();
    let styles = db.accidental_styles();
    assert!(
        !styles.is_empty(),
        "the installed release's database carries no accidental styles"
    );

    // One compile per style rather than one file setting all of them, because the piano styles
    // apply to a `GrandStaff` by default and the file has to give each style the context it
    // expects for the check to mean "this style exists" rather than "this style fits here".
    for style in styles {
        let compiled = compile(
            toolchain.binary().as_utf8_path(),
            &version,
            &format!("accidental-{style}"),
            &format!(
                "\\score {{ \\new GrandStaff << \\new Staff {{ \\accidentalStyle \"{style}\" \
                 cis4 dis4 }} \\new Staff {{ \\clef bass c4 d4 }} >> }}"
            ),
        );
        assert!(
            compiled.succeeded,
            "the extracted accidental style `{style}` did not compile under LilyPond \
             {version}:\n{}",
            compiled.output
        );
        // `set-accidental-style` warns rather than failing for a style it does not know, the same
        // shape of hazard the repeat-type check above guards against.
        assert!(
            !compiled.output.contains("unknown accidental style"),
            "LilyPond {version} does not know the accidental style `{style}`:\n{}",
            compiled.output
        );
    }
}
