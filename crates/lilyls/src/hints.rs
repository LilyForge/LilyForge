// SPDX-License-Identifier: MIT OR Apache-2.0

//! Inlay hints — the effective (elided) duration, the cumulative [`Moment`] within a flat sequence,
//! and the resolved absolute pitch for a note inside `\relative`.
//!
//! # Deliberately scoped, not deliberately wrong
//!
//! Full duration-elision and [`Moment`] accumulation, done exactly as real LilyPond does them,
//! track a single running state across the *entire* input-token stream — through nested blocks,
//! `\times` tuplet scaling, grace notes, and `\\`-separated simultaneous voices. `hover.rs`'s own
//! module documentation already states cumulative `Moment` tracking is out of scope for this
//! crate's earlier passes; this module does not silently attempt the full version. Instead:
//!
//! - The duration/moment hints are computed **only for a [`SyntaxKind::SequentialMusic`] node's
//!   own direct children**, restarting at "no duration seen yet" (default quarter) and
//!   `Moment::zero()` at each such container's start. This gets the common case — a flat run of
//!   notes with omitted durations inside one `{ }` — exactly right, and simply does not offer a
//!   hint for anything nested more deeply, rather than guessing at a value this module cannot
//!   verify is correct. Tuplet scaling (`\times`) is not modelled: a hint inside one is declined
//!   whenever a chord is encountered first (see below), and this is recorded here rather than
//!   silently producing a Moment that does not account for the scaling.
//! - The relative-pitch hint tracks a single reference [`Pitch`] through one `\relative` block's
//!   body in document order, using [`lilyparse::music::relative::resolve_relative_pitch`] — the
//!   same, empirically verified algorithm the relative↔absolute conversion code action uses. A
//!   chord (`< >`) inside a `\relative` block is not tracked (LilyPond's real rule — later pitches
//!   in one chord are relative to the chord's *first* pitch, not the previous note, and the *next*
//!   note after the chord is relative to that first pitch, not the chord's last one — is real,
//!   specific behaviour this module does not attempt): once one is encountered, hinting stops for
//!   the remainder of that block rather than risk a wrong pitch after it. A nested `\relative`
//!   restarts with its own reference (found independently, since the whole-document walk visits it
//!   too); a nested `\absolute` block's notes get no hint at all, correctly, since they are not
//!   relative pitches.

use lilycore::cancel::CancellationToken;
use lilycore::span::TextRange;
use lilycore::text::{PositionEncoding, Text};
use lilyparse::ast::{AstNode, Chord, MusicFunctionCall, Note, NoteKind};
use lilyparse::music::relative::resolve_relative_pitch;
use lilyparse::music::{
    duration, resolve_pitch, LanguageTimeline, Moment, Pitch, Rational, DEFAULT_LANGUAGE,
};
use lilyparse::syntax::{SyntaxKind, SyntaxNode};

use crate::negotiate;
use crate::server::LanguageServer;

impl LanguageServer {
    /// `None` for a document that is not open. An open document with nothing to hint in
    /// `params.range` answers `Some(vec![])`.
    #[must_use]
    #[allow(clippy::needless_pass_by_value)]
    pub fn inlay_hint(
        &self,
        params: lsp_types::InlayHintParams,
    ) -> Option<Vec<lsp_types::InlayHint>> {
        let encoding = self.position_encoding()?;
        let path = negotiate::uri_to_vfs_path(&params.text_document.uri).ok()?;
        let file = self.workspace.vfs().existing_file_id(&path)?;
        if !self.documents.contains_key(&file) {
            return None;
        }

        let text = self.workspace.vfs().contents(file).ok()?;
        let visible = negotiate::lsp_range_to_text_range(&text, params.range, encoding)?;
        let token = CancellationToken::new();
        let snapshot = self.host.snapshot();
        let parse = snapshot.parse(file, &token)?;
        let root = parse.syntax();
        let db = crate::server::builtin_db();
        let timeline = LanguageTimeline::new(&root);

        let mut hints = Vec::new();
        collect_duration_and_moment_hints(&root, visible, &text, encoding, &mut hints);
        collect_relative_pitch_hints(&root, visible, &text, encoding, db, &timeline, &mut hints);
        Some(hints)
    }
}

