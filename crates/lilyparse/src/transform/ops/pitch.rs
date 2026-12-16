// SPDX-License-Identifier: MIT OR Apache-2.0

//! Pitch and notation language: transpose, absolute ↔ relative, note-name language, respelling.

use std::collections::{BTreeMap, BTreeSet};

use lilycore::span::{TextRange, TextSize};
use lilycore::text::TextEdit;

use super::super::draft::{Draft, State};
use super::super::renotate::{absolute_text, parse_pitch, renotate, Target};
use super::super::select::{self, command_name, covering, enclosing, items};
use super::super::verify::Claim;
use super::super::{
    assumption, refusal, Location, Operation, Refusal, RefusalKind, TransformInput, TransformPlan,
};
use super::{conclude, event_in, keep_pitches, language_at, plural, refuse_opaque, Report};
use crate::ast::{AstNode, AstToken, LanguageDirective};
use crate::music::analysis::{EventKind, NodeKey, OctaveMode, SiteRole, SiteVisit};
use crate::music::transpose::{
    respell as respell_pitch, semitones, spelling_for, transpose, Interval, SpellingPolicy,
};
use crate::music::{Pitch, Rational};
use crate::syntax::{SyntaxKind, SyntaxNode};

fn invalid(reason: &str, message: &str) -> Refusal {
    refusal(RefusalKind::InvalidParameter, reason, message, None)
}

/// Group `(doc, edit)` pairs and apply them to the draft.
pub(super) fn apply_all(draft: &mut Draft<'_>, edits: Vec<(usize, TextEdit)>) {
    let mut by_doc: BTreeMap<usize, Vec<TextEdit>> = BTreeMap::new();
    for (doc, edit) in edits {
        by_doc.entry(doc).or_default().push(edit);
    }
    for (doc, edits) in by_doc {
        draft.apply(doc, edits);
    }
}

/// An interval in words: `up a major third`.
fn describe(interval: Interval) -> String {
    let steps = interval.steps.unsigned_abs();
    let simple = steps % 7;
    let octaves = steps / 7;
    let natural = [0, 2, 4, 5, 7, 9, 11][simple as usize] + 12 * i64::from(octaves);
    let semis = interval.semitones.abs_value();
    let offset = semis - Rational::from_integer(natural);
    let perfect = matches!(simple, 0 | 3 | 4);
    let quality = if perfect {
        match offset {
            o if o == Rational::from_integer(0) => "perfect",
            o if o == Rational::from_integer(1) => "augmented",
            o if o == Rational::from_integer(-1) => "diminished",
            _ => "altered",
        }
    } else {
        match offset {
            o if o == Rational::from_integer(0) => "major",
            o if o == Rational::from_integer(-1) => "minor",
            o if o == Rational::from_integer(1) => "augmented",
            o if o == Rational::from_integer(-2) => "diminished",
            _ => "altered",
        }
    };
    let name = match steps {
        0 => "unison".to_owned(),
        1 => "second".to_owned(),
        2 => "third".to_owned(),
        3 => "fourth".to_owned(),
        4 => "fifth".to_owned(),
        5 => "sixth".to_owned(),
        6 => "seventh".to_owned(),
        7 => "octave".to_owned(),
        n => format!("{}th", n + 1),
    };
    let direction = if interval.steps < 0
        || (interval.steps == 0 && interval.semitones < Rational::from_integer(0))
    {
        "down"
    } else {
        "up"
    };
    if steps == 0 && offset == Rational::from_integer(0) {
        return "by a unison".to_owned();
    }
    format!("{direction} a {quality} {name}")
}

trait AbsValue {
    fn abs_value(self) -> Self;
}

impl AbsValue for Rational {
    fn abs_value(self) -> Self {
        if self < Self::from_integer(0) {
            -self
        } else {
            self
        }
    }
}

