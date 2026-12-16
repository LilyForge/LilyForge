// SPDX-License-Identifier: MIT OR Apache-2.0

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// Every case builds its operation inline; taking it by value keeps those call sites readable.
#![allow(clippy::needless_pass_by_value)]

use std::collections::BTreeMap;
use std::fmt::Write as _;

use lilycore::span::{TextRange, TextSize};

use super::*;
use crate::builtins::BuiltinDbVersion;

fn db() -> &'static BuiltinDb {
    BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).unwrap()
}

/// A source with `«` and `»` around the selection, or `‸` at the cursor.
fn marked(source: &str) -> (String, TextRange) {
    if let Some(cursor) = source.find('‸') {
        let text = source.replacen('‸', "", 1);
        let at = TextSize::from(u32::try_from(cursor).unwrap());
        return (text, TextRange::empty(at));
    }
    let start = source.find('«').expect("a selection or a cursor");
    let without_start = source.replacen('«', "", 1);
    let end = without_start.find('»').expect("a closing »");
    let text = without_start.replacen('»', "", 1);
    let range = TextRange::new(
        TextSize::from(u32::try_from(start).unwrap()),
        TextSize::from(u32::try_from(end).unwrap()),
    )
    .unwrap();
    (text, range)
}

fn no_includes(_: &str, _: &str) -> Option<String> {
    None
}

fn run(source: &str, operation: Operation) -> Result<TransformPlan, Refusal> {
    let (text, selection) = marked(source);
    let documents = [TransformDocument {
        key: "main.ly".to_owned(),
        text,
        project_owned: true,
        includes: BTreeMap::new(),
        absent_includes: Vec::new(),
    }];
    plan(
        TransformInput {
            documents: &documents,
            entry: 0,
            document: 0,
            selection,
            db: db(),
            resolve_include: &no_includes,
        },
        &operation,
    )
}

/// The planned text of the only changed document, asserting the plan verified.
fn verified(source: &str, operation: Operation) -> String {
    let plan = run(source, operation.clone())
        .unwrap_or_else(|refusal| panic!("{operation:?} refused: {refusal:?}"));
    assert!(
        matches!(plan.verification, Verification::Verified { .. }),
        "{operation:?} was not verified: {:#?}\n{}",
        plan.verification,
        plan.changes
            .first()
            .map_or("", |change| change.new_text.as_str())
    );
    assert!(!plan.summary.is_empty());
    assert_eq!(plan.changes.len(), 1, "{:#?}", plan.changes);
    let change = &plan.changes[0];
    // The edits reproduce the new text from the base.
    let (original, _) = marked(source);
    let mut rebuilt = original.clone();
    for edit in change.edits.iter().rev() {
        rebuilt.replace_range(
            edit.range.start as usize..edit.range.end as usize,
            &edit.text,
        );
    }
    assert_eq!(
        rebuilt, change.new_text,
        "the edits and the new text disagree"
    );
    assert_eq!(change.base_revision, revision(&original));
    assert!(
        plan.diff.starts_with("--- a/main.ly\n+++ b/main.ly\n@@ "),
        "{}",
        plan.diff
    );
    change.new_text.clone()
}

fn refused(source: &str, operation: Operation) -> Refusal {
    match run(source, operation.clone()) {
        Ok(plan) => panic!(
            "{operation:?} was not refused: {}",
            plan.changes
                .first()
                .map_or("", |change| change.new_text.as_str())
        ),
        Err(refusal) => refusal,
    }
}

fn transpose(from: &str, to: &str) -> Operation {
    Operation::Transpose {
        from: from.to_owned(),
        to: to.to_owned(),
    }
}

// ---- pitch ----

#[test]
fn transposing_absolute_notes_rewrites_only_the_selection() {
    assert_eq!(
        verified("{ c4 «d e» f }", transpose("c", "d")),
        "{ c4 e fis f }"
    );
    assert_eq!(
        verified(
            "{ c'4 «<c' e' g'>2 \\key c \\major» g }",
            transpose("c", "es")
        ),
        "{ c'4 <es' g' bes'>2 \\key es \\major g }"
    );
}

