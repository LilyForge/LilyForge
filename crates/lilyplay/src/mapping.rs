// SPDX-License-Identifier: MIT OR Apache-2.0

//! Score following from evidence: which source wrote the notes sounding now, and when a source
//! position sounds.
//!
//! [`ScoreMapping::build`] pairs a MIDI file's note-ons with a [`Performance`] trace of the same
//! build. Every pairing records the evidence behind it, and nothing without evidence is paired:
//!
//! | Evidence | When |
//! |---|---|
//! | [`Evidence::Exact`] | A note-on matches, by key and by the tick LilyPond writes for its moment, trace notes that all name one origin. |
//! | [`Evidence::Partial`] | A grace note: LilyPond moves it into the previous note's ticks, so only its key and its main moment are known; or a note with no origin. |
//! | [`Evidence::Ambiguous`] | The candidates name more than one origin — a unison between staves that track names cannot tell apart. |
//!
//! A note-on nothing matches — a drum, a note LilyPond added itself, a trace from another build —
//! is left unmapped, and a position where it sounds reports [`FollowState::Unavailable`] or
//! [`FollowState::Partial`] rather than borrowing a neighbour's source.
//!
//! # Tracks
//!
//! LilyPond names each MIDI track after its staff context — `fl:` for `\new Staff = "fl"` — so when
//! a staff has an id, a note-on is matched only against trace notes of that staff. That is what
//! separates a flute and an oboe in unison. Unnamed staves fall back to matching across every staff,
//! and a unison there is [`Evidence::Ambiguous`].

use std::collections::HashMap;

use crate::performance::{Origin, Performance, PerformedNote};
use crate::smf::ChannelKind;
use crate::timeline::MidiTimeline;

/// Which reading of the score a MIDI file is: what LilyPond writes by default, or what it writes
/// when LilyForge's interpretation is loaded (ADR-0013).
///
/// A session property, never a project setting and never persisted. It selects a build, not a
/// transformation: nothing in this crate interprets anything, and an interpreted timeline is an
/// ordinary timeline with more events in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum Interpretation {
    /// The MIDI LilyPond writes unaided. The default: nothing is interpreted unless asked.
    #[default]
    AsWritten,
    /// The MIDI LilyPond writes with `lilyplay::expressive`'s settings file loaded — articulation,
    /// slurs, ornaments, tremolos, glissandi and fermatas, and **every repeat unfolded**.
    Interpreted,
}

impl Interpretation {
    /// Whether this mode unfolds repeats, so that what is heard is longer than what is printed.
    #[must_use]
    pub const fn unfolds_repeats(self) -> bool {
        matches!(self, Self::Interpreted)
    }
}

/// Why a pairing is only partially supported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum PartialReason {
    /// A grace note, whose MIDI timing LilyPond derives from the neighbouring note.
    Grace,
    /// LilyPond reported no origin for the event.
    NoOrigin,
}

/// The evidence behind one pairing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(
        tag = "kind",
        rename_all = "kebab-case",
        rename_all_fields = "kebab-case"
    )
)]
pub enum Evidence {
    /// Key, tick and a single origin agree.
    Exact,
    /// Supported, with a stated limitation.
    Partial {
        /// Which limitation.
        reason: PartialReason,
    },
    /// Several origins are equally supported.
    Ambiguous,
}

/// The state following reports for a position or a source location.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum FollowState {
    /// Everything relevant maps to one origin.
    Exact,
    /// Some of it maps, or maps with a limitation.
    Partial,
    /// It maps to more than one origin, or a location sounds at more than one time.
    Ambiguous,
    /// Nothing relevant maps.
    Unavailable,
}

/// One MIDI note paired with its source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MappedNote {
    /// When it starts, at the file's tempo.
    pub on_micros: u64,
    /// When it ends.
    pub off_micros: u64,
    /// Its track.
    pub track: u16,
    /// Its key.
    pub key: u8,
    /// Every origin the evidence supports: one, unless ambiguous; none for a note with no origin.
    pub origins: Vec<Origin>,
    /// The evidence.
    pub evidence: Evidence,
}

/// What sounds at a position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Following<'a> {
    /// The aggregate state.
    pub state: FollowState,
    /// The mapped notes sounding at the position — or, in a rest, those of the latest onset before it.
    pub notes: Vec<&'a MappedNote>,
    /// How many unmapped note-ons sound there.
    pub unmapped: usize,
}