pub(super) fn transpose_pitches(
    input: TransformInput<'_>,
    operation: &Operation,
    from: &str,
    to: &str,
) -> Result<TransformPlan, Refusal> {
    let draft = Draft::new(input);
    let before = draft.original_state();
    let language = language_at(&before, input.document, input.selection.start());
    let from_pitch = parse_pitch(input.db, &language, from)
        .ok_or_else(|| invalid("pitch", &format!("`{from}` is not a pitch in `{language}`")))?;
    let to_pitch = parse_pitch(input.db, &language, to)
        .ok_or_else(|| invalid("pitch", &format!("`{to}` is not a pitch in `{language}`")))?;
    let interval = Interval::between(from_pitch, to_pitch);
    transpose_by(
        draft,
        &before,
        operation,
        interval,
        &format!("from `{from}` to `{to}`"),
    )
}

pub(super) fn transpose_interval(
    input: TransformInput<'_>,
    operation: &Operation,
    name: &str,
) -> Result<TransformPlan, Refusal> {
    let interval = Interval::parse_name(name).ok_or_else(|| {
        invalid(
            "interval",
            &format!("`{name}` is not an interval name; write one like `M3`, `-m2` or `P8`"),
        )
    })?;
    let draft = Draft::new(input);
    let before = draft.original_state();
    transpose_by(draft, &before, operation, interval, &format!("by `{name}`"))
}

/// Refuse when a `q` outside `region` repeats a chord inside it — the repetition would change
/// with the chord, though nobody selected it.
fn refuse_escaping_repetition(state: &State, doc: usize, region: TextRange) -> Result<(), Refusal> {
    for root in &state.analysis.roots {
        let mut last_chord_inside = false;
        for event in &root.events {
            let inside = event.doc == doc && region.contains_range(event.range);
            if let EventKind::Chord { repetition, .. } = event.kind {
                if !repetition {
                    last_chord_inside = inside;
                } else if last_chord_inside && !inside {
                    return Err(refusal(
                        RefusalKind::AmbiguousSemantics,
                        "repetition-outside",
                        "a `q` after the selection repeats a chord inside it, and would change with it; include it in the selection",
                        Some(Location {
                            document: event.doc,
                            range: event.range.into(),
                        }),
                    ));
                }
            }
        }
    }
    Ok(())
}

/// The site visits whose pitch a selection-wide pitch change moves: notes, chord members, rest
/// positions and key tonics inside `region`, and the start pitch of a `\relative` wholly inside it.
fn selected_sites(state: &State, doc: usize, region: TextRange) -> BTreeSet<usize> {
    let whole_scopes: BTreeSet<usize> = state
        .analysis
        .scopes
        .iter()
        .filter(|scope| scope.doc == doc && region.contains_range(scope.range))
        .filter_map(|scope| scope.start_site)
        .collect();
    state
        .analysis
        .sites
        .iter()
        .enumerate()
        .filter(|(index, site)| {
            site.doc == doc
                && region.contains_range(site.word)
                && (site.role.is_music()
                    || site.role == SiteRole::KeyTonic
                    || whole_scopes.contains(index))
        })
        .map(|(index, _)| index)
        .collect()
}

fn require_known(state: &State, selected: &BTreeSet<usize>) -> Result<(), Refusal> {
    for index in selected {
        let site = &state.analysis.sites[*index];
        if site.resolved.is_none() {
            return Err(refusal(
                RefusalKind::AmbiguousSemantics,
                "unknown-pitch",
                &format!(
                    "the pitch of `{}` cannot be established here",
                    site.word_text
                ),
                Some(Location {
                    document: site.doc,
                    range: site.word.into(),
                }),
            ));
        }
    }
    Ok(())
}