#[test]
fn transposing_in_relative_mode_fixes_the_octave_marks_after_the_selection() {
    let result = verified(
        "\\relative c' { c4 «d e» f g }",
        Operation::TransposeInterval {
            interval: "P5".to_owned(),
        },
    );
    assert_eq!(result, "\\relative c' { c4 a' b f g }");
}

#[test]
fn transposing_a_whole_relative_block_moves_its_reference() {
    let result = verified(
        "«\\relative c' { c4 e g c }»",
        Operation::TransposeInterval {
            interval: "-M2".to_owned(),
        },
    );
    assert_eq!(result, "\\relative bes { bes4 d f bes }");
}

#[test]
fn a_chord_repeated_outside_the_selection_is_refused() {
    let refusal = refused("{ «<c e g>4» q }", transpose("c", "d"));
    assert_eq!(refusal.kind, RefusalKind::AmbiguousSemantics);
    assert_eq!(refusal.code, "transform.refused.repetition-outside");
}

#[test]
fn scheme_generated_music_is_refused_not_guessed() {
    let refusal = refused(
        "{ «c4 #(make-music 'SkipMusic 'duration (ly:make-duration 2)) d» }",
        transpose("c", "d"),
    );
    assert_eq!(refusal.kind, RefusalKind::AmbiguousSemantics);
    assert_eq!(refusal.code, "transform.refused.opaque");
}

#[test]
fn a_variable_read_in_two_relative_contexts_is_transposed_whole_or_refused() {
    // Transposing all of it moves every context alike: relative steps do not change.
    assert_eq!(
        verified(
            "mel = { «c e g» }\n\\relative c'' { \\mel \\mel }\n",
            Operation::TransposeInterval {
                interval: "M2".to_owned()
            },
        ),
        "mel = { d fis a }\n\\relative c'' { \\mel \\mel }\n"
    );
    // Transposing part of it would need different octave marks after `d` than at the start.
    let refusal = refused(
        "mel = { «c» e }\n\\relative c'' { \\mel d \\mel }\n",
        Operation::TransposeInterval {
            interval: "P5".to_owned(),
        },
    );
    assert_eq!(refusal.kind, RefusalKind::AmbiguousSemantics, "{refusal:?}");
    assert_eq!(refusal.code, "transform.refused.several-contexts");
}

#[test]
fn relative_converts_to_absolute_and_back() {
    assert_eq!(
        verified(
            "mel = \\relative c' { c4 ‸e g c b, }",
            Operation::ToAbsolute
        ),
        "mel = { c'4 e' g' c'' b }"
    );
    assert_eq!(
        verified(
            "mel = { c'4 ‸e' g' c'' b }",
            Operation::ToRelative { reference: None }
        ),
        "mel = \\relative c' { c4 e g c b, }"
    );
    assert_eq!(
        verified(
            "{ «c'4 e' g'» c'' }",
            Operation::ToRelative {
                reference: Some("c''".to_owned())
            }
        ),
        "{ \\relative c'' { c,4 e g } c'' }"
    );
}

#[test]
fn fixed_converts_to_absolute() {
    assert_eq!(
        verified("\\fixed c' { c4 ‸e g, }", Operation::ToAbsolute),
        "{ c'4 e' g }"
    );
}

#[test]
fn a_variable_inside_relative_is_refused_when_removing_it() {
    let refusal = refused(
        "mel = { c e }\n\\relative c' { c ‸\\mel }\n",
        Operation::ToAbsolute,
    );
    assert_eq!(refusal.code, "transform.refused.variable-in-octave-mode");
}

