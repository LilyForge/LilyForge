// SPDX-License-Identifier: MIT OR Apache-2.0

//! Sounding a glissando's run as one continuous bend.
//!
//! The expressive interpretation (`crates/lilyplay/performer/lilyforge-expressive.ly`) decides
//! everything musical about a glissando: where the slide starts, how long the written note keeps,
//! where it lands. It has to write the slide as a **chromatic run of notes**, because nothing
//! LilyPond performs writes a pitch bend of the music's own, and a run of struck semitones is not
//! what a glissando sounds like. It marks each step of the run, and the performance trace records
//! the mark ([`crate::performance::PerformedNote::slide`]).
//!
//! [`render`] replaces each marked run with what the run stands for: the written note, held until
//! the target's onset, bending continuously from its own onset to the target's pitch — a glissando
//! lasts its written note's whole length, and the run is that same line in semitone steps.
//!
//! A semitone has no pitch between its two notes, so the interpretation writes its run as one copy
//! of the written note **tied** to it: the MIDI file holds the written note, and the trace records
//! the marked copy with no note-on of its own. Such a run has no step to remove; the copy only says
//! that the note slides.
//! It is the one place playback rewrites what LilyPond wrote, and it rewrites only this — ADR-0013,
//! as amended — so the MIDI file on disk keeps the chromatic run.
//!
//! # When a run stays chromatic
//!
//! A pitch bend moves every note of a channel, and LilyPond gives each staff one channel. A run is
//! therefore rendered only when nothing else could be moved with it, and is otherwise left exactly
//! as LilyPond wrote it — counted in [`SlideReport::stepped`], never guessed at:
//!
//! - another note of the channel, in any track, sounds between the written note's onset and the
//!   target's, or starts with the target;
//! - the channel already bends in that span (LilyPond bends a microtonal note);
//! - the leap is wider than [`MAX_RANGE`] semitones;
//! - the run is not a written note, then its steps back to back, then the target.
//!
//! # The bend range
//!
//! General MIDI bends two semitones either way. A wider leap sets the range with registered
//! parameter 0 before the written note and restores the default after the target's onset, so a
//! channel outside a slide bends exactly as LilyPond expects.

use std::collections::HashMap;

use crate::performance::Performance;
use crate::smf::{ChannelKind, ChannelMessage, EventKind, MidiFile, TrackEvent};

/// The widest leap sounded as one bend, in semitones: the largest pitch-bend range General MIDI
/// synthesizers commonly honour. A wider glissando keeps its chromatic run.
pub const MAX_RANGE: u8 = 24;

/// The pitch-bend range General MIDI starts every channel with, in semitones.
pub const DEFAULT_RANGE: u8 = 2;

/// Pitch-bend events per semitone of a slide, at most one per tick.
const STEPS_PER_SEMITONE: u64 = 32;

const BEND_CENTRE: u16 = 8192;

/// What [`render`] did with the runs it found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SlideReport {
    /// Runs sounded as one bending note.
    pub rendered: usize,
    /// Runs left as LilyPond wrote them, for one of the reasons in the module documentation.
    pub stepped: usize,
}

/// One note of one track: where its note-on and note-off are.
#[derive(Debug, Clone, Copy)]
struct Note {
    on: usize,
    off: Option<usize>,
    on_tick: u64,
    off_tick: u64,
    channel: u8,
    key: u8,
    step: bool,
}

/// One run: the written note, its steps, the target, and the tick its first marked note sits at —
/// the first step's onset, or a tied copy's moment — which places the run inside the written note.
#[derive(Debug, Clone)]
struct Run<'a> {
    head: Option<&'a Note>,
    steps: Vec<&'a Note>,
    target: Option<&'a Note>,
    start: u64,
}

/// An event to add to a track, ordered before the original event `before` at its tick.
#[derive(Debug, Clone, Copy)]
struct Insertion {
    tick: u64,
    before: usize,
    message: ChannelMessage,
}

