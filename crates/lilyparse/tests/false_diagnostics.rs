// SPDX-License-Identifier: MIT OR Apache-2.0

//! Source LilyPond compiles must not draw diagnostics.
//!
//! One test per cause of a false diagnostic, over a minimal score showing it. Each score is also
//! formatted, and `every_score_here_compiles_before_and_after_formatting` asks a real LilyPond to
//! compile both, so that no case here rests on this crate's own opinion of what is valid. That one
//! test is gated by `require_lilypond`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::process::Command;

use lilycore::id::FileId;
use lilycore::text::Text;
use lilyfixtures::require_lilypond;
use lilyparse::ast::{Assignment, AstNode, Chord};
use lilyparse::builtins::{BuiltinDb, BuiltinDbVersion};
use lilyparse::diagnostics::analyze_file;
use lilyparse::fmt::{format, FormatOptions};
use lilyparse::index::Index;
use lilyparse::parser::{parse_with_builtins, Parse};
use lilyparse::semantic::{collect_override_sites, ContextTree};
use lilyparse::syntax::SyntaxKind;

const CHANGE: &str = r#"\new PianoStaff <<
  \new Staff = "up" { c''4 \change Staff = "down" c4 \change Staff = up c''4 r4 }
  \new Staff = down { s1 }
>>"#;

const CHORD_ATTACHMENTS: &str = r#"{
  <c'-0 e'~ g'\harmonic>4 <c' e'~>4 <c' e'>4
  <c'\3 e'^"x" g'-\p>4 <c'! e'? g'>4 <c'^. e'_> g'^^>4
  <\tweak color #red c' \tweak color #blue e'>4 <c'\tweak color #red -> e'>4
  <\parenthesize c' e'>4 <c' \single \hide NoteHead e'>4 <#1 e'>4
  <c'-\3 e'\glissando g'\<>4 c'4\! <c'( e'\) g'[>4 c'4] <c'\rightHandFinger #2 >4
}"#;

const ONCE: &str = r"{
  \once \hide Rest r4 \once \omit Stem \once \omit Flag c'8 \once \omit Staff.Clef c'8
  \once \unset Staff.instrumentName c'4 \once \revert NoteHead.color c'4
  \once \slurDashed c'4( c'4) \once { \omit Stem c'4 }
}";

const SYMBOL_ARGUMENTS: &str = r"{
  \hide Stem \omit Staff.BarNumber \omit TupletBracket \undo \hide Stem
  \accidentalStyle neo-modern-voice \accidentalStyle Staff.modern
  \offset Y-offset #1 TextScript c'4
}";