#[test]
fn note_names_change_language_with_the_directive() {
    assert_eq!(
        verified(
            "\\version \"2.26.0\"\n\\language \"italiano\"\n{ do4 ‸dod reb si }\n",
            Operation::ChangeLanguage {
                language: "english".to_owned()
            }
        ),
        "\\version \"2.26.0\"\n\\language \"english\"\n{ c4 cs df b }\n"
    );
    assert_eq!(
        verified(
            "\\version \"2.26.0\"\n{ c4 ‸cis }\n",
            Operation::ChangeLanguage {
                language: "deutsch".to_owned()
            }
        ),
        "\\version \"2.26.0\"\n\\language \"deutsch\"\n{ c4 cis }\n"
    );
}

#[test]
fn respelling_keeps_every_pitch_sounding() {
    assert_eq!(
        verified("\\relative c' { «cis4 dis eis bis» c }", Operation::Respell { policy: SpellingPolicy::Flats }),
        "\\relative c' { des4 es f c c }",
        "`bis` after `eis'` is read as `bis`, sounding `c'`, which `\\relative` reaches from `f'` with no mark"
    );
}

// ---- rhythm ----

#[test]
fn scaling_writes_the_duration_a_later_note_would_otherwise_lose() {
    assert_eq!(
        verified(
            "{ «c4 d» e f }",
            Operation::ScaleDurations {
                factor: "2".to_owned()
            }
        ),
        "{ c2 d e4 f }"
    );
    assert_eq!(
        verified(
            "{ «c4. d8» e }",
            Operation::ScaleDurations {
                factor: "1/2".to_owned()
            }
        ),
        "{ c8. d16 e8 }"
    );
}

#[test]
fn an_unrepresentable_scaling_is_refused() {
    let refusal = refused(
        "{ «c4 d» }",
        Operation::ScaleDurations {
            factor: "1/3".to_owned(),
        },
    );
    assert_eq!(refusal.code, "transform.refused.unrepresentable");
}

#[test]
fn explicit_and_redundant_durations_round_trip() {
    assert_eq!(
        verified("{ c4 «d e8 f» }", Operation::MakeDurationsExplicit),
        "{ c4 d4 e8 f8 }"
    );
    assert_eq!(
        verified("{ «c4 d4 e8 f8» }", Operation::RemoveRedundantDurations),
        "{ c4 d e8 f }"
    );
}

#[test]
fn wrapping_and_unwrapping_a_tuplet_scales_exactly() {
    assert_eq!(
        verified(
            "{ «c8 d e» f }",
            Operation::WrapTuplet {
                ratio: "3/2".to_owned(),
                form: TupletForm::Tuplet
            }
        ),
        "{ \\tuplet 3/2 { c8 d e } f }"
    );
    assert_eq!(
        verified("{ \\tuplet 3/2 { c8 ‸d e } f }", Operation::UnwrapTuplet),
        "{ c8 d e f }"
    );
}

#[test]
fn dotted_notes_split_into_ties_and_join_back() {
    assert_eq!(
        verified("\\relative c' { «c'4.» d }", Operation::SplitDottedNotes),
        "\\relative c' { c'4~ c8 d4. }"
    );
    assert_eq!(
        verified("{ «c4~ c8» d }", Operation::JoinTiedNotes),
        "{ c4. d8 }"
    );
}

#[test]
fn an_articulated_dotted_note_is_not_split() {
    let refusal = refused("{ «c4.->» d }", Operation::SplitDottedNotes);
    assert_eq!(refusal.code, "transform.refused.postfix-on-dotted");
}

// ---- structure ----

#[test]
fn extracting_a_variable_keeps_what_the_notes_mean() {
    assert_eq!(
        verified(
            "\\score { \\relative c' { c2 «d e4» f } }\n",
            Operation::ExtractVariable {
                name: "motif".to_owned()
            }
        ),
        "motif = { d2 e4 }\n\n\\score { \\relative c' { c2 \\motif f4 } }\n",
        "`f` inherited its length from `e4`; after the move the text before it is `c2`"
    );
}

