// SPDX-License-Identifier: MIT OR Apache-2.0

//! Verification: analyse the edited source and compare every event with what the transformation
//! claimed it would be.
//!
//! Roots are matched by [`RootKey`], events by their order within a root. An event *inside* the
//! transformed region must match the claim — the same pitches, pitches transposed, lengths scaled —
//! and every event outside it must be exactly what it was, except where the claim says later onsets
//! move. A fact the analysis could not establish on both sides (after an opaque construct) is not
//! counted as agreement: it makes the result [`Verification::Inconclusive`] when it lies in a root
//! the transformation touched.

use lilycore::span::TextSize;

use super::draft::State;
use super::{Location, Mismatch, Verification};
use crate::music::analysis::{checked_add, checked_mul, Event, EventKind, RootKey};
use crate::music::{Moment, Pitch, Rational};

/// Mismatches reported before stopping.
const MAX_MISMATCHES: usize = 20;

/// What a transformation claims about the events inside its region.
pub(crate) enum Claim<'a> {
    /// Unchanged.
    Identity,
    /// Every pitch mapped by the function; lengths and onsets unchanged.
    Pitches(&'a dyn Fn(Pitch) -> Pitch),
    /// Every length multiplied by the factor, onsets inside scaled from the region's start, and
    /// later onsets either unchanged (another voice) or moved by the region's change in length.
    Scaled(Rational),
    /// Meaning deliberately changed; nothing is claimed.
    NotClaimed(String),
}

/// Which events a side's region holds, and which consecutive events count as one.
pub(crate) struct Side<'a> {
    pub(crate) inside: &'a dyn Fn(&Event) -> bool,
    /// Consecutive events with the same `Some` key are merged into one before comparing: the two
    /// halves of a note a transformation split, or joined.
    pub(crate) group: &'a dyn Fn(&Event) -> Option<(usize, TextSize)>,
}

#[derive(Debug, Clone)]
struct Item {
    event: Event,
    inside: bool,
    /// Whether a merged group's parts were not all tied to one another with the same pitches.
    broken: bool,
}

fn merge(events: &[Event], side: &Side<'_>) -> Vec<Item> {
    let mut out: Vec<(Item, Option<(usize, TextSize)>)> = Vec::with_capacity(events.len());
    for event in events {
        let key = (side.group)(event);
        if let (Some(key), Some((last, last_key))) = (key, out.last_mut()) {
            if *last_key == Some(key) {
                let joins = last.event.tied
                    || matches!(last.event.kind, EventKind::Rest { .. } | EventKind::Skip);
                last.broken |= !joins || last.event.kind != event.kind;
                last.event.length = match (last.event.length, event.length) {
                    (Some(a), Some(b)) => checked_add(a, b),
                    _ => None,
                };
                last.event.tied = event.tied;
                last.inside |= (side.inside)(event);
                continue;
            }
        }
        out.push((
            Item {
                event: event.clone(),
                inside: (side.inside)(event),
                broken: false,
            },
            key,
        ));
    }
    out.into_iter().map(|(item, _)| item).collect()
}

fn map_kind(kind: &EventKind, map: &dyn Fn(Pitch) -> Pitch) -> EventKind {
    match kind {
        EventKind::Note { pitch } => EventKind::Note {
            pitch: pitch.map(map),
        },
        EventKind::Chord {
            pitches,
            repetition,
        } => EventKind::Chord {
            pitches: pitches.iter().map(|pitch| pitch.map(map)).collect(),
            repetition: *repetition,
        },
        EventKind::Rest { pitch } => EventKind::Rest {
            pitch: pitch.map(map),
        },
        other => other.clone(),
    }
}

fn kind_known(kind: &EventKind) -> bool {
    match kind {
        EventKind::Note { pitch } | EventKind::Rest { pitch } => {
            pitch.is_some() || matches!(kind, EventKind::Rest { .. })
        }
        EventKind::Chord { pitches, .. } => pitches.iter().all(Option::is_some),
        EventKind::MultiMeasureRest | EventKind::Skip => true,
    }
}