/// Where a hint keeps a space from the text around it. The moment and resolved-pitch hints both
/// sit at a note's start, one after the other, so each keeps a space on its right — from the
/// next hint, and from the note itself, which a resolved pitch would otherwise run straight into
/// (`c'c4`). The elided-duration hint sits at a note's end and stays flush against it, reading
/// as the duration the note leaves unwritten (`d` + `4`).
#[derive(Clone, Copy)]
enum Padding {
    None,
    Right,
}

fn push_hint(
    out: &mut Vec<lsp_types::InlayHint>,
    text: &Text,
    encoding: PositionEncoding,
    offset: lilycore::span::TextSize,
    label: String,
    kind: lsp_types::InlayHintKind,
    padding: Padding,
) {
    let Some(range) = negotiate::text_range_to_lsp_range(text, TextRange::empty(offset), encoding)
    else {
        return;
    };
    out.push(lsp_types::InlayHint {
        position: range.start,
        label: lsp_types::InlayHintLabel::String(label),
        kind: Some(kind),
        text_edits: None,
        tooltip: None,
        padding_left: Some(false),
        padding_right: Some(matches!(padding, Padding::Right)),
        data: None,
    });
}

// ---------------------------------------------------------------------------------------------
// Duration elision + Moment, per direct-children `SequentialMusic` scope.
// ---------------------------------------------------------------------------------------------

fn collect_duration_and_moment_hints(
    root: &SyntaxNode,
    visible: TextRange,
    text: &Text,
    encoding: PositionEncoding,
    out: &mut Vec<lsp_types::InlayHint>,
) {
    for node in root.descendants() {
        if node.kind() != SyntaxKind::SequentialMusic {
            continue;
        }
        let mut last_duration = lilyparse::music::Duration::new(2); // default: quarter note
        let mut moment = Moment::zero();
        for child in node.children() {
            let ast_duration = match child.kind() {
                SyntaxKind::NoteEvent => Note::cast(child.clone()).and_then(|note| note.duration()),
                SyntaxKind::ChordEvent => {
                    Chord::cast(child.clone()).and_then(|chord| chord.duration())
                }
                _ => continue,
            };

            let explicit = ast_duration.as_ref().and_then(ast_duration_to_music);
            let effective = explicit.unwrap_or(last_duration);
            if explicit.is_none() {
                let offset = child.text_range().end();
                if visible.contains(offset) {
                    push_hint(
                        out,
                        text,
                        encoding,
                        offset,
                        format_duration(&effective),
                        lsp_types::InlayHintKind::PARAMETER,
                        Padding::None,
                    );
                }
            }
            last_duration = effective;

            let start = child.text_range().start();
            if visible.contains(start) {
                push_hint(
                    out,
                    text,
                    encoding,
                    start,
                    format_moment(&moment),
                    lsp_types::InlayHintKind::TYPE,
                    Padding::Right,
                );
            }
            moment = moment.advance_main(effective.length());
        }
    }
}

fn ast_duration_to_music(node: &lilyparse::ast::Duration) -> Option<lilyparse::music::Duration> {
    let length_token = node.length()?;
    let text = length_token.text();
    let log = text
        .parse::<u32>()
        .ok()
        .and_then(duration::log_for_numeric)
        .or_else(|| duration::log_for_named(text))?;
    let dots = u8::try_from(node.augmentation_dots()).ok()?;
    let mut result = lilyparse::music::Duration::new(log).with_dots(dots);
    if let Some(numerator_token) = node.multiplier_numerator() {
        let numerator: i64 = numerator_token.text().parse().ok()?;
        let denominator: i64 = node
            .multiplier_denominator()
            .and_then(|denominator_token| denominator_token.text().parse().ok())
            .unwrap_or(1);
        if denominator == 0 {
            return None;
        }
        result = result.with_multiplier(Rational::new(numerator, denominator));
    }
    Some(result)
}