/// Summary lines for a pitch change: what moved, and what else had to be rewritten to stay put.
fn pitch_summary(
    state: &State,
    doc: usize,
    region: TextRange,
    edits: &[(usize, TextEdit)],
    lead: &str,
) -> Vec<String> {
    let mut notes = 0;
    let mut chords = 0;
    let mut seen = BTreeSet::new();
    for event in state
        .analysis
        .roots
        .iter()
        .flat_map(|root| root.events.iter())
    {
        if event.doc == doc
            && region.contains_range(event.range)
            && seen.insert(event.range.start())
        {
            match event.kind {
                EventKind::Note { .. } => notes += 1,
                EventKind::Chord {
                    repetition: false, ..
                } => chords += 1,
                _ => {}
            }
        }
    }
    let mut summary = vec![format!(
        "{lead}: {} and {}",
        plural(notes, "note", "notes"),
        plural(chords, "chord", "chords")
    )];
    let outside = edits
        .iter()
        .filter(|(edit_doc, edit)| *edit_doc != doc || !region.contains_range(edit.range))
        .count();
    if outside > 0 {
        summary.push(format!(
            "Rewrote {} outside the selection so the notes there keep their pitch",
            plural(outside, "octave mark", "octave marks")
        ));
    }
    summary
}

fn transpose_by(
    mut draft: Draft<'_>,
    before: &State,
    operation: &Operation,
    interval: Interval,
    how: &str,
) -> Result<TransformPlan, Refusal> {
    let input = draft.input;
    let doc = input.document;
    let region = items(&before.roots[doc], &before.texts[doc], doc, input.selection)?.range;
    refuse_opaque(before, doc, region)?;
    refuse_escaping_repetition(before, doc, region)?;
    let selected = selected_sites(before, doc, region);
    if selected.is_empty() {
        return Err(refusal(
            RefusalKind::NothingToChange,
            "no-pitches",
            "the selection holds no pitches to transpose",
            None,
        ));
    }
    require_known(before, &selected)?;
    let desired = |index: usize, site: &SiteVisit| -> Result<Option<Target>, Refusal> {
        Ok(selected
            .contains(&index)
            .then(|| {
                site.resolved.map(|pitch| Target {
                    pitch: transpose(pitch, interval),
                    word: None,
                })
            })
            .flatten())
    };
    let edits = renotate(input.db, before, &desired)?;
    let summary = pitch_summary(
        before,
        doc,
        region,
        &edits,
        &format!("Transposed {} ({how})", describe(interval)),
    );
    apply_all(&mut draft, edits);
    let map = move |pitch: Pitch| transpose(pitch, interval);
    let inside = event_in(doc, region);
    let mut assumptions = Vec::new();
    if before
        .analysis
        .sites
        .iter()
        .any(|site| site.doc == doc && region.contains_range(site.word) && site.expanded)
    {
        assumptions.push(assumption(
            "variable-contexts",
            "the selected notes belong to a variable; every place that uses it is transposed with it",
        ));
    }
    conclude(
        &draft,
        operation,
        before,
        Report {
            title: format!("Transpose {}", describe(interval)),
            summary,
            assumptions,
            claim: Claim::Pitches(&map),
        },
        &inside,
        None,
        None,
    )
}

pub(super) fn respell(
    input: TransformInput<'_>,
    operation: &Operation,
    policy: SpellingPolicy,
) -> Result<TransformPlan, Refusal> {
    let mut draft = Draft::new(input);
    let before = draft.original_state();
    let doc = input.document;
    let region = items(&before.roots[doc], &before.texts[doc], doc, input.selection)?.range;
    refuse_opaque(&before, doc, region)?;
    refuse_escaping_repetition(&before, doc, region)?;
    let selected = selected_sites(&before, doc, region);
    require_known(&before, &selected)?;
    let changes = |pitch: Pitch| respell_pitch(pitch, policy);
    if !selected.iter().any(|index| {
        before.analysis.sites[*index]
            .resolved
            .is_some_and(|pitch| changes(pitch) != pitch)
    }) {
        return Err(refusal(
            RefusalKind::NothingToChange,
            "nothing-to-respell",
            "every selected pitch is already spelled that way",
            None,
        ));
    }
    let desired = |index: usize, site: &SiteVisit| -> Result<Option<Target>, Refusal> {
        Ok(selected
            .contains(&index)
            .then(|| {
                site.resolved.map(|pitch| Target {
                    pitch: changes(pitch),
                    word: None,
                })
            })
            .flatten())
    };
    let edits = renotate(input.db, &before, &desired)?;
    let respelled = selected
        .iter()
        .filter(|index| {
            before.analysis.sites[**index]
                .resolved
                .is_some_and(|pitch| changes(pitch) != pitch)
        })
        .count();
    let mut summary = vec![format!(
        "Respelled {} with {} (every one sounds as before)",
        plural(respelled, "pitch", "pitches"),
        match policy {
            SpellingPolicy::Sharps => "sharps",
            SpellingPolicy::Flats => "flats",
            SpellingPolicy::Simplest => "the simplest accidentals",
        }
    )];
    summary.extend(
        pitch_summary(&before, doc, region, &edits, "")
            .into_iter()
            .skip(1),
    );
    apply_all(&mut draft, edits);
    let inside = event_in(doc, region);
    conclude(
        &draft,
        operation,
        &before,
        Report {
            title: "Respell pitches".to_owned(),
            summary,
            assumptions: Vec::new(),
            claim: Claim::Pitches(&changes),
        },
        &inside,
        None,
        None,
    )
}

