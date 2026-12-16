// SPDX-License-Identifier: MIT OR Apache-2.0

//! Tiered, evidence-bearing grob matching between two builds — [`match_grobs`]. An ambiguous
//! candidate is never paired; it is left [`GrobMatch::Ambiguous`] instead, and every match keeps
//! the method that made it.

use std::collections::BTreeMap;

use groblens::manifest::GrobId;
use groblens::model::GrobTree;

/// How a [`GrobMatch`] was obtained, most to least confident.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MatchTier {
    /// Every [`GrobId`] field, including `piece`, is identical.
    Exact,
    /// Same logical identity ([`GrobId::same_logical_grob`]); pieces paired by ascending `piece`
    /// index when both sides have the same piece count.
    Logical,
    /// Same grob type, context path and moment, uniquely on both sides — the ordinal or piece
    /// may have shifted (a structural edit before/after this grob), but nothing else did.
    TypeContextMoment,
    /// Same grob type and context path alone, uniquely on both sides — the weakest tier, used
    /// only when no stronger tier produced a unique pairing.
    Structural,
}

/// One grob's fate across a diff: matched at some tier, or present on only one side.
#[derive(Debug, Clone)]
pub enum GrobMatch {
    /// Matched at `tier`.
    Matched {
        /// The tier this pairing was found at.
        tier: MatchTier,
        /// This grob's identity in the `before` build.
        before: GrobId,
        /// This grob's identity in the `after` build.
        after: GrobId,
    },
    /// Present in `before` only.
    RemovedOnly(GrobId),
    /// Present in `after` only.
    AddedOnly(GrobId),
    /// Two or more equally-plausible candidates existed on the other side at every tier tried;
    /// left unmatched rather than guessed. Carries every candidate considered, for audit.
    Ambiguous {
        /// Which side `grob` is from.
        before: bool,
        /// The unmatched grob.
        grob: GrobId,
        /// Every equally-plausible candidate on the other side.
        candidates: Vec<GrobId>,
    },
}

fn logical_key(id: &GrobId) -> GrobId {
    let mut key = id.clone();
    key.piece = None;
    key
}

/// A weaker key: type + context path only, ignoring moment/ordinal/piece — [`MatchTier::Structural`].
fn structural_key(id: &GrobId) -> (String, Vec<String>) {
    (id.grob_type.clone(), id.context_path.clone())
}

/// A mid-strength key: type + context path + moment — [`MatchTier::TypeContextMoment`].
fn type_context_moment_key(id: &GrobId) -> (String, Vec<String>, groblens::manifest::ProbeMoment) {
    (id.grob_type.clone(), id.context_path.clone(), id.moment)
}

/// Tier 1: exact `GrobId` equality. Removes every matched id from `remaining_before`/
/// `remaining_after` and appends its [`GrobMatch::Matched`] to `matches`.
fn match_exact_tier(
    remaining_before: &mut Vec<GrobId>,
    remaining_after: &mut Vec<GrobId>,
    matches: &mut Vec<GrobMatch>,
) {
    let after_set: std::collections::BTreeSet<GrobId> = remaining_after.iter().cloned().collect();
    remaining_before.retain(|id| {
        if after_set.contains(id) {
            matches.push(GrobMatch::Matched {
                tier: MatchTier::Exact,
                before: id.clone(),
                after: id.clone(),
            });
            false
        } else {
            true
        }
    });
    let matched_after: std::collections::BTreeSet<GrobId> = matches
        .iter()
        .filter_map(|m| match m {
            GrobMatch::Matched { after, .. } => Some(after.clone()),
            _ => None,
        })
        .collect();
    remaining_after.retain(|id| !matched_after.contains(id));
}

