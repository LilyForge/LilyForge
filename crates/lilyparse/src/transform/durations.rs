// SPDX-License-Identifier: MIT OR Apache-2.0

//! Keeping durations: after an edit, write the durations that LilyPond's source-order inheritance
//! would otherwise now read differently.
//!
//! A left-out duration repeats the previous one *in source order* (see
//! [`crate::music::analysis`]), so moving, removing, rescaling or splitting a note can change what
//! a later, untouched note means. This pass walks the edited text's events in that same order,
//! simulates the inheritance with every duration it has decided to write, and inserts a duration
//! exactly where an event would otherwise inherit something other than what it should mean.
//! Durations already written are never removed or rewritten here.

use std::collections::{BTreeMap, BTreeSet};

use lilycore::span::TextSize;
use lilycore::text::TextEdit;

use super::draft::State;
use super::{refusal, Location, Refusal, RefusalKind};
use crate::music::analysis::{DurationFact, NodeKey, WrittenDuration};

/// What an event node should mean: `Ok(Some(duration))`, or `Ok(None)` for what it means now.
pub(crate) type DesiredDuration<'a> =
    dyn Fn(NodeKey, &DurationFact) -> Result<Option<WrittenDuration>, Refusal> + 'a;

/// The edits that give every event the duration `desired` names for it.
///
/// `desired` answers for an event node: `Ok(Some(duration))` for what it must mean, `Ok(None)` for
/// what it means now.
///
/// # Errors
///
/// When a duration would have to be written where this crate does not write one (lyric or chord
/// mode), when one node needs different durations in different visits, or when a duration the edit
/// wrote disagrees with what it should mean.
pub(crate) fn keep_durations(
    state: &State,
    desired: &DesiredDuration<'_>,
) -> Result<Vec<(usize, TextEdit)>, Refusal> {
    let analysis = &state.analysis;
    let mut current = WrittenDuration::quarter();
    let mut inserts: BTreeMap<(usize, TextSize), String> = BTreeMap::new();
    let mut kept: BTreeSet<(usize, TextSize)> = BTreeSet::new();
    for key in &analysis.lexical_events {
        let Some(fact) = analysis.durations.get(key) else {
            continue;
        };
        let doc = analysis.visits[key.visit].doc;
        let want = desired(*key, fact)?.unwrap_or(fact.effective);
        let location = Some(Location {
            document: doc,
            range: fact.range.into(),
        });
        if let Some(written) = fact.written {
            if written != want {
                return Err(refusal(
                    RefusalKind::AmbiguousSemantics,
                    "duration-disagrees",
                    &format!(
                        "a written duration `{}` would have to mean `{}`; this transformation cannot keep both",
                        written.render(),
                        want.render()
                    ),
                    location,
                ));
            }
            current = written;
            continue;
        }
        let slot = (doc, fact.insertion_point);
        if current == want {
            if inserts.contains_key(&slot) {
                return Err(several_visits(location));
            }
            kept.insert(slot);
            continue;
        }
        if !fact.insertable {
            return Err(refusal(
                RefusalKind::UnsupportedSyntax,
                "duration-in-mode",
                "a duration would have to be written in lyric, chord or figure mode, which this transformation does not rewrite",
                location,
            ));
        }
        let text = want.render();
        match inserts.get(&slot) {
            Some(existing) if *existing != text => return Err(several_visits(location)),
            _ if kept.contains(&slot) => return Err(several_visits(location)),
            _ => {
                inserts.insert(slot, text);
            }
        }
        current = want;
    }
    Ok(inserts
        .into_iter()
        .map(|((doc, offset), text)| (doc, TextEdit::insertion(offset, text)))
        .collect())
}

fn several_visits(location: Option<Location>) -> Refusal {
    refusal(
        RefusalKind::AmbiguousSemantics,
        "several-visits",
        "this text is read more than once (an included file), and would need a different duration each time",
        location,
    )
}