/// When a source location sounds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    /// [`FollowState::Exact`] for one time, [`FollowState::Ambiguous`] for several,
    /// [`FollowState::Partial`] when the only matches are partial, [`FollowState::Unavailable`] for none.
    pub state: FollowState,
    /// The origin that matched — the nearest one at or before the location on its line.
    pub origin: Option<Origin>,
    /// Every occurrence of a note written there, ascending and distinct. Consecutive onsets with
    /// no other origin between them on the same track are one occurrence — see
    /// [`ScoreMapping::locate`].
    pub times: Vec<u64>,
}

#[derive(Debug, Clone, Copy)]
struct NoteOn {
    micros: u64,
    off_micros: u64,
    tick: u64,
    track: u16,
    key: u8,
}

/// The pairing of one MIDI file with its score's trace. See the module documentation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScoreMapping {
    notes: Vec<MappedNote>,
    total_note_ons: usize,
    unmapped_on_micros: Vec<(u64, u64)>,
    longest_micros: u64,
    by_origin: HashMap<Origin, Vec<usize>>,
    files: Vec<String>,
}

impl ScoreMapping {
    /// Pair `timeline` with the notes of score `score` in `performance`.
    #[must_use]
    #[allow(clippy::too_many_lines)] // One pass over the note-ons; each branch is a rule of the table above.
    pub fn build(timeline: &MidiTimeline, performance: &Performance, score: u32) -> Self {
        let ppq = timeline.ppq();
        let note_ons = note_ons(timeline);
        let staff_of_track: Vec<Option<&str>> = timeline
            .tracks()
            .iter()
            .map(|track| {
                track
                    .name
                    .as_deref()
                    .and_then(|name| name.split(':').next())
                    .filter(|staff| !staff.is_empty())
            })
            .collect();

        // Trace notes by (tick, key), ordinary and grace apart.
        let mut ordinary: HashMap<(u64, u8), Vec<usize>> = HashMap::new();
        let mut graces: HashMap<u8, Vec<(u64, usize)>> = HashMap::new();
        let traced: Vec<&PerformedNote> = performance
            .notes
            .iter()
            .filter(|note| note.score == score)
            .collect();
        for (index, note) in traced.iter().enumerate() {
            let Some(tick) = note.moment.midi_tick(ppq) else {
                continue;
            };
            if note.grace.is_zero() {
                ordinary.entry((tick, note.key)).or_default().push(index);
            } else {
                graces.entry(note.key).or_default().push((tick, index));
            }
        }
        for list in graces.values_mut() {
            list.sort_unstable();
        }
        let mut used = vec![false; traced.len()];

        let mut notes = Vec::new();
        let mut unmapped_on_micros = Vec::new();
        let mut longest_micros = 0;
        for on in &note_ons {
            longest_micros = longest_micros.max(on.off_micros.saturating_sub(on.micros));
            let staff = staff_of_track.get(usize::from(on.track)).copied().flatten();
            let candidates: Vec<usize> = ordinary
                .get(&(on.tick, on.key))
                .map(|list| {
                    let unused: Vec<usize> =
                        list.iter().copied().filter(|index| !used[*index]).collect();
                    let same_staff: Vec<usize> = unused
                        .iter()
                        .copied()
                        .filter(|index| staff.is_some() && traced[*index].staff.as_deref() == staff)
                        .collect();
                    if same_staff.is_empty() {
                        unused
                    } else {
                        same_staff
                    }
                })
                .unwrap_or_default();

            let paired = if candidates.is_empty() {
                grace_candidate(&graces, &used, on, ppq).map(|index| {
                    used[index] = true;
                    let origin = traced[index].origin;
                    (
                        origin.into_iter().collect(),
                        if origin.is_some() {
                            Evidence::Partial {
                                reason: PartialReason::Grace,
                            }
                        } else {
                            Evidence::Partial {
                                reason: PartialReason::NoOrigin,
                            }
                        },
                    )
                })
            } else {
                let mut origins: Vec<Origin> = candidates
                    .iter()
                    .filter_map(|index| traced[*index].origin)
                    .collect();
                origins.sort_unstable_by_key(|origin| (origin.file, origin.line, origin.character));
                origins.dedup();
                // One trace note per note-on when the evidence is single, so a second note-on at the
                // same tick and key finds the next one. An ambiguous group consumes nothing: every
                // note-on of the unison stays ambiguous, rather than the last one being declared
                // exact by elimination.
                if origins.len() <= 1 {
                    used[candidates[0]] = true;
                }
                let evidence = match origins.len() {
                    0 => Evidence::Partial {
                        reason: PartialReason::NoOrigin,
                    },
                    1 => Evidence::Exact,
                    _ => Evidence::Ambiguous,
                };
                Some((origins, evidence))
            };

            match paired {
                Some((origins, evidence)) => notes.push(MappedNote {
                    on_micros: on.micros,
                    off_micros: on.off_micros,
                    track: on.track,
                    key: on.key,
                    origins,
                    evidence,
                }),
                None => unmapped_on_micros.push((on.micros, on.off_micros)),
            }
        }

        let mut by_origin: HashMap<Origin, Vec<usize>> = HashMap::new();
        for (index, note) in notes.iter().enumerate() {
            for origin in &note.origins {
                by_origin.entry(*origin).or_default().push(index);
            }
        }
        Self {
            total_note_ons: note_ons.len(),
            notes,
            unmapped_on_micros,
            longest_micros,
            by_origin,
            files: performance.files.clone(),
        }
    }