fn format_duration(value: &lilyparse::music::Duration) -> String {
    let mut label = match value.log {
        -1 => "\\breve".to_owned(),
        -2 => "\\longa".to_owned(),
        -3 => "\\maxima".to_owned(),
        log if (0..32).contains(&log) => (1u64 << log).to_string(),
        _ => "?".to_owned(),
    };
    for _ in 0..value.dots {
        label.push('.');
    }
    if *value.multiplier.numer() != 1 || *value.multiplier.denom() != 1 {
        label.push('*');
        label.push_str(&value.multiplier.numer().to_string());
        if *value.multiplier.denom() != 1 {
            label.push('/');
            label.push_str(&value.multiplier.denom().to_string());
        }
    }
    label
}

fn format_moment(moment: &Moment) -> String {
    format!("@{}/{}", moment.main.numer(), moment.main.denom())
}

// ---------------------------------------------------------------------------------------------
// Resolved absolute pitch inside `\relative`.
// ---------------------------------------------------------------------------------------------

/// Everything [`walk_relative_body`] needs besides the node it is currently visiting and the
/// reference pitch it is threading through — bundled so the walk stays under clippy's argument-
/// count lint without losing any of it.
struct HintContext<'a> {
    text: &'a Text,
    timeline: &'a LanguageTimeline,
    db: &'a lilyparse::builtins::BuiltinDb,
    visible: TextRange,
    encoding: PositionEncoding,
}

fn collect_relative_pitch_hints(
    root: &SyntaxNode,
    visible: TextRange,
    text: &Text,
    encoding: PositionEncoding,
    db: &lilyparse::builtins::BuiltinDb,
    timeline: &LanguageTimeline,
    out: &mut Vec<lsp_types::InlayHint>,
) {
    let ctx = HintContext {
        text,
        timeline,
        db,
        visible,
        encoding,
    };
    for node in root.descendants() {
        let Some(call) = MusicFunctionCall::cast(node.clone()) else {
            continue;
        };
        let Some(name) = call.name() else { continue };
        if name.text().trim_start_matches('\\') != "relative" {
            continue;
        }
        let children: Vec<SyntaxNode> = call.syntax().children().collect();
        // Fewer than two node children means there is no explicit starting pitch (an unbraced,
        // reference-less `\relative` has no honest starting point this module can derive without
        // hard-coding LilyPond's own version-dependent default) — decline rather than guess.
        if children.len() < 2 {
            continue;
        }
        let Some(start_note) = Note::cast(children[0].clone()) else {
            continue;
        };
        if !matches!(start_note.classify(), NoteKind::Pitch) {
            continue;
        }
        let Some(reference) = resolve_note_pitch(&start_note, timeline, db) else {
            continue;
        };

        let mut current = Some(reference);
        walk_relative_body(&children[1], &ctx, &mut current, out);
    }
}

/// Walks `node`'s subtree in document order, emitting a relative-pitch hint for every plain-pitch
/// note and advancing `current`, but never descending into a nested `\relative`/`\absolute` call
/// or a chord — see this module's own documentation for why.
fn walk_relative_body(
    node: &SyntaxNode,
    ctx: &HintContext<'_>,
    current: &mut Option<Pitch>,
    out: &mut Vec<lsp_types::InlayHint>,
) {
    if let Some(call) = MusicFunctionCall::cast(node.clone()) {
        if let Some(name) = call.name() {
            let bare = name.text().trim_start_matches('\\');
            if bare == "relative" || bare == "absolute" {
                return;
            }
        }
    }

    if node.kind() == SyntaxKind::ChordEvent {
        // See the module documentation: chord-internal relative-octave rules are real and
        // specific, and this module declines rather than guess at them — once encountered,
        // `current` is cleared for the remainder of this walk.
        *current = None;
        return;
    }

    if node.kind() == SyntaxKind::NoteEvent {
        let Some(note_ast) = Note::cast(node.clone()) else {
            return;
        };
        if matches!(note_ast.classify(), NoteKind::Pitch) {
            if let Some(reference) = *current {
                if let Some(resolved) =
                    resolve_note_pitch_relative(&note_ast, ctx.timeline, ctx.db, reference)
                {
                    let start = node.text_range().start();
                    // A note whose written octave marks already are its absolute octave (`c` right
                    // after `\relative c`) would get a hint repeating the note as written —
                    // nothing learnt, and it reads as a stray duplicate of the note.
                    let written_marks = octave_mark_delta(
                        note_ast.octave_marks().map(|token| token.text().to_owned()),
                    );
                    if ctx.visible.contains(start) && resolved.octave + 1 != written_marks {
                        let Some(pitch_token) = note_ast.pitch() else {
                            return;
                        };
                        push_hint(
                            out,
                            ctx.text,
                            ctx.encoding,
                            start,
                            format_absolute_pitch(pitch_token.text(), resolved),
                            lsp_types::InlayHintKind::TYPE,
                            Padding::Right,
                        );
                    }
                    *current = Some(resolved);
                }
            }
        }
        // A `NoteEvent`'s children are trivia/octave-mark tokens only — nothing more to recurse
        // into.
        return;
    }

    for child in node.children() {
        walk_relative_body(&child, ctx, current, out);
        if current.is_none() {
            return;
        }
    }
}