/// `file` with every marked run of score `score` in `performance` sounded as one bending note.
///
/// Pairs the trace's slide steps with note-ons exactly as [`crate::mapping`] pairs notes: by the
/// tick LilyPond writes for the moment, by key, and by staff when the track names one. A trace from
/// another build pairs with nothing and changes nothing.
#[must_use]
pub fn render(file: &MidiFile, performance: &Performance, score: u32) -> (MidiFile, SlideReport) {
    let mut steps: HashMap<(u64, u8), Vec<Option<&str>>> = HashMap::new();
    for note in performance
        .notes
        .iter()
        .filter(|note| note.score == score && note.slide && note.grace.is_zero())
    {
        if let Some(tick) = note.moment.midi_tick(file.ppq) {
            steps
                .entry((tick, note.key))
                .or_default()
                .push(note.staff.as_deref());
        }
    }
    let mut report = SlideReport::default();
    if steps.is_empty() {
        return (file.clone(), report);
    }

    let staffs: Vec<Option<&str>> = file
        .tracks
        .iter()
        .map(|track| {
            track
                .name
                .as_deref()
                .and_then(|name| name.split(':').next())
                .filter(|staff| !staff.is_empty())
        })
        .collect();
    let notes: Vec<Vec<Note>> = file
        .tracks
        .iter()
        .zip(&staffs)
        .map(|(track, staff)| {
            notes_of(&track.events, |tick, key| {
                claim(&mut steps, tick, key, *staff)
            })
        })
        .collect();
    // What no note-on claimed is a tied copy: a step inside a note that is still sounding.
    let mut tied: Vec<Vec<(u64, usize)>> = vec![Vec::new(); notes.len()];
    for (index, track_notes) in notes.iter().enumerate() {
        for (position, note) in track_notes.iter().enumerate() {
            let inside = steps.iter().find_map(|((tick, key), candidates)| {
                let ours = candidates.iter().any(|candidate| {
                    staffs[index].is_none() || candidate.is_none() || *candidate == staffs[index]
                });
                (ours && *key == note.key && note.on_tick < *tick && *tick < note.off_tick)
                    .then_some(*tick)
            });
            if let Some(tick) = inside {
                if claim(&mut steps, tick, note.key, staffs[index]) {
                    tied[index].push((tick, position));
                }
            }
        }
    }

    let mut rendered = file.clone();
    for (index, track_notes) in notes.iter().enumerate() {
        let mut removed = vec![false; file.tracks[index].events.len()];
        let mut insertions = Vec::new();
        for run in runs(track_notes, &tied[index]) {
            if renderable(file, &notes, index, &run) {
                bend(&run, &mut removed, &mut insertions);
                report.rendered += 1;
            } else {
                report.stepped += 1;
            }
        }
        if !insertions.is_empty() {
            rendered.tracks[index].events =
                rewrite(&file.tracks[index].events, &removed, &insertions);
        }
    }
    (rendered, report)
}

/// Take one slide step of `(tick, key)` for a track of `staff`, if the trace has one: one of that
/// staff when the track names it and the trace has one, otherwise any — [`crate::mapping`]'s rule.
fn claim(
    steps: &mut HashMap<(u64, u8), Vec<Option<&str>>>,
    tick: u64,
    key: u8,
    staff: Option<&str>,
) -> bool {
    let Some(candidates) = steps.get_mut(&(tick, key)) else {
        return false;
    };
    let position = staff
        .and_then(|staff| {
            candidates
                .iter()
                .position(|candidate| *candidate == Some(staff))
        })
        .or_else(|| (!candidates.is_empty()).then_some(0));
    position.is_some_and(|position| {
        candidates.remove(position);
        true
    })
}

/// Every note of a track, in note-on order, note-offs paired first-in first-out per channel and
/// key. `is_step` says whether a note-on is a slide step.
fn notes_of(events: &[TrackEvent], mut is_step: impl FnMut(u64, u8) -> bool) -> Vec<Note> {
    let mut notes: Vec<Note> = Vec::new();
    let mut open: HashMap<(u8, u8), Vec<usize>> = HashMap::new();
    for (index, event) in events.iter().enumerate() {
        let EventKind::Channel(message) = event.kind else {
            continue;
        };
        match message.kind {
            ChannelKind::NoteOn { key, .. } => {
                open.entry((message.channel, key))
                    .or_default()
                    .push(notes.len());
                notes.push(Note {
                    on: index,
                    off: None,
                    on_tick: event.tick,
                    off_tick: u64::MAX,
                    channel: message.channel,
                    key,
                    step: is_step(event.tick, key),
                });
            }
            ChannelKind::NoteOff { key, .. } => {
                if let Some(pending) = open.get_mut(&(message.channel, key)) {
                    if !pending.is_empty() {
                        let note = &mut notes[pending.remove(0)];
                        note.off = Some(index);
                        note.off_tick = event.tick;
                    }
                }
            }
            _ => {}
        }
    }
    notes
}