/// Whether a `\name` inside `node` refers to a definition whose value is music — whose pitches
/// would be read differently once the octave mode around it changes.
fn refuse_music_variables(
    state: &State,
    doc: usize,
    node: &SyntaxNode,
    why: &str,
) -> Result<(), Refusal> {
    for call in node
        .descendants()
        .filter(|candidate| candidate.kind() == SyntaxKind::MusicFunctionCall)
    {
        let name = command_name(&call);
        let music = state.analysis.definitions.iter().any(|definition| {
            definition.name == name
                && definition.value.as_ref().is_some_and(|value| {
                    value.kind() != SyntaxKind::SchemeExpr && value.kind() != SyntaxKind::MarkupExpr
                })
        });
        if music {
            return Err(refusal(
                RefusalKind::AmbiguousSemantics,
                "variable-in-octave-mode",
                &format!("`\\{name}` is read in the octave mode around it, so {why} would change its notes too; convert its definition first"),
                Some(Location {
                    document: doc,
                    range: call.text_range().into(),
                }),
            ));
        }
    }
    Ok(())
}

pub(super) fn to_absolute(
    input: TransformInput<'_>,
    operation: &Operation,
) -> Result<TransformPlan, Refusal> {
    let mut draft = Draft::new(input);
    let before = draft.original_state();
    let doc = input.document;
    let range = select::trimmed(&before.texts[doc], input.selection);
    let call = enclosing(&before.roots[doc], range, |node| {
        node.kind() == SyntaxKind::MusicFunctionCall
            && matches!(command_name(node).as_str(), "relative" | "fixed")
    })
    .ok_or_else(|| {
        refusal(
            RefusalKind::UnsupportedSyntax,
            "no-relative",
            "the cursor is not inside `\\relative` or `\\fixed`",
            None,
        )
    })?;
    refuse_opaque(&before, doc, call.text_range())?;
    let command = command_name(&call);
    refuse_music_variables(&before, doc, &call, &format!("removing `\\{command}`"))?;
    let Some(body) = call
        .children()
        .last()
        .filter(|_| call.children().count() >= 2 || command == "relative")
    else {
        return Err(refusal(
            RefusalKind::UnsupportedSyntax,
            "no-body",
            "the command has no music",
            None,
        ));
    };
    let prefix =
        TextRange::new(call.text_range().start(), body.text_range().start()).map_err(|_| {
            refusal(
                RefusalKind::UnsupportedSyntax,
                "no-body",
                "the command has no music",
                None,
            )
        })?;
    let prefix_text = before.texts[doc]
        .get(prefix.start().to_usize()..prefix.end().to_usize())
        .unwrap_or("")
        .trim()
        .to_owned();
    draft.replace(doc, prefix, "");
    let after = draft.current_state()?;
    let edits = {
        let keep = |_: &SiteVisit| Ok(None);
        let desired = keep_pitches(&draft, &before, &after, &keep);
        renotate(input.db, &after, &desired)?
    };
    let marks = edits.len();
    apply_all(&mut draft, edits);
    let inside = event_in(doc, call.text_range());
    conclude(
        &draft,
        operation,
        &before,
        Report {
            title: format!("Convert `\\{command}` to absolute pitches"),
            summary: vec![
                format!("Removed `{prefix_text}`"),
                format!(
                    "Wrote {} so every pitch is unchanged",
                    plural(marks, "octave mark or word", "octave marks and words")
                ),
            ],
            assumptions: Vec::new(),
            claim: Claim::Identity,
        },
        &inside,
        None,
        None,
    )
}