#[test]
fn a_note_name_is_not_a_variable_name() {
    let refusal = refused(
        "{ c4 «d» }",
        Operation::ExtractVariable {
            name: "es".to_owned(),
        },
    );
    assert_eq!(refusal.kind, RefusalKind::InvalidParameter);
}

#[test]
fn inlining_the_only_reference_removes_the_definition() {
    assert_eq!(
        verified(
            "motif = { d e }\n\n{ c4 \\mo‸tif f }\n",
            Operation::InlineVariable {
                remove_definition: true
            }
        ),
        "{ c4 { d e } f }\n"
    );
}

#[test]
fn wrapping_in_scaffolds() {
    assert_eq!(
        verified(
            "{ c4 «d e» }",
            Operation::Wrap(Scaffold::Tag {
                name: "part".to_owned()
            })
        ),
        "{ c4 \\tag #'part { d e } }"
    );
    assert_eq!(
        verified(
            "<< «{ c4 d }» >>",
            Operation::Wrap(Scaffold::Voice {
                name: Some("one".to_owned())
            })
        ),
        "<< \\new Voice = \"one\" { c4 d } >>"
    );
    assert_eq!(
        verified(
            "{ c4 «d e» }",
            Operation::Wrap(Scaffold::Transpose {
                from: "c".to_owned(),
                to: "d".to_owned()
            })
        ),
        "{ c4 \\transpose c d { d e } }"
    );
    let repeated = run(
        "{ c4 «d e» }",
        Operation::Wrap(Scaffold::Repeat {
            kind: "volta".to_owned(),
            count: 2,
        }),
    )
    .unwrap();
    assert!(matches!(
        repeated.verification,
        Verification::NotClaimed { .. }
    ));
    assert_eq!(
        repeated.changes[0].new_text,
        "{ c4 \\repeat volta 2 { d e } }"
    );
}

#[test]
fn verification_fails_an_edit_that_changes_what_it_claims_to_keep() {
    let (text, selection) = marked("\\relative c' { «c4 d» e }");
    let documents = [TransformDocument {
        key: "main.ly".to_owned(),
        text,
        project_owned: true,
        includes: BTreeMap::new(),
        absent_includes: Vec::new(),
    }];
    let input = TransformInput {
        documents: &documents,
        entry: 0,
        document: 0,
        selection,
        db: db(),
        resolve_include: &no_includes,
    };
    let mut draft = draft::Draft::new(input);
    let before = draft.original_state();
    // A careless "respelling" of `d` as `e`, claimed to change nothing.
    draft.replace(
        0,
        TextRange::new(TextSize::from(18), TextSize::from(19)).unwrap(),
        "e",
    );
    let inside = ops::event_in_for_tests(
        0,
        TextRange::new(TextSize::from(15), TextSize::from(19)).unwrap(),
    );
    let plan = ops::conclude(
        &draft,
        &Operation::RemoveRedundantDurations,
        &before,
        ops::Report {
            title: String::new(),
            summary: Vec::new(),
            assumptions: Vec::new(),
            claim: verify::Claim::Identity,
        },
        &inside,
        None,
        None,
    )
    .unwrap();
    let Verification::Failed { mismatches } = &plan.verification else {
        panic!("{:#?}", plan.verification);
    };
    // `d'` became `e'`; the `e'` after it is still `e'`.
    assert_eq!(mismatches.len(), 1, "{mismatches:#?}");
    assert_eq!(mismatches[0].event, 1);
    assert!(!plan.applicable());
    assert_eq!(
        check_applicable(&plan, &|_| Some(documents[0].text.clone()))
            .unwrap_err()
            .code,
        "transform.refused.verification-failed"
    );
}

#[test]
fn a_stale_base_is_refused_at_apply_time() {
    let plan = run("{ «c4 d» }", transpose("c", "d")).unwrap();
    assert!(check_applicable(&plan, &|_| Some("{ c4 d }".to_owned())).is_ok());
    let stale = check_applicable(&plan, &|_| Some("{ c4 e }".to_owned())).unwrap_err();
    assert_eq!(stale.kind, RefusalKind::StaleBase);
}

