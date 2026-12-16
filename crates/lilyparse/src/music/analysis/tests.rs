// SPDX-License-Identifier: MIT OR Apache-2.0

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::fmt::Write as _;

use lilycore::text::Text;

use super::*;
use crate::builtins::{BuiltinDb, BuiltinDbVersion};
use crate::music::transpose::spelling_for;

fn db() -> &'static BuiltinDb {
    BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).unwrap()
}

fn analyse(source: &str) -> MusicAnalysis {
    let text = Text::from_str(source).unwrap();
    let parse = crate::parser::parse_with_builtins(&text, Some(db()));
    let documents = [UnitDocument {
        root: parse.syntax(),
        includes: BTreeMap::new(),
    }];
    analyze(AnalysisInput {
        documents: &documents,
        entry: 0,
        db: db(),
    })
}

/// A pitch as absolute LilyPond text, `nederlands`.
pub(crate) fn render_pitch(pitch: Pitch) -> String {
    let table = db().pitch_names("nederlands").unwrap();
    let mut out = spelling_for(table, pitch).unwrap_or("?").to_owned();
    let marks = pitch.octave + 1;
    for _ in 0..marks.max(0) {
        out.push('\'');
    }
    for _ in 0..(-marks).max(0) {
        out.push(',');
    }
    out
}

fn render_length(length: Option<Rational>) -> String {
    length.map_or_else(|| "?".to_owned(), |length| length.to_string())
}

/// Every event of every root, as `pitch:length@start`, roots separated by ` | `.
fn render(analysis: &MusicAnalysis) -> String {
    let mut roots = Vec::new();
    for root in &analysis.roots {
        let mut out = String::new();
        for event in &root.events {
            if !out.is_empty() {
                out.push(' ');
            }
            let what = match &event.kind {
                EventKind::Note { pitch } => pitch.map_or_else(|| "?".to_owned(), render_pitch),
                EventKind::Chord {
                    pitches,
                    repetition,
                } => {
                    let inner: Vec<String> = pitches
                        .iter()
                        .map(|pitch| pitch.map_or_else(|| "?".to_owned(), render_pitch))
                        .collect();
                    format!(
                        "{}<{}>",
                        if *repetition { "q" } else { "" },
                        inner.join(" ")
                    )
                }
                EventKind::Rest { .. } => "r".to_owned(),
                EventKind::MultiMeasureRest => "R".to_owned(),
                EventKind::Skip => "s".to_owned(),
            };
            let start = event.start.map_or_else(
                || "?".to_owned(),
                |start| {
                    if start.grace == Rational::from_integer(0) {
                        start.main.to_string()
                    } else {
                        format!("{}{}", start.main, start.grace)
                    }
                },
            );
            let _ = write!(out, "{what}:{}@{start}", render_length(event.length));
            if event.tied {
                out.push('~');
            }
        }
        roots.push(out);
    }
    roots.join(" | ")
}

#[test]
fn a_left_out_duration_repeats_the_previous_one_in_source_order_across_definitions() {
    let analysis = analyse("va = { c }\nvb = { c2 }\nvc = { d }\n\\score { { e1 } }\nvd = { f }\n");
    assert_eq!(
        render(&analysis),
        "c:1/4@0 | c:1/2@0 | d:1/2@0 | e:1@0 | f:1@0",
        "observed: `vc` is `{{ d2 }}` and `vd` is `{{ f1 }}`"
    );
}

#[test]
fn a_multiplier_is_inherited_with_its_duration_but_a_tuplet_span_is_not() {
    assert_eq!(render(&analyse("{ c4*2/3 d }")), "c:1/6@0 d:1/6@1/6");
    assert_eq!(
        render(&analyse("{ c8 \\tuplet 3/2 4 { d16 e f } g }")),
        "c:1/8@0 d:1/24@1/8 e:1/24@1/6 f:1/24@5/24 g:1/16@1/4"
    );
}

#[test]
fn relative_without_a_pitch_starts_from_f() {
    assert_eq!(
        render(&analyse("\\relative { c' e g c b, }")),
        "c':1/4@0 e':1/4@1/4 g':1/4@1/2 c'':1/4@3/4 b:1/4@1"
    );
    assert_eq!(
        render(&analyse("\\relative { b c d }")),
        "b:1/4@0 c':1/4@1/4 d':1/4@1/2"
    );
}

#[test]
fn chords_chain_inside_and_leave_their_first_pitch_as_the_reference() {
    assert_eq!(
        render(&analyse("\\relative c' { <c e g>4 c <e g c'> q e }")),
        "<c' e' g'>:1/4@0 c':1/4@1/4 <e' g' c'''>:1/4@1/2 q<e' g' c'''>:1/4@3/4 e':1/4@1"
    );
    assert_eq!(
        render(&analyse("\\relative c' { <c g' e'>2 f }")),
        "<c' g' e''>:1/2@0 f':1/2@1/2"
    );
}

#[test]
fn simultaneous_music_is_chained_in_written_order() {
    assert_eq!(
        render(&analyse("\\relative c' { c << g' e' >> a }")),
        "c':1/4@0 g':1/4@1/4 e'':1/4@1/4 a'':1/4@1/2"
    );
    assert_eq!(
        render(&analyse("\\relative c' { c << { e' } \\\\ { a' } >> e }")),
        "c':1/4@0 e'':1/4@1/4 a''':1/4@1/4 e''':1/4@1/2"
    );
}