/// Tier 2: logical identity ([`logical_key`]), pieces paired by ascending piece index when counts
/// agree on both sides.
fn match_logical_tier(
    remaining_before: &mut Vec<GrobId>,
    remaining_after: &mut Vec<GrobId>,
    matches: &mut Vec<GrobMatch>,
) {
    let mut before_by_logical: BTreeMap<GrobId, Vec<GrobId>> = BTreeMap::new();
    for id in remaining_before.iter() {
        before_by_logical
            .entry(logical_key(id))
            .or_default()
            .push(id.clone());
    }
    let mut after_by_logical: BTreeMap<GrobId, Vec<GrobId>> = BTreeMap::new();
    for id in remaining_after.iter() {
        after_by_logical
            .entry(logical_key(id))
            .or_default()
            .push(id.clone());
    }
    let mut consumed_before = std::collections::BTreeSet::new();
    let mut consumed_after = std::collections::BTreeSet::new();
    for (key, mut before_pieces) in before_by_logical {
        let Some(mut after_pieces) = after_by_logical.remove(&key) else {
            continue;
        };
        before_pieces.sort_by_key(|id| id.piece.unwrap_or(0));
        after_pieces.sort_by_key(|id| id.piece.unwrap_or(0));
        let pairs = before_pieces.len().min(after_pieces.len());
        for i in 0..pairs {
            matches.push(GrobMatch::Matched {
                tier: MatchTier::Logical,
                before: before_pieces[i].clone(),
                after: after_pieces[i].clone(),
            });
            consumed_before.insert(before_pieces[i].clone());
            consumed_after.insert(after_pieces[i].clone());
        }
    }
    remaining_before.retain(|id| !consumed_before.contains(id));
    remaining_after.retain(|id| !consumed_after.contains(id));
}

/// Match every grob in `before` against `after`, tier by tier, never re-considering a grob already
/// matched at a stronger tier.
#[must_use]
pub fn match_grobs(before: &GrobTree, after: &GrobTree) -> Vec<GrobMatch> {
    let mut remaining_before: Vec<GrobId> = before.nodes().map(|n| n.id.clone()).collect();
    let mut remaining_after: Vec<GrobId> = after.nodes().map(|n| n.id.clone()).collect();
    let mut matches = Vec::new();

    match_exact_tier(&mut remaining_before, &mut remaining_after, &mut matches);
    match_logical_tier(&mut remaining_before, &mut remaining_after, &mut matches);

    // Tier 3: type + context + moment, uniquely on both sides.
    unique_key_tier(
        &mut remaining_before,
        &mut remaining_after,
        &mut matches,
        MatchTier::TypeContextMoment,
        type_context_moment_key,
    );

    // Tier 4: type + context alone, uniquely on both sides.
    unique_key_tier(
        &mut remaining_before,
        &mut remaining_after,
        &mut matches,
        MatchTier::Structural,
        structural_key,
    );

    // Whatever tier 4 could not uniquely pair: if the other side has *any* candidate under the
    // same structural key, this is a genuine ambiguity (several equally-plausible candidates),
    // not a confident add/remove — report it as such rather than mischaracterising it.
    let mut before_by_structural: BTreeMap<(String, Vec<String>), Vec<GrobId>> = BTreeMap::new();
    for id in &remaining_before {
        before_by_structural
            .entry(structural_key(id))
            .or_default()
            .push(id.clone());
    }
    let mut after_by_structural: BTreeMap<(String, Vec<String>), Vec<GrobId>> = BTreeMap::new();
    for id in &remaining_after {
        after_by_structural
            .entry(structural_key(id))
            .or_default()
            .push(id.clone());
    }

    for id in remaining_before {
        let key = structural_key(&id);
        match after_by_structural.get(&key) {
            Some(candidates) if !candidates.is_empty() => matches.push(GrobMatch::Ambiguous {
                before: true,
                grob: id,
                candidates: candidates.clone(),
            }),
            _ => matches.push(GrobMatch::RemovedOnly(id)),
        }
    }
    for id in remaining_after {
        let key = structural_key(&id);
        match before_by_structural.get(&key) {
            Some(candidates) if !candidates.is_empty() => matches.push(GrobMatch::Ambiguous {
                before: false,
                grob: id,
                candidates: candidates.clone(),
            }),
            _ => matches.push(GrobMatch::AddedOnly(id)),
        }
    }

    matches
}