#[test]
fn a_plan_names_every_document_it_read_and_a_changed_one_makes_it_stale() {
    // `violin.ily` is edited; `definitions.ily` only sets the language it is read in.
    let files: BTreeMap<&str, &str> = [
        (
            "main.ly",
            "\\include \"definitions.ily\"\n\\include \"violin.ily\"\n\\score { \\violin }\n",
        ),
        ("definitions.ily", "\\language \"italiano\"\n"),
        ("violin.ily", "violin = { do'4 re' }\n"),
        ("unrelated.ly", "{ c }\n"),
    ]
    .into_iter()
    .collect();
    let read = |key: &str| files.get(key).map(|text| (*text).to_owned());
    let resolve = |_: &str, _: &str, path: &str| Some(path.to_owned());
    let owned = |_: &str| true;
    let source = UnitSource {
        read: &read,
        resolve: &resolve,
        owned: &owned,
    };
    let (documents, target) = collect_unit(&["main.ly"], "violin.ily", &source, db()).unwrap();
    let text = &documents[target].text;
    let start = TextSize::from(u32::try_from(text.find("do'").unwrap()).unwrap());
    let end = TextSize::from(u32::try_from(text.find(" }").unwrap()).unwrap());
    let include = |_: &str, path: &str| Some(path.to_owned());
    let plan = plan(
        TransformInput {
            documents: &documents,
            entry: 0,
            document: target,
            selection: TextRange::new(start, end).unwrap(),
            db: db(),
            resolve_include: &include,
        },
        &transpose("do", "re"),
    )
    .unwrap();
    assert_eq!(plan.changes.len(), 1);
    assert_eq!(plan.changes[0].key, "violin.ily");
    let keys: Vec<&str> = plan
        .unit_revisions
        .iter()
        .map(|dependency| dependency.key.as_str())
        .collect();
    assert_eq!(keys, ["main.ly", "definitions.ily", "violin.ily"]);
    assert_eq!(
        plan.unit_revisions[1].revision,
        revision(files["definitions.ily"])
    );

    let now = |changed: &'static str, text: &'static str| {
        let files = files.clone();
        move |key: &str| {
            if key == changed {
                Some(text.to_owned())
            } else {
                files.get(key).map(|text| (*text).to_owned())
            }
        }
    };
    assert!(check_applicable(&plan, &now("unrelated.ly", "{ d }\n")).is_ok());
    let stale =
        check_applicable(&plan, &now("definitions.ily", "\\language \"english\"\n")).unwrap_err();
    assert_eq!(stale.kind, RefusalKind::StaleBase);
    assert_eq!(stale.code, "transform.refused.stale-dependency");
    assert!(
        stale.message.contains("definitions.ily"),
        "{}",
        stale.message
    );
}

#[test]
fn moving_a_definition_to_a_new_include_keeps_the_reading_order() {
    let main = "\\version \"2.26.0\"\nviolin = \\relative c'' { c4 d }\n\\score { \\violin }\n";
    let cursor = main.find("violin =").unwrap();
    let documents = [TransformDocument {
        key: "main.ly".to_owned(),
        text: main.to_owned(),
        project_owned: true,
        includes: BTreeMap::new(),
        absent_includes: Vec::new(),
    }];
    let resolve = |from: &str, path: &str| -> Option<String> {
        assert_eq!(from, "main.ly");
        Some(path.to_owned())
    };
    let plan = plan(
        TransformInput {
            documents: &documents,
            entry: 0,
            document: 0,
            selection: TextRange::empty(TextSize::from(u32::try_from(cursor).unwrap())),
            db: db(),
            resolve_include: &resolve,
        },
        &Operation::MoveDefinition {
            include: "violin.ily".to_owned(),
        },
    )
    .unwrap();
    assert!(
        matches!(plan.verification, Verification::Verified { .. }),
        "{:#?}",
        plan.verification
    );
    assert_eq!(plan.changes.len(), 2);
    assert_eq!(
        plan.changes[0].new_text,
        "\\version \"2.26.0\"\n\\include \"violin.ily\"\n\\score { \\violin }\n"
    );
    assert_eq!(plan.changes[1].key, "violin.ily");
    assert_eq!(plan.changes[1].document, None);
    assert_eq!(
        plan.changes[1].new_text,
        "\\version \"2.26.0\"\n\nviolin = \\relative c'' { c4 d }\n"
    );
    assert!(
        plan.diff.contains("--- /dev/null\n+++ b/violin.ily\n"),
        "{}",
        plan.diff
    );
}