#[test]
fn absolute_fixed_and_nested_relative_are_insulated() {
    assert_eq!(
        render(&analyse("\\relative c' { c \\relative c'' { e } c }")),
        "c':1/4@0 e'':1/4@1/4 c':1/4@1/2"
    );
    assert_eq!(
        render(&analyse("\\relative c' { c \\fixed c'' { d } e }")),
        "c':1/4@0 d'':1/4@1/4 e':1/4@1/2"
    );
    assert_eq!(
        render(&analyse("\\fixed e' { c d }")),
        "c':1/4@0 d':1/4@1/4"
    );
}

#[test]
fn transposition_applies_to_music_and_key_signatures_but_is_opaque_inside_relative() {
    assert_eq!(
        render(&analyse("\\transpose c es { c d e }")),
        "es:1/4@0 f:1/4@1/4 g:1/4@1/2"
    );
    let analysis = analyse("\\transpose c d { \\key f \\major f }");
    let tonic = analysis
        .sites
        .iter()
        .find(|site| site.role == SiteRole::KeyTonic)
        .unwrap();
    assert_eq!(tonic.transpositions.len(), 1);

    let analysis = analyse("\\relative c' { c \\transpose c d { e } c }");
    assert!(analysis
        .opaque
        .iter()
        .any(|item| item.reason == OpaqueReason::TransposeInsideRelative));
    assert_eq!(render(&analysis), "c':1/4@0 ?:1/4@?");
}

#[test]
fn a_variable_is_relativised_where_it_is_used() {
    let analysis = analyse("mel = { c e g }\n\\relative c'' { \\mel \\mel }\n");
    assert_eq!(
        render(&analysis),
        "c'':1/4@0 e'':1/4@1/4 g'':1/4@1/2 c''':1/4@3/4 e''':1/4@1 g''':1/4@5/4",
        "mel is referenced, so it is not a root of its own"
    );
    let visits: Vec<_> = analysis
        .sites
        .iter()
        .filter(|site| site.word_text == "c" && site.role == SiteRole::Note)
        .map(|site| site.resolved.map(render_pitch))
        .collect();
    assert_eq!(visits, [Some("c''".to_owned()), Some("c'''".to_owned())]);
}

#[test]
fn a_reference_means_the_definition_before_it() {
    let analysis = analyse("mel = { c }\nmel = { \\mel d }\n\\score { \\mel }\n");
    assert_eq!(render(&analysis), "c:1/4@0 d:1/4@1/4");
}

#[test]
fn grace_notes_take_no_main_time_and_inherit_durations_lexically() {
    assert_eq!(
        render(&analyse("\\relative c' { c1 \\grace { e16 } c }")),
        "c':1@0 e':1/16@1-1/16 c':1/16@1"
    );
}

#[test]
fn repeats_are_read_as_written_and_advance_time_by_their_kind() {
    assert_eq!(
        render(&analyse(
            "\\relative c' { c1 \\repeat volta 2 { e g } \\alternative { { b } { d } } c }"
        )),
        "c':1@0 e':1@1 g':1@2 b':1@3 d'':1@4 c'':1@5"
    );
    assert_eq!(
        render(&analyse("{ \\repeat unfold 3 { c4 d } e }")),
        "c:1/4@0 d:1/4@1/4 e:1/4@3/2"
    );
}

#[test]
fn ties_rests_and_skips_are_events() {
    assert_eq!(
        render(&analyse("{ c2~ c4 r s R1*2 c\\rest }")),
        "c:1/2@0~ c:1/4@1/2 r:1/4@3/4 s:1/4@1 R:2@5/4 r:2@13/4"
    );
}

#[test]
fn what_cannot_be_modelled_makes_what_follows_unknown() {
    let analysis = analyse("{ c4 #(make-music 'SkipMusic) d \\unknownThing e }");
    assert_eq!(render(&analysis), "c:1/4@0 d:1/4@? e:1/4@?");
    assert_eq!(analysis.opaque.len(), 2);
    assert!(
        matches!(analysis.opaque[1].reason, OpaqueReason::UnresolvedReference(ref name) if name == "unknownThing")
    );
}

#[test]
fn harmless_builtins_do_not_interrupt_timing() {
    let analysis = analyse("{ \\partial 8 \\clef bass \\key g \\major \\time 3/4 c4\\p d-. \\bar \"|.\" \\voiceOne e\\fermata }");
    assert!(analysis.opaque.is_empty(), "{:?}", analysis.opaque);
    assert_eq!(render(&analysis), "c:1/4@0 d:1/4@1/4 e:1/4@1/2");
}

#[test]
fn duration_facts_say_where_a_duration_goes() {
    let source = "{ c'4 d, <e g>8 }";
    let analysis = analyse(source);
    let facts: Vec<_> = analysis
        .lexical_events
        .iter()
        .map(|key| {
            let fact = analysis.durations[key];
            (
                fact.written.is_some(),
                fact.effective.render(),
                fact.insertion_point.to_u32(),
            )
        })
        .collect();
    assert_eq!(
        facts,
        [
            (true, "4".to_owned(), 4),
            (false, "4".to_owned(), 8),
            (true, "8".to_owned(), 14)
        ]
    );
}

#[test]
fn a_language_directive_changes_how_words_are_read() {
    assert_eq!(
        render(&analyse(
            "\\language \"italiano\"\n{ do re mi }\n\\language \"english\"\n{ cs df }\n"
        )),
        "c:1/4@0 d:1/4@1/4 e:1/4@1/2 | cis:1/4@0 des:1/4@1/4"
    );
}