    /// Every mapped note, by onset.
    #[must_use]
    pub fn notes(&self) -> &[MappedNote] {
        &self.notes
    }

    /// The files origins name, as LilyPond spells them; [`Origin::file`] indexes this.
    #[must_use]
    pub fn files(&self) -> &[String] {
        &self.files
    }

    /// `(mapped, total)` note-ons.
    #[must_use]
    pub fn coverage(&self) -> (usize, usize) {
        (self.notes.len(), self.total_note_ons)
    }

    /// The state of the whole mapping: [`FollowState::Unavailable`] when nothing maps, `Exact` when
    /// every note-on maps exactly, otherwise `Partial` (or `Ambiguous` when any pairing is).
    #[must_use]
    pub fn overall(&self) -> FollowState {
        if self.notes.is_empty() {
            return FollowState::Unavailable;
        }
        aggregate(self.notes.iter(), self.notes.len() < self.total_note_ons)
    }

    /// What sounds at `micros`.
    #[must_use]
    pub fn at(&self, micros: u64) -> Following<'_> {
        let end = self.notes.partition_point(|note| note.on_micros <= micros);
        let window_start = micros.saturating_sub(self.longest_micros);
        let begin = self
            .notes
            .partition_point(|note| note.on_micros < window_start);
        let mut sounding: Vec<&MappedNote> = self.notes[begin..end]
            .iter()
            .filter(|note| note.off_micros > micros)
            .collect();
        if sounding.is_empty() && end > 0 {
            let latest = self.notes[end - 1].on_micros;
            sounding = self.notes[..end]
                .iter()
                .rev()
                .take_while(|note| note.on_micros == latest)
                .collect();
            sounding.reverse();
        }
        let unmapped = self
            .unmapped_on_micros
            .iter()
            .filter(|(on, off)| *on <= micros && *off > micros)
            .count();
        let state = if sounding.is_empty() {
            FollowState::Unavailable
        } else {
            aggregate(sounding.iter().copied(), unmapped > 0)
        };
        Following {
            state,
            notes: sounding,
            unmapped,
        }
    }

    /// When the note written at, or nearest before, `character` on `line` of `file` sounds.
    ///
    /// The times reported are **occurrences**, not note-ons: consecutive onsets of one origin with
    /// no other origin between them on the same track are one place in the source, so an
    /// interpreted trill, tremolo or glissando locates exactly once, while the two passes of an
    /// unfolded repeat — separated by other origins — stay two.
    #[must_use]
    pub fn locate(&self, file: &str, line: u32, character: u32) -> Location {
        let Some(file_id) = self.files.iter().position(|name| name == file) else {
            return Location {
                state: FollowState::Unavailable,
                origin: None,
                times: Vec::new(),
            };
        };
        let file_id = u32::try_from(file_id).unwrap_or(u32::MAX);
        let origin = self
            .by_origin
            .keys()
            .filter(|origin| {
                origin.file == file_id && origin.line == line && origin.character <= character
            })
            .max_by_key(|origin| origin.character)
            .copied();
        let Some(origin) = origin else {
            return Location {
                state: FollowState::Unavailable,
                origin: None,
                times: Vec::new(),
            };
        };
        let indices = &self.by_origin[&origin];
        let times = self.occurrences(origin, indices);
        let partial = indices
            .iter()
            .all(|index| !matches!(self.notes[*index].evidence, Evidence::Exact));
        let state = match times.len() {
            0 => FollowState::Unavailable,
            1 if partial => FollowState::Partial,
            1 => FollowState::Exact,
            _ => FollowState::Ambiguous,
        };
        Location {
            state,
            origin: Some(origin),
            times,
        }
    }

    /// The distinct times the note written at `origin` sounds, ascending.
    ///
    /// **Consecutive onsets of one origin, with no other origin between them on the same track,
    /// count as one occurrence.** An interpreted performance makes one written note sound many
    /// times — a trill, a tremolo, a glissando and its slide are each a run of note-ons that all
    /// carry the written note's origin — and every one of them is one place in the source, not
    /// several. The two passes of an unfolded repeat stay **two**, because other origins sound
    /// between them and they are genuinely two moments.
    ///
    /// The separator is looked for on the note's own track, so an accompaniment in another staff
    /// never breaks a trill into its individual onsets. The one shape the rule cannot tell apart is
    /// an unfolded repeat of a single note with nothing else in its staff; it reads as one
    /// occurrence, which is the cost of not reading every ornament as many.
    ///
    /// See [`Self::locate`], which is the only caller.
    fn occurrences(&self, origin: Origin, indices: &[usize]) -> Vec<u64> {
        let mut times = Vec::new();
        let mut previous: Option<usize> = None;
        for index in indices.iter().copied() {
            let note = &self.notes[index];
            let separated = previous.is_none_or(|before| {
                self.notes[before].on_micros != note.on_micros
                    && self.notes[before + 1..index].iter().any(|between| {
                        between.track == note.track && !between.origins.contains(&origin)
                    })
            });
            if separated {
                times.push(note.on_micros);
            }
            previous = Some(index);
        }
        times
    }

    /// The latest onset at or before `micros` whose notes all map exactly — the verified moment a
    /// transport may resume from — or `None` when there is none.
    #[must_use]
    pub fn verified_onset_at_or_before(&self, micros: u64) -> Option<u64> {
        let end = self.notes.partition_point(|note| note.on_micros <= micros);
        let mut index = end;
        while index > 0 {
            let onset = self.notes[index - 1].on_micros;
            let group_start = self.notes[..index].partition_point(|note| note.on_micros < onset);
            let group = &self.notes[group_start..index];
            let unmapped_here = self.unmapped_on_micros.iter().any(|(on, _)| *on == onset);
            if !unmapped_here && group.iter().all(|note| note.evidence == Evidence::Exact) {
                return Some(onset);
            }
            index = group_start;
        }
        None
    }
}