fn render_kind(kind: &EventKind) -> String {
    let pitch = |pitch: &Option<Pitch>| {
        pitch.map_or_else(
            || "?".to_owned(),
            |pitch| format!("{}/{}{:+}", pitch.notename, pitch.alteration, pitch.octave),
        )
    };
    match kind {
        EventKind::Note { pitch: p } => format!("note {}", pitch(p)),
        EventKind::Chord { pitches, .. } => format!(
            "chord <{}>",
            pitches.iter().map(pitch).collect::<Vec<_>>().join(" ")
        ),
        EventKind::Rest { .. } => "rest".to_owned(),
        EventKind::MultiMeasureRest => "multi-measure rest".to_owned(),
        EventKind::Skip => "skip".to_owned(),
    }
}

fn render(kind: &EventKind, length: Option<Rational>, start: Option<Moment>) -> String {
    format!(
        "{} lasting {} at {}",
        render_kind(kind),
        length.map_or_else(|| "?".to_owned(), |length| length.to_string()),
        start.map_or_else(
            || "?".to_owned(),
            |start| format!("{}{:+}", start.main, start.grace)
        ),
    )
}

fn root_name(key: &RootKey) -> String {
    match key {
        RootKey::Music { doc, ordinal } => format!("music #{} of document {doc}", ordinal + 1),
        RootKey::Definition { name, .. } => format!("\\{name}"),
    }
}

fn scale_moment(moment: Moment, origin: Moment, factor: Rational) -> Option<Moment> {
    let main = checked_add(
        origin.main,
        checked_mul(checked_add(moment.main, -origin.main)?, factor)?,
    )?;
    let grace = checked_add(
        origin.grace,
        checked_mul(checked_add(moment.grace, -origin.grace)?, factor)?,
    )?;
    Some(Moment { main, grace })
}