/// Each run of consecutive steps on one channel of a track, with the notes around it: the one
/// before the first step and the one after the last, when there are such notes — and each tied
/// run, `(tick, index of the written note)`, with the note after the written one.
fn runs<'a>(notes: &'a [Note], tied: &[(u64, usize)]) -> Vec<Run<'a>> {
    let mut by_channel: HashMap<u8, Vec<&Note>> = HashMap::new();
    for note in notes {
        by_channel.entry(note.channel).or_default().push(note);
    }
    let mut channels: Vec<u8> = by_channel.keys().copied().collect();
    channels.sort_unstable();
    let mut found = Vec::new();
    for channel in channels {
        let list = &by_channel[&channel];
        let mut index = 0;
        while index < list.len() {
            if !list[index].step {
                index += 1;
                continue;
            }
            let start = index;
            while index < list.len() && list[index].step {
                index += 1;
            }
            found.push(Run {
                head: start.checked_sub(1).map(|before| list[before]),
                steps: list[start..index].to_vec(),
                target: list.get(index).copied(),
                start: list[start].on_tick,
            });
        }
    }
    for (tick, index) in tied {
        let head = &notes[*index];
        found.push(Run {
            head: Some(head),
            steps: Vec::new(),
            target: notes[index + 1..]
                .iter()
                .find(|note| note.channel == head.channel),
            start: *tick,
        });
    }
    found
}

/// Whether a run can be sounded as one bend: see the module documentation.
fn renderable(file: &MidiFile, notes: &[Vec<Note>], track: usize, run: &Run<'_>) -> bool {
    let (Some(head), Some(target)) = (run.head, run.target) else {
        return false;
    };
    let steps = &run.steps;
    let leap = i16::from(target.key) - i16::from(head.key);
    // The written note ends where the steps begin, or — tied — sounds on past the slide's start;
    // the steps follow one another; and the last of them, or the written note, ends by the target.
    let (sustained, landed) = match (steps.first(), steps.last()) {
        (Some(first), Some(last)) => (
            head.off_tick <= first.on_tick,
            last.off.is_some() && last.off_tick <= target.on_tick,
        ),
        _ => (run.start < head.off_tick, head.off_tick <= target.on_tick),
    };
    let shaped = head.off.is_some()
        && head.on_tick < run.start
        && run.start < target.on_tick
        && sustained
        && landed
        && steps
            .windows(2)
            .all(|pair| pair[0].off.is_some() && pair[0].off_tick <= pair[1].on_tick)
        && (1..=i16::from(MAX_RANGE)).contains(&leap.abs());
    if !shaped {
        return false;
    }

    let channel = head.channel;
    let (from, to) = (head.on_tick, target.on_tick);
    let ours = |index: usize, note: &Note| {
        index == track
            && (note.on == head.on || note.on == target.on || steps.iter().any(|s| s.on == note.on))
    };
    let crowded = notes.iter().enumerate().any(|(index, list)| {
        list.iter().any(|note| {
            note.channel == channel
                && !ours(index, note)
                && note.on_tick <= to
                && note.off_tick > from
        })
    });
    let bent = file.tracks.iter().any(|track| {
        track.events.iter().any(|event| {
            matches!(
                event.kind,
                EventKind::Channel(ChannelMessage {
                    channel: c,
                    kind: ChannelKind::PitchBend { .. },
                }) if c == channel && (from..=to).contains(&event.tick)
            )
        })
    });
    !crowded && !bent
}