/// The fingerprint the IDE recomputes in TypeScript (`apps/lilyforge/src/transform/
/// transformRequest.test.ts` pins the same two values), so both sides agree on what "unchanged"
/// means.
#[test]
fn the_revision_fingerprint_is_pinned() {
    assert_eq!(revision(""), "cbf29ce484222325");
    assert_eq!(revision("{ c4 é }\n"), revision("{ c4 é }\n"));
    assert_ne!(revision("{ c4 }"), revision("{ c4 }\n"));
}

/// The budget: a plan for a typical selection in under 150 ms, excluding any build. "Typical" is
/// measured generously — a 1,200-bar part of 4,800 notes in `\relative`, one variable used by a
/// score, four bars selected — and the budget is asserted, not printed, on the build the test runs
/// in. A debug build is several times slower than a release one, so passing here leaves the release
/// build well inside it.
#[test]
fn a_plan_over_a_long_part_is_inside_the_prompts_budget() {
    let bars = (0..300).fold(String::new(), |mut bars, bar| {
        let _ = writeln!(bars, "  c4 d e f | g a b c | c b a g | f e d c % {bar}");
        bars
    });
    let source = format!("\\version \"2.26.0\"\nviolin = \\relative c'' {{\n{bars}}}\n\\score {{ \\new Staff \\violin }}\n");
    let start = source
        .find("  c4 d e f | g a b c | c b a g | f e d c % 150")
        .unwrap();
    let end = start + "  c4 d e f | g a b c | c b a g | f e d c".len();
    let selection = TextRange::new(
        TextSize::from(u32::try_from(start + 2).unwrap()),
        TextSize::from(u32::try_from(end).unwrap()),
    )
    .unwrap();
    let documents = [TransformDocument {
        key: "main.ly".to_owned(),
        text: source,
        project_owned: true,
        includes: BTreeMap::new(),
        absent_includes: Vec::new(),
    }];
    let input = TransformInput {
        documents: &documents,
        entry: 0,
        document: 0,
        selection,
        db: db(),
        resolve_include: &no_includes,
    };
    let operations = [
        Operation::TransposeInterval {
            interval: "M2".to_owned(),
        },
        Operation::ScaleDurations {
            factor: "1/2".to_owned(),
        },
        Operation::ExtractVariable {
            name: "motif".to_owned(),
        },
    ];
    for operation in operations {
        let started = std::time::Instant::now();
        let planned =
            plan(input, &operation).unwrap_or_else(|refusal| panic!("{operation:?}: {refusal:?}"));
        let elapsed = started.elapsed();
        assert!(
            matches!(planned.verification, Verification::Verified { events } if events == 4800),
            "{operation:?}: {:?}",
            planned.verification
        );
        // `LILYFORGE_TIMING_BUDGET_SCALE` multiplies the budget on a machine known to be slow; CI sets
        // it for its slower runners. Unset, the shipped bound applies.
        let scale = std::env::var("LILYFORGE_TIMING_BUDGET_SCALE")
            .ok()
            .and_then(|value| value.parse::<u32>().ok())
            .unwrap_or(1);
        let budget = (if cfg!(debug_assertions) { 1_500 } else { 150 }) * u128::from(scale);
        assert!(
            elapsed.as_millis() < budget,
            "{operation:?} took {elapsed:?}, over {budget} ms"
        );
    }
}