const DOTTED_ASSIGNMENTS: &str = r#"\paper {
  property-defaults.fonts.serif = "serif"
  top-system-spacing.basic-distance = #10
  score-markup-spacing.basic-distance = 8
}
\layout { \context { \Staff pedalSustainStyle = #'mixed } }
{ c'4 }"#;

const NUMBERS: &str = r"\paper {
  indent = 3.5\cm
  top-margin = -2.5
  bottom-margin = 10.5 \mm
}
{
  \override Stem.length = 7.5 \override TextScript.padding = -1 \override Slur.height-limit = 2.5
  \autoBeamOff c'4
}";

const TWEAKS: &str = r"hairpin = \tweak circled-tip ##t \>
{
  c'4\hairpin c'4\!
  c'4-\tweak layer #9999 -\tweak extra-offset #'(1 . 2) ^\markup x
  c'4\tweak color #red -> c'4-\tweak Accidental.color #red ->
}";

const MARKUP_SCORE: &str = r"inner = \markup { a \score { << \new Staff { c'4 } >> \layout { indent = 0 } } b }
\markup \translate #'(1 . 2) \score {
  \new Staff \with { \magnifyStaff #5/7 } \relative c' { c4 }
  \layout { }
}
\markup \inner";

const PROCEDURE_ARGUMENT: &str = r#"\paper {
  oddHeaderMarkup = \markup {
    \if \on-first-page-of-part "a" \unless \should-print-page-number "b"
  }
}
{ c'4 }"#;

const USER_MARKUP: &str = r#"#(define-markup-command (loud layout props text) (markup?)
   (interpret-markup layout props (markup #:bold text)))
heading = \markup \loud "title"
\markup { \heading \loud "again" }"#;

const CONTEXT_DEFINITIONS: &str = r"\layout {
  \context { \Staff \remove Ottava_spanner_engraver \RemoveEmptyStaves }
  \context {
    \type Engraver_group \name Marks \alias Dynamics \consists Axis_group_engraver
  }
  \context { \Score \accepts Marks }
}
{ c'4 }";

const PAPER_VARIABLE: &str = r"\paper { system-separator-markup = \slashSeparator }
{ \tempo \markup { fast } c'4 }";

const OVERRIDE_PATHS: &str = r#"\new StaffGroup \with {
  \override StaffGrouper.staff-staff-spacing.padding = #1
} <<
  \new Staff {
    \set Staff.instrumentName = "x" \once \set Staff.shortInstrumentName = "y"
    \override VerticalAxisGroup.staff-staff-spacing.basic-distance = #2
    \once \override Glissando.bound-details.left.padding = #1.5 c'4\glissando d'4
  }
>>"#;

const BLOCK_VALUES: &str = r#"base = \layout { \context { \Score \remove Bar_number_engraver } }
extended = \layout {
  \base
  fonts.roman = "serif"
  \context { \Staff subdivideBeams = ##t \remove Ottava_spanner_engraver }
}
front = \paper { two-sided = ##t top-margin = 30\mm }
heading = \header { dedication = "to nobody" }
quiet = \with { \remove Time_signature_engraver }
\paper { \front }
\score { \new Staff \with { \quiet } { c'4 } \layout { \extended } }"#;

const OWN_CONTEXT: &str = r"\layout {
  \context {
    \type Engraver_group \name MarkLine \consists Axis_group_engraver
  }
  \context { \Score \accepts MarkLine }
}
<< \new MarkLine { s1 } \new Staff { c'1 } >>";

const OUTPUT_FUNCTIONS: &str = r#"\layout {
  \enablePerStaffTiming
  \context { \Score \override SpacingSpanner.uniform-stretching = ##t }
  \inherit-acceptability "Staff" "Dynamics"
  indent = 0
}
{ c'4 }"#;

const KEYWORDS: &str = r"{ \mark \default c'4\rest }
\new Staff \sequential { c'4 }
\simultaneous { { c'4 } { e'4 } }
\new Staff \notemode { c'4 }";

const ALL: &[(&str, &str)] = &[
    ("keywords", KEYWORDS),
    ("output-functions", OUTPUT_FUNCTIONS),
    ("block-values", BLOCK_VALUES),
    ("own-context", OWN_CONTEXT),
    ("change", CHANGE),
    ("chord-attachments", CHORD_ATTACHMENTS),
    ("once", ONCE),
    ("symbol-arguments", SYMBOL_ARGUMENTS),
    ("dotted-assignments", DOTTED_ASSIGNMENTS),
    ("numbers", NUMBERS),
    ("tweaks", TWEAKS),
    ("markup-score", MARKUP_SCORE),
    ("procedure-argument", PROCEDURE_ARGUMENT),
    ("user-markup", USER_MARKUP),
    ("context-definitions", CONTEXT_DEFINITIONS),
    ("paper-variable", PAPER_VARIABLE),
    ("override-paths", OVERRIDE_PATHS),
];

fn db() -> &'static BuiltinDb {
    BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).expect("2.26.0 is embedded")
}

fn versioned(body: &str) -> String {
    format!("\\version \"2.26.0\"\n{body}\n")
}

fn parsed(source: &str) -> Parse {
    parse_with_builtins(&Text::from_str(source).expect("valid text"), Some(db()))
}

fn formatted(source: &str) -> String {
    format(&parsed(source), &FormatOptions::default())
}

fn diagnostics(source: &str) -> Vec<String> {
    let file = FileId::from_raw(0);
    let index = Index::build(&[(file, parsed(source).syntax())]);
    let text = Text::from_str(source).expect("valid text");
    analyze_file(&text, file, db(), db().version(), &index)
        .into_iter()
        .map(|diagnostic| {
            let range = diagnostic.primary.range;
            format!(
                "{} {:?}: {}",
                diagnostic.code,
                &source[range.start().to_usize()..range.end().to_usize()],
                diagnostic.message
            )
        })
        .collect()
}

/// No diagnostic for the score as written, none once formatted, and formatting is stable.
fn assert_clean(body: &str) {
    let source = versioned(body);
    assert_eq!(diagnostics(&source), Vec::<String>::new(), "{source}");
    let once = formatted(&source);
    assert_eq!(diagnostics(&once), Vec::<String>::new(), "{once}");
    assert_eq!(formatted(&once), once, "formatting is not idempotent");
}

fn count(source: &str, kind: SyntaxKind) -> usize {
    parsed(source)
        .syntax()
        .descendants()
        .filter(|node| node.kind() == kind)
        .count()
}

#[test]
fn a_staff_change_does_not_end_the_music_around_it() {
    assert_clean(CHANGE);
}

#[test]
fn a_chord_takes_events_on_its_own_pitches() {
    assert_clean(CHORD_ATTACHMENTS);
    let root = parsed(&versioned("{ <c'!-1 e'~ \\tweak color #red g'>4 }")).syntax();
    let chord = root.descendants().find_map(Chord::cast).expect("one chord");
    assert_eq!(chord.pitches().count(), 3);
    assert!(chord.duration().is_some());
}

#[test]
fn once_applies_to_any_command() {
    assert_clean(ONCE);
    let source = versioned("{ \\once \\omit Stem \\once \\override NoteHead.color = #red c'4 }");
    let root = parsed(&source).syntax();
    let sites = collect_override_sites(&root, &ContextTree::build(&root, db()));
    assert_eq!(sites.len(), 1, "only the override is a property site");
    assert_eq!(sites[0].grob, "NoteHead");
}

#[test]
fn a_bare_symbol_list_is_not_read_as_notes() {
    assert_clean(SYMBOL_ARGUMENTS);
    let music = versioned("{ \\hide c'4 }");
    assert_eq!(count(&music, SyntaxKind::NoteEvent), 1);
}

#[test]
fn a_dotted_path_can_be_assigned() {
    assert_clean(DOTTED_ASSIGNMENTS);
    let root = parsed("fonts.roman = \"x\"\n").syntax();
    let assignment = root
        .descendants()
        .find_map(Assignment::cast)
        .expect("one assignment");
    assert_eq!(assignment.name().expect("a name").text(), "fonts");
    let value = assignment.value().expect("a value");
    assert_eq!(value.kind(), SyntaxKind::String);
}

#[test]
fn a_decimal_or_negative_number_may_carry_a_unit() {
    assert_clean(NUMBERS);
    assert!(formatted(&versioned(NUMBERS)).contains("indent = 3.5\\cm"));
}

#[test]
fn a_tweak_takes_its_own_arguments() {
    assert_clean(TWEAKS);
}

#[test]
fn a_score_inside_markup_is_a_score_block_of_its_own_kind() {
    assert_clean(MARKUP_SCORE);
    let source = versioned(MARKUP_SCORE);
    assert_eq!(count(&source, SyntaxKind::MarkupScoreBlock), 2);
    assert_eq!(count(&source, SyntaxKind::ScoreBlock), 0);
}

#[test]
fn a_procedure_given_to_a_markup_command_is_not_a_markup_command() {
    assert_clean(PROCEDURE_ARGUMENT);
}

#[test]
fn a_markup_command_or_variable_the_file_defines_is_known() {
    assert_clean(USER_MARKUP);
    let unknown = diagnostics(&versioned("\\markup \\nothingDefinesThis \"x\""));
    assert!(
        unknown.iter().any(|line| line.contains("markup command")),
        "{unknown:?}"
    );
}

#[test]
fn context_definition_modifiers_and_predefined_contexts_are_known() {
    assert_clean(CONTEXT_DEFINITIONS);
    let misplaced = diagnostics(&versioned("{ \\Staff c'4 }"));
    assert!(
        misplaced.iter().any(|line| line.contains("unresolved")),
        "a context name outside a context definition stays unresolved: {misplaced:?}"
    );
}

#[test]
fn an_output_definition_variable_is_known_inside_its_block() {
    assert_clean(PAPER_VARIABLE);
    let outside = diagnostics(&versioned("{ \\slashSeparator c'4 }"));
    assert!(
        outside.iter().any(|line| line.contains("unresolved")),
        "{outside:?}"
    );
}

#[test]
fn a_context_or_a_grob_subproperty_is_not_taken_for_the_other() {
    assert_clean(OVERRIDE_PATHS);
}

#[test]
fn a_block_can_be_the_value_of_an_assignment() {
    assert_clean(BLOCK_VALUES);
    let source = versioned("a = \\layout { indent = 0 }\nb = \\with { }");
    assert_eq!(count(&source, SyntaxKind::LayoutBlock), 1);
    assert_eq!(count(&source, SyntaxKind::WithBlock), 1);
}

#[test]
fn a_context_type_the_score_defines_is_known() {
    assert_clean(OWN_CONTEXT);
    let unknown = diagnostics(&versioned("{ \\new Nowhere { c'4 } }"));
    assert!(
        unknown.iter().any(|line| line.contains("context")),
        "{unknown:?}"
    );
}

#[test]
fn an_output_definition_can_call_a_function_for_its_effect() {
    assert_clean(OUTPUT_FUNCTIONS);
    let music = diagnostics(&versioned("\\layout { indent = 0 \\relative }"));
    assert!(
        music
            .iter()
            .any(|line| line.contains("property assignment")),
        "a music function stays an error: {music:?}"
    );
}

#[test]
fn lilyponds_own_keywords_are_not_references() {
    assert_clean(KEYWORDS);
}

#[test]
fn every_score_here_compiles_before_and_after_formatting() {
    let Some(toolchain) = require_lilypond() else {
        return;
    };
    let version = toolchain.version();
    if BuiltinDbVersion::new(version.major, version.minor, version.patch) != db().version() {
        return;
    }
    let scratch = std::env::temp_dir().join(format!(
        "lilyforge-false-diagnostics-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&scratch).expect("scratch directory");
    let mut files = Vec::new();
    for (name, body) in ALL {
        let source = versioned(body);
        for (variant, text) in [
            ("written", source.clone()),
            ("formatted", formatted(&source)),
        ] {
            let file = format!("{name}-{variant}.ly");
            std::fs::write(scratch.join(&file), text).expect("writing a score");
            files.push(file);
        }
    }
    let output = lilyfixtures::run_lilypond(
        Command::new(toolchain.binary().as_str())
            .args([
                "-dno-point-and-click",
                "-dno-print-pages",
                "--loglevel=WARN",
            ])
            .args(&files)
            .current_dir(&scratch)
            .env("LC_ALL", "C")
            .env("LANG", "C")
            .env("LANGUAGE", ""),
    )
    .expect("running lilypond");
    let _ = std::fs::remove_dir_all(&scratch);
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success() && !log.contains("error"), "{log}");
}