fn aggregate<'a>(notes: impl Iterator<Item = &'a MappedNote>, some_unmapped: bool) -> FollowState {
    let mut state = if some_unmapped {
        FollowState::Partial
    } else {
        FollowState::Exact
    };
    for note in notes {
        match note.evidence {
            Evidence::Ambiguous => return FollowState::Ambiguous,
            Evidence::Partial { .. } => state = FollowState::Partial,
            Evidence::Exact => {}
        }
    }
    state
}

/// The nearest unused grace note of this key whose main moment is after the note-on and within a
/// whole note of it.
fn grace_candidate(
    graces: &HashMap<u8, Vec<(u64, usize)>>,
    used: &[bool],
    on: &NoteOn,
    ppq: u16,
) -> Option<usize> {
    let window = u64::from(ppq) * 4;
    graces.get(&on.key)?.iter().find_map(|(main_tick, index)| {
        (!used[*index] && *main_tick > on.tick && *main_tick - on.tick <= window).then_some(*index)
    })
}

/// Every note-on with its matching note-off, paired first-in first-out per track, channel and key.
fn note_ons(timeline: &MidiTimeline) -> Vec<NoteOn> {
    let mut ons: Vec<NoteOn> = Vec::new();
    let mut open: HashMap<(u16, u8, u8), Vec<usize>> = HashMap::new();
    for event in timeline.events() {
        let key = (event.track, event.message.channel);
        match event.message.kind {
            ChannelKind::NoteOn { key: note, .. } => {
                open.entry((key.0, key.1, note))
                    .or_default()
                    .push(ons.len());
                ons.push(NoteOn {
                    micros: event.micros,
                    off_micros: timeline.duration_micros(),
                    tick: event.tick,
                    track: event.track,
                    key: note,
                });
            }
            ChannelKind::NoteOff { key: note, .. } => {
                if let Some(pending) = open.get_mut(&(key.0, key.1, note)) {
                    if !pending.is_empty() {
                        let index = pending.remove(0);
                        ons[index].off_micros = event.micros;
                    }
                }
            }
            _ => {}
        }
    }
    ons
}

#[cfg(test)]
mod tests;