/// `\relative` around absolute music: the block at the cursor, or the selected items.
#[allow(clippy::too_many_lines)] // Each refusal guards a distinct way `\relative` would change the music.
pub(super) fn to_relative(
    input: TransformInput<'_>,
    operation: &Operation,
    reference: Option<&str>,
) -> Result<TransformPlan, Refusal> {
    let mut draft = Draft::new(input);
    let before = draft.original_state();
    let doc = input.document;
    let text = &before.texts[doc];
    let root = &before.roots[doc];
    let selection = select::trimmed(text, input.selection);
    // The music to wrap, and whether braces must be added around it.
    let (region, braces) = if selection.is_empty() {
        let block = enclosing(root, selection, |node| {
            node.kind() == SyntaxKind::SequentialMusic
        })
        .ok_or_else(|| {
            refusal(
                RefusalKind::UnsupportedSyntax,
                "no-block",
                "the cursor is not inside `{ … }` music",
                None,
            )
        })?;
        (block.text_range(), false)
    } else {
        let selected = items(root, text, doc, input.selection)?;
        let single_block = selected.nodes.len() == 1
            && selected.nodes[0].kind() == SyntaxKind::SequentialMusic
            && selected.nodes[0].text_range() == selected.range;
        (selected.range, !single_block)
    };
    refuse_opaque(&before, doc, region)?;
    let node = covering(root, region);
    let mut ancestor = Some(node.clone());
    while let Some(candidate) = ancestor {
        if !region.contains_range(candidate.text_range())
            && candidate.kind() == SyntaxKind::MusicFunctionCall
            && matches!(command_name(&candidate).as_str(), "relative" | "fixed")
        {
            return Err(refusal(
                RefusalKind::UnsupportedSyntax,
                "already-relative",
                &format!(
                    "the music is already inside `\\{}`",
                    command_name(&candidate)
                ),
                Some(Location {
                    document: doc,
                    range: candidate.text_range().into(),
                }),
            ));
        }
        ancestor = candidate.parent();
    }
    let region_nodes: Vec<SyntaxNode> = root
        .descendants()
        .filter(|candidate| region.contains_range(candidate.text_range()))
        .collect();
    for candidate in &region_nodes {
        if candidate.kind() == SyntaxKind::MusicFunctionCall
            && command_name(candidate) == "transpose"
        {
            return Err(refusal(
                RefusalKind::AmbiguousSemantics,
                "transpose-inside",
                "the music contains `\\transpose`, which LilyPond would read before `\\relative`; move it outside first",
                Some(Location {
                    document: doc,
                    range: candidate.text_range().into(),
                }),
            ));
        }
    }
    for candidate in region_nodes.iter().filter(|candidate| {
        candidate
            .parent()
            .is_none_or(|parent| !region.contains_range(parent.text_range()))
    }) {
        refuse_music_variables(&before, doc, candidate, "adding `\\relative`")?;
    }
    let first = before
        .analysis
        .sites
        .iter()
        .find(|site| {
            site.doc == doc
                && region.contains_range(site.word)
                && site.role.is_music()
                && site.mode == OctaveMode::Absolute
        })
        .ok_or_else(|| {
            refusal(
                RefusalKind::NothingToChange,
                "no-pitches",
                "the music holds no pitches",
                None,
            )
        })?;
    let language = first.language.clone();
    let reference_pitch = match reference {
        Some(text) => parse_pitch(input.db, &language, text)
            .ok_or_else(|| invalid("pitch", &format!("`{text}` is not a pitch in `{language}`")))?,
        None => first.resolved.ok_or_else(|| {
            refusal(
                RefusalKind::AmbiguousSemantics,
                "unknown-pitch",
                "the first pitch cannot be established",
                None,
            )
        })?,
    };
    let reference_text = absolute_text(input.db, &language, reference_pitch).ok_or_else(|| {
        invalid(
            "pitch",
            &format!("`{language}` cannot spell the reference pitch"),
        )
    })?;
    if braces {
        draft.replace(doc, TextRange::empty(region.end()), " }");
        draft.replace(
            doc,
            TextRange::empty(region.start()),
            &format!("\\relative {reference_text} {{ "),
        );
    } else {
        draft.replace(
            doc,
            TextRange::empty(region.start()),
            &format!("\\relative {reference_text} "),
        );
    }
    let after = draft.current_state()?;
    let edits = {
        let keep = |_: &SiteVisit| Ok(None);
        let desired = keep_pitches(&draft, &before, &after, &keep);
        renotate(input.db, &after, &desired)?
    };
    let rewritten = edits.len();
    apply_all(&mut draft, edits);
    let inside = event_in(doc, region);
    conclude(
        &draft,
        operation,
        &before,
        Report {
            title: "Convert to `\\relative`".to_owned(),
            summary: vec![
                format!("Wrapped the music in `\\relative {reference_text}`"),
                format!(
                    "Rewrote {} so every pitch is unchanged",
                    plural(rewritten, "octave mark", "octave marks")
                ),
            ],
            assumptions: Vec::new(),
            claim: Claim::Identity,
        },
        &inside,
        None,
        None,
    )
}