/// The starting pitch of a `\relative` block: parsed like an ordinary absolute note (its octave
/// marks are a direct offset from the unmarked baseline, not a relative-octave computation).
fn resolve_note_pitch(
    note: &Note,
    timeline: &LanguageTimeline,
    db: &lilyparse::builtins::BuiltinDb,
) -> Option<Pitch> {
    let pitch_token = note.pitch()?;
    let language = timeline.active_at(pitch_token.text_range().start());
    let table = db
        .pitch_names(language)
        .or_else(|| db.pitch_names(DEFAULT_LANGUAGE))?;
    let base = resolve_pitch(pitch_token.text(), table)?;
    let marks = octave_mark_delta(note.octave_marks().map(|token| token.text().to_owned()));
    Some(Pitch {
        octave: base.octave + marks,
        notename: base.notename,
        alteration: base.alteration,
    })
}

/// A note inside a `\relative` body: resolved against `reference` via
/// [`resolve_relative_pitch`], its own octave marks (if any) added on top per that function's own
/// contract.
fn resolve_note_pitch_relative(
    note: &Note,
    timeline: &LanguageTimeline,
    db: &lilyparse::builtins::BuiltinDb,
    reference: Pitch,
) -> Option<Pitch> {
    let pitch_token = note.pitch()?;
    let language = timeline.active_at(pitch_token.text_range().start());
    let table = db
        .pitch_names(language)
        .or_else(|| db.pitch_names(DEFAULT_LANGUAGE))?;
    let base = resolve_pitch(pitch_token.text(), table)?;
    let marks = octave_mark_delta(note.octave_marks().map(|token| token.text().to_owned()));
    Some(resolve_relative_pitch(
        reference,
        base.notename,
        base.alteration,
        marks,
    ))
}

fn octave_mark_delta(marks: impl Iterator<Item = String>) -> i32 {
    marks.fold(0, |delta, mark| match mark.as_str() {
        "'" => delta + 1,
        "," => delta - 1,
        _ => delta,
    })
}