/// Compare `before` with `after` under `claim`.
#[allow(clippy::too_many_lines)] // One comparison per event, whose parts share the claim's state.
pub(crate) fn verify(
    before: &State,
    after: &State,
    before_side: &Side<'_>,
    after_side: &Side<'_>,
    claim: &Claim<'_>,
) -> Verification {
    if let Claim::NotClaimed(reason) = claim {
        return Verification::NotClaimed {
            reason: reason.clone(),
        };
    }
    let mut mismatches = Vec::new();
    let mut compared = 0usize;
    let mut unknown = 0usize;

    for root in &before.analysis.roots {
        let Some(edited) = after
            .analysis
            .roots
            .iter()
            .find(|candidate| candidate.key == root.key)
        else {
            mismatches.push(Mismatch {
                root: root_name(&root.key),
                event: 0,
                expected: "this music".to_owned(),
                found: "nothing: the music is no longer evaluated".to_owned(),
                location: None,
            });
            continue;
        };
        let old = merge(&root.events, before_side);
        let new = merge(&edited.events, after_side);
        let touched = old.iter().any(|item| item.inside) || new.iter().any(|item| item.inside);
        if old.len() != new.len() {
            mismatches.push(Mismatch {
                root: root_name(&root.key),
                event: old.len().min(new.len()),
                expected: format!("{} events", old.len()),
                found: format!("{} events", new.len()),
                location: None,
            });
            continue;
        }

        // For a scaling claim: where the region starts and how much longer it becomes.
        let region =
            old.iter()
                .filter(|item| item.inside)
                .fold(None::<(Moment, Moment)>, |span, item| {
                    let (Some(start), Some(length)) = (item.event.start, item.event.length) else {
                        return span;
                    };
                    let end = checked_add(start.main, length).map(|main| Moment {
                        main,
                        grace: start.grace,
                    });
                    match (span, end) {
                        (None, Some(end)) => Some((start, end)),
                        (Some((first, last)), Some(end)) => Some((first.min(start), last.max(end))),
                        (span, None) => span,
                    }
                });

        for (index, (was, is)) in old.iter().zip(&new).enumerate() {
            let inside = was.inside;
            let expected_kind = match claim {
                Claim::Pitches(map) if inside => map_kind(&was.event.kind, map),
                _ => was.event.kind.clone(),
            };
            let expected_length = match claim {
                Claim::Scaled(factor) if inside => was
                    .event
                    .length
                    .and_then(|length| checked_mul(length, *factor)),
                _ => was.event.length,
            };
            let expected_starts: Vec<Option<Moment>> = match (claim, region, was.event.start) {
                (Claim::Scaled(factor), Some((origin, _)), Some(start)) if inside => {
                    vec![scale_moment(start, origin, *factor)]
                }
                (Claim::Scaled(factor), Some((origin, end)), Some(start))
                    if start.main >= end.main =>
                {
                    let growth = checked_add(end.main, -origin.main)
                        .and_then(|span| checked_mul(span, *factor - Rational::from_integer(1)));
                    vec![
                        Some(start),
                        growth
                            .and_then(|growth| checked_add(start.main, growth))
                            .map(|main| Moment {
                                main,
                                grace: start.grace,
                            }),
                    ]
                }
                _ => vec![was.event.start],
            };

            let known = kind_known(&was.event.kind)
                && kind_known(&is.event.kind)
                && was.event.length.is_some()
                && is.event.length.is_some()
                && was.event.start.is_some()
                && is.event.start.is_some();
            let agrees = is.event.kind == expected_kind
                && is.event.length == expected_length
                && expected_starts.contains(&is.event.start)
                && is.event.tied == was.event.tied
                && !is.broken
                && !was.broken;
            if !agrees {
                // Two unknowns are not a disagreement, only an absence of evidence.
                let only_unknowns = !known
                    && (is.event.kind == expected_kind
                        || !kind_known(&is.event.kind)
                        || !kind_known(&expected_kind))
                    && (is.event.length == expected_length
                        || is.event.length.is_none()
                        || expected_length.is_none())
                    && (expected_starts.contains(&is.event.start)
                        || is.event.start.is_none()
                        || expected_starts.iter().all(Option::is_none))
                    && is.event.tied == was.event.tied
                    && !is.broken;
                if only_unknowns {
                    if touched {
                        unknown += 1;
                    }
                    continue;
                }
                if mismatches.len() < MAX_MISMATCHES {
                    mismatches.push(Mismatch {
                        root: root_name(&root.key),
                        event: index,
                        expected: render(
                            &expected_kind,
                            expected_length,
                            expected_starts.first().copied().flatten(),
                        ) + if was.event.tied { ", tied" } else { "" },
                        found: render(&is.event.kind, is.event.length, is.event.start)
                            + if is.event.tied { ", tied" } else { "" }
                            + if is.broken {
                                " (split into parts that do not join)"
                            } else {
                                ""
                            },
                        location: Some(Location {
                            document: is.event.doc,
                            range: is.event.range.into(),
                        }),
                    });
                }
                continue;
            }
            if known {
                compared += 1;
            } else if touched {
                unknown += 1;
            }
        }
    }
    for root in &after.analysis.roots {
        if !before
            .analysis
            .roots
            .iter()
            .any(|candidate| candidate.key == root.key)
        {
            mismatches.push(Mismatch {
                root: root_name(&root.key),
                event: 0,
                expected: "no music here".to_owned(),
                found: format!("{} events of new music", root.events.len()),
                location: None,
            });
        }
    }

    if !mismatches.is_empty() {
        mismatches.truncate(MAX_MISMATCHES);
        return Verification::Failed { mismatches };
    }
    if before.analysis.roots.is_empty() {
        return Verification::Inconclusive {
            events: 0,
            reason:
                "no music in this compilation unit is evaluated, so there was nothing to compare"
                    .to_owned(),
        };
    }
    if compared == 0 && unknown == 0 {
        return Verification::Inconclusive {
            events: 0,
            reason: "the affected music has no notes, rests or chords to compare".to_owned(),
        };
    }
    if unknown > 0 {
        return Verification::Inconclusive {
            events: compared,
            reason: format!(
                "{unknown} events in the affected music have a pitch, length or onset that cannot be established statically"
            ),
        };
    }
    Verification::Verified { events: compared }
}