#[allow(clippy::too_many_lines)] // Words, then directives: one pass over one document.
pub(super) fn change_language(
    input: TransformInput<'_>,
    operation: &Operation,
    language: &str,
) -> Result<TransformPlan, Refusal> {
    let target = input.db.pitch_names(language).ok_or_else(|| {
        invalid(
            "language",
            &format!("`{language}` is not a note-name language this LilyPond release defines"),
        )
    })?;
    let mut draft = Draft::new(input);
    let before = draft.original_state();
    let doc = input.document;
    let visits: Vec<usize> = before
        .analysis
        .visits
        .iter()
        .enumerate()
        .filter(|(_, visit)| visit.doc == doc)
        .map(|(index, _)| index)
        .collect();
    if visits.is_empty() && input.entry != doc {
        let mut own = input;
        own.entry = doc;
        return change_language(own, operation, language);
    }
    let root = &before.roots[doc];
    if let Some(mode) = root
        .descendants()
        .find(|node| node.kind() == SyntaxKind::ChordModeMusic)
    {
        return Err(refusal(
            RefusalKind::UnsupportedSyntax,
            "chord-mode",
            "the document has chord-mode music, whose note names this transformation does not rewrite",
            Some(Location {
                document: doc,
                range: mode.text_range().into(),
            }),
        ));
    }
    // Every word's language, from every visit; all visits must agree.
    let mut words: BTreeMap<TextSize, String> = BTreeMap::new();
    for (key, word_language) in &before.analysis.word_languages {
        let NodeKey { visit, offset } = *key;
        if before.analysis.visits[visit].doc != doc {
            continue;
        }
        match words.get(&offset) {
            Some(existing) if existing != word_language => {
                return Err(refusal(
                    RefusalKind::AmbiguousSemantics,
                    "several-languages",
                    "the document is read more than once in different languages",
                    None,
                ))
            }
            _ => {
                words.insert(offset, word_language.clone());
            }
        }
    }
    let directives: Vec<LanguageDirective> = root
        .descendants()
        .filter_map(LanguageDirective::cast)
        .collect();
    let mut edits: Vec<TextEdit> = Vec::new();
    let mut converted = 0usize;
    let tokens: Vec<_> = select::word_tokens(root)
        .into_iter()
        .filter(|token| words.contains_key(&token.text_range().start()))
        .collect();
    for token in tokens {
        let word = token.text();
        if matches!(word, "r" | "R" | "s" | "S" | "q") {
            continue;
        }
        let from = &words[&token.text_range().start()];
        let location = Some(Location {
            document: doc,
            range: token.text_range().into(),
        });
        // A word must be read in the language its own document's directives set; one read in a
        // language an included file switched to cannot be converted by editing this document.
        let own = directives
            .iter()
            .rfind(|directive| directive.syntax().text_range().end() <= token.text_range().start())
            .and_then(LanguageDirective::language)
            .map(|literal| literal.value());
        if own.as_deref().is_some_and(|own| own != from) {
            return Err(refusal(
                RefusalKind::AmbiguousSemantics,
                "included-language",
                "an included file changes the language partway through this document",
                location,
            ));
        }
        let table = input.db.pitch_names(from).ok_or_else(|| {
            refusal(
                RefusalKind::UnsupportedSyntax,
                "unknown-language",
                &format!("`{from}` is not a known language"),
                location,
            )
        })?;
        let Some(pitch) = table.get(word) else {
            return Err(refusal(
                RefusalKind::UnsupportedSyntax,
                "not-a-note-name",
                &format!("`{word}` is not a note name in `{from}`"),
                location,
            ));
        };
        let Some(spelled) = spelling_for(target, *pitch) else {
            return Err(refusal(
                RefusalKind::UnsupportedSyntax,
                "unspellable",
                &format!("`{language}` has no note name for `{word}`"),
                location,
            ));
        };
        if spelled != word {
            edits.push(TextEdit::new(token.text_range(), spelled));
            converted += 1;
        }
    }
    let mut summary = vec![format!(
        "Rewrote {} in `{language}`",
        plural(converted, "note name", "note names")
    )];
    let mut assumptions = Vec::new();
    if directives.is_empty() {
        let initial = words
            .values()
            .next()
            .cloned()
            .unwrap_or_else(|| crate::music::DEFAULT_LANGUAGE.to_owned());
        if initial != language || converted > 0 {
            let at = root
                .children()
                .filter(|node| node.kind() == SyntaxKind::Version)
                .map(|node| node.text_range().end())
                .next();
            match at {
                Some(end) => edits.push(TextEdit::insertion(
                    end,
                    format!("\n\\language \"{language}\""),
                )),
                None => edits.push(TextEdit::insertion(
                    TextSize::from(0),
                    format!("\\language \"{language}\"\n"),
                )),
            }
            summary.push(format!("Added `\\language \"{language}\"`"));
        }
    } else {
        for directive in &directives {
            if let Some(literal) = directive.language() {
                if literal.value() != language {
                    edits.push(TextEdit::new(
                        literal.syntax().text_range(),
                        format!("\"{language}\""),
                    ));
                }
            }
        }
        summary.push(format!(
            "Set {} to `{language}`",
            plural(
                directives.len(),
                "`\\language` directive",
                "`\\language` directives"
            )
        ));
    }
    if before
        .analysis
        .visits
        .iter()
        .any(|visit| visit.doc == doc && visit.included_from.is_some())
    {
        assumptions.push(assumption(
            "including-files",
            "this file is included by another; the language it now sets also applies to what that file reads after the include",
        ));
    }
    draft.apply(doc, edits);
    let whole = TextRange::new(TextSize::from(0), select::size(before.texts[doc].len()))
        .unwrap_or_else(|_| TextRange::empty(TextSize::from(0)));
    let inside = event_in(doc, whole);
    let _ = semitones;
    conclude(
        &draft,
        operation,
        &before,
        Report {
            title: format!("Change note names to `{language}`"),
            summary,
            assumptions,
            claim: Claim::Identity,
        },
        &inside,
        None,
        None,
    )
}