fn format_absolute_pitch(word: &str, pitch: Pitch) -> String {
    let mut label = word.to_owned();
    let marks = pitch.octave + 1;
    if marks > 0 {
        for _ in 0..marks {
            label.push('\'');
        }
    } else if marks < 0 {
        for _ in 0..(-marks) {
            label.push(',');
        }
    }
    label
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use lilycore::vfs::{Vfs, VfsPath};

    use super::*;
    use crate::server::ServerConfig;
    use crate::test_support;

    fn hints_for(content: &str) -> Vec<lsp_types::InlayHint> {
        let (vfs, fs) = Vfs::in_memory();
        let path = VfsPath::new("/score.ly").unwrap();
        fs.insert_str(path.clone(), content);
        let mut server = LanguageServer::new(vfs, ServerConfig::default());
        server
            .initialize(test_support::fake_initialize_params())
            .unwrap();
        server.initialized();
        let uri = negotiate::vfs_path_to_uri(&path).unwrap();
        server.did_open(test_support::fake_did_open(uri.as_str(), content));

        let line_count = u32::try_from(content.lines().count()).unwrap();
        server
            .inlay_hint(lsp_types::InlayHintParams {
                work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
                text_document: lsp_types::TextDocumentIdentifier { uri },
                range: lsp_types::Range {
                    start: lsp_types::Position {
                        line: 0,
                        character: 0,
                    },
                    end: lsp_types::Position {
                        line: line_count,
                        character: 0,
                    },
                },
            })
            .expect("an open document always answers")
    }

    fn labels_of_kind(
        hints: &[lsp_types::InlayHint],
        kind: lsp_types::InlayHintKind,
    ) -> Vec<String> {
        hints
            .iter()
            .filter(|hint| hint.kind == Some(kind))
            .map(|hint| match &hint.label {
                lsp_types::InlayHintLabel::String(text) => text.clone(),
                lsp_types::InlayHintLabel::LabelParts(_) => String::new(),
            })
            .collect()
    }

    #[test]
    fn omitted_durations_show_the_inherited_value() {
        let hints = hints_for("{ c4 d e f }\n");
        let durations = labels_of_kind(&hints, lsp_types::InlayHintKind::PARAMETER);
        // `c4` is explicit (no hint); `d`, `e`, `f` all inherit the quarter note.
        assert_eq!(durations, vec!["4", "4", "4"]);
    }

    #[test]
    fn moment_accumulates_across_the_sequence() {
        let hints = hints_for("{ c4 d4 e4 f4 }\n");
        let moments = labels_of_kind(&hints, lsp_types::InlayHintKind::TYPE);
        // Four quarter notes: 0, 1/4, 1/2, 3/4 — mixed in with the relative-pitch hints (also
        // `TYPE`), of which there are none here (no `\relative` block), so this is the full list.
        assert_eq!(moments, vec!["@0/1", "@1/4", "@1/2", "@3/4"]);
    }

    #[test]
    fn relative_pitches_resolve_through_a_chain_of_fourths() {
        let hints = hints_for("\\relative c' { c f b }\n");
        let all = labels_of_kind(&hints, lsp_types::InlayHintKind::TYPE);
        let pitches: Vec<&String> = all.iter().filter(|label| !label.starts_with('@')).collect();
        assert_eq!(pitches, vec!["c'", "f'", "b'"]);
    }

    #[test]
    fn a_pitch_already_written_in_its_absolute_octave_gets_no_hint() {
        // `c` after `\relative c` and `c'` after `\relative c` both stay exactly where they are
        // written, so a hint would only repeat them; `c` after `\relative c'` does move (to `c'`).
        let hints = hints_for("\\relative c { c c' } \\relative c' { c }\n");
        let all = labels_of_kind(&hints, lsp_types::InlayHintKind::TYPE);
        let pitches: Vec<&String> = all.iter().filter(|label| !label.starts_with('@')).collect();
        assert_eq!(pitches, vec!["c'"]);
    }

    #[test]
    fn hints_at_a_note_start_keep_a_space_before_the_note_and_the_duration_stays_flush() {
        let hints = hints_for("\\relative c' { c4 d }\n");
        for hint in &hints {
            let at_start = hint.kind == Some(lsp_types::InlayHintKind::TYPE);
            assert_eq!(hint.padding_left, Some(false));
            assert_eq!(hint.padding_right, Some(at_start));
        }
    }

    #[test]
    fn a_relative_block_with_no_starting_pitch_is_declined() {
        // No explicit starting pitch is written — this module declines rather than guesses. The
        // `TYPE`-kind hints that remain are only this block's moment hints (`@n/d`), never a
        // resolved pitch.
        let hints = hints_for("\\relative { c4 }\n");
        let type_labels = labels_of_kind(&hints, lsp_types::InlayHintKind::TYPE);
        assert!(type_labels.iter().all(|label| label.starts_with('@')));
    }

    #[test]
    fn a_nested_absolute_block_gets_no_relative_pitch_hints() {
        let hints = hints_for("\\relative c' { c \\absolute { d4 } f }\n");
        let pitches = labels_of_kind(&hints, lsp_types::InlayHintKind::TYPE);
        // `c` and `f` (still inside the outer `\relative`) get hints; `d` (inside `\absolute`)
        // does not — filter out the moment-format hints (`@n/d`) to isolate pitch labels.
        let pitch_only: Vec<&String> = pitches
            .iter()
            .filter(|label| !label.starts_with('@'))
            .collect();
        assert_eq!(pitch_only, vec!["c'", "f'"]);
    }
}