/// Record the edits that sound one run as a bend: the steps and the written note's own note-off
/// removed; the range set before the written note when the leap needs more than the default; the
/// bend ramp over the written note, from its onset; and at the target's onset, before it sounds, the written
/// note released and the bend and range restored.
fn bend(run: &Run<'_>, removed: &mut [bool], insertions: &mut Vec<Insertion>) {
    let (Some(head), Some(target)) = (run.head, run.target) else {
        return;
    };
    let Some(head_off) = head.off else {
        return;
    };
    let channel = head.channel;
    let message = |kind| ChannelMessage { channel, kind };
    let leap = i32::from(target.key) - i32::from(head.key);
    let range = u8::try_from(leap.unsigned_abs())
        .unwrap_or(MAX_RANGE)
        .max(DEFAULT_RANGE);

    removed[head_off] = true;
    for step in &run.steps {
        removed[step.on] = true;
        if let Some(off) = step.off {
            removed[off] = true;
        }
    }

    if range != DEFAULT_RANGE {
        for kind in range_messages(range) {
            insertions.push(Insertion {
                tick: head.on_tick,
                before: head.on,
                message: message(kind),
            });
        }
    }

    // A glissando lasts its written note's whole length: the pitch leaves the written note at its
    // onset and travels in a straight line to the target's, which it reaches as the target sounds.
    // The run the interpretation wrote is the same line in semitone steps; this is it unbroken.
    let span = target.on_tick - head.on_tick;
    let count = (u64::from(leap.unsigned_abs()) * STEPS_PER_SEMITONE)
        .min(span)
        .max(2);
    for index in 1..count {
        insertions.push(Insertion {
            tick: head.on_tick + span * index / count,
            before: target.on,
            message: message(ChannelKind::PitchBend {
                value: bend_value(leap, index, count, range),
            }),
        });
    }

    insertions.push(Insertion {
        tick: target.on_tick,
        before: target.on,
        message: message(ChannelKind::NoteOff {
            key: head.key,
            velocity: 64,
        }),
    });
    insertions.push(Insertion {
        tick: target.on_tick,
        before: target.on,
        message: message(ChannelKind::PitchBend { value: BEND_CENTRE }),
    });
    if range != DEFAULT_RANGE {
        for kind in range_messages(DEFAULT_RANGE) {
            insertions.push(Insertion {
                tick: target.on_tick,
                before: target.on,
                message: message(kind),
            });
        }
    }
}

/// Registered parameter 0, the pitch-bend range, set to `semitones`, and the parameter selection
/// then returned to null so that no later data entry changes it by accident.
fn range_messages(semitones: u8) -> [ChannelKind; 6] {
    let controller = |controller, value| ChannelKind::Controller { controller, value };
    [
        controller(101, 0),
        controller(100, 0),
        controller(6, semitones),
        controller(38, 0),
        controller(101, 127),
        controller(100, 127),
    ]
}

/// The 14-bit bend that has travelled `index` of `count` parts of `leap` semitones, at `range`.
fn bend_value(leap: i32, index: u64, count: u64, range: u8) -> u16 {
    let offset = i64::from(leap) * i64::try_from(index).unwrap_or(i64::MAX) * 8192
        / (i64::try_from(count).unwrap_or(1) * i64::from(range));
    u16::try_from((i64::from(BEND_CENTRE) + offset).clamp(0, 16383)).unwrap_or(BEND_CENTRE)
}

/// `events` without the `removed` ones and with the `insertions`, each placed before the original
/// event it names at its own tick. Original events keep their order.
fn rewrite(events: &[TrackEvent], removed: &[bool], insertions: &[Insertion]) -> Vec<TrackEvent> {
    let mut ordered: Vec<((u64, usize), TrackEvent)> = events
        .iter()
        .enumerate()
        .filter(|(index, _)| !removed[*index])
        .map(|(index, event)| ((event.tick, 2 * index + 1), *event))
        .collect();
    ordered.extend(insertions.iter().map(|insertion| {
        (
            (insertion.tick, 2 * insertion.before),
            TrackEvent {
                tick: insertion.tick,
                kind: EventKind::Channel(insertion.message),
            },
        )
    }));
    // Stable, so insertions at one place keep the order they were recorded in.
    ordered.sort_by_key(|(order, _)| *order);
    ordered.into_iter().map(|(_, event)| event).collect()
}

#[cfg(test)]
mod tests;