/// Shared logic for tiers 3–4: group both sides by `key_of`, and pair only groups that have
/// exactly one member on each side — anything else stays in `remaining_*` for the next tier (or
/// falls through as unmatched).
fn unique_key_tier<K: Ord>(
    remaining_before: &mut Vec<GrobId>,
    remaining_after: &mut Vec<GrobId>,
    matches: &mut Vec<GrobMatch>,
    tier: MatchTier,
    key_of: impl Fn(&GrobId) -> K,
) {
    let mut before_by_key: BTreeMap<K, Vec<GrobId>> = BTreeMap::new();
    for id in remaining_before.iter() {
        before_by_key
            .entry(key_of(id))
            .or_default()
            .push(id.clone());
    }
    let mut after_by_key: BTreeMap<K, Vec<GrobId>> = BTreeMap::new();
    for id in remaining_after.iter() {
        after_by_key.entry(key_of(id)).or_default().push(id.clone());
    }

    let mut consumed_before = std::collections::BTreeSet::new();
    let mut consumed_after = std::collections::BTreeSet::new();
    for (key, before_group) in &before_by_key {
        let Some(after_group) = after_by_key.get(key) else {
            continue;
        };
        if before_group.len() == 1 && after_group.len() == 1 {
            matches.push(GrobMatch::Matched {
                tier,
                before: before_group[0].clone(),
                after: after_group[0].clone(),
            });
            consumed_before.insert(before_group[0].clone());
            consumed_after.insert(after_group[0].clone());
        }
    }
    remaining_before.retain(|id| !consumed_before.contains(id));
    remaining_after.retain(|id| !consumed_after.contains(id));
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::needless_pass_by_value
    )]

    use super::*;
    use groblens::geometry::StaffSize;
    use groblens::manifest::{GrobRecord, ProbeMoment, PropertyValue, RawGeometry};

    fn id(grob_type: &str, ordinal: u32, piece: Option<u32>) -> GrobId {
        GrobId {
            grob_type: grob_type.to_owned(),
            context_path: vec!["Voice=one".to_owned()],
            moment: ProbeMoment::zero(),
            ordinal,
            piece,
        }
    }

    fn record(grob_type: &str, ordinal: u32, piece: Option<u32>, obj_id: u64) -> GrobRecord {
        GrobRecord {
            id: id(grob_type, ordinal, piece),
            interfaces: Vec::new(),
            cause_context: None,
            page: 0,
            system: Some(0),
            geometry: RawGeometry {
                x_extent: None,
                y_extent: None,
                x_offset: 0.0,
                y_offset: 0.0,
            },
            properties: Vec::<(String, PropertyValue)>::new(),
            obj_id,
            x_parent_obj_id: None,
            y_parent_obj_id: None,
        }
    }

    fn tree(records: Vec<GrobRecord>) -> GrobTree {
        GrobTree::from_manifest(&records, StaffSize::from_points_per_staff_space(5.0))
    }

    #[test]
    fn an_unchanged_grob_matches_exactly() {
        let before = tree(vec![record("NoteHead", 0, None, 1)]);
        let after = tree(vec![record("NoteHead", 0, None, 1)]);
        let matches = match_grobs(&before, &after);
        assert_eq!(matches.len(), 1);
        assert!(matches!(
            matches[0],
            GrobMatch::Matched {
                tier: MatchTier::Exact,
                ..
            }
        ));
    }

    #[test]
    fn a_spanner_that_becomes_broken_matches_by_logical_identity() {
        let before = tree(vec![record("Slur", 0, None, 1)]);
        let after = tree(vec![
            record("Slur", 0, Some(0), 1),
            record("Slur", 0, Some(1), 2),
        ]);
        let matches = match_grobs(&before, &after);
        let logical: Vec<_> = matches
            .iter()
            .filter(|m| {
                matches!(
                    m,
                    GrobMatch::Matched {
                        tier: MatchTier::Logical,
                        ..
                    }
                )
            })
            .collect();
        assert_eq!(logical.len(), 1, "one piece pairs at the logical tier");
        let added = matches
            .iter()
            .filter(|m| matches!(m, GrobMatch::AddedOnly(_)))
            .count();
        assert_eq!(
            added, 1,
            "the second new piece has no before-side counterpart"
        );
    }

    #[test]
    fn a_grob_present_in_only_one_build_is_added_or_removed_not_matched() {
        let before = tree(vec![record("NoteHead", 0, None, 1)]);
        let after = tree(vec![record("Stem", 0, None, 2)]);
        let matches = match_grobs(&before, &after);
        assert_eq!(matches.len(), 2);
        assert!(matches
            .iter()
            .any(|m| matches!(m, GrobMatch::RemovedOnly(_))));
        assert!(matches.iter().any(|m| matches!(m, GrobMatch::AddedOnly(_))));
    }

    #[test]
    fn two_equally_plausible_structural_candidates_stay_unmatched() {
        // Same type+context on both sides, but two on each side: no tier can uniquely pair them,
        // and they must not be guessed.
        let before = tree(vec![
            record("NoteHead", 0, None, 1),
            record("NoteHead", 1, None, 2),
        ]);
        let after = tree(vec![
            record("NoteHead", 5, None, 3),
            record("NoteHead", 6, None, 4),
        ]);
        let matches = match_grobs(&before, &after);
        assert!(matches
            .iter()
            .all(|m| !matches!(m, GrobMatch::Matched { .. })));
    }
}
