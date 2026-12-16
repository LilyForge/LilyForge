// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`GeometricChangeKind`] — what actually changed about one matched pair, or one
//! added/removed/ambiguous grob, between two builds.

use groblens::manifest::GrobId;
use groblens::model::GrobTree;

use super::matching::{GrobMatch, MatchTier};

/// A 2-D displacement, in staff spaces.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Delta2 {
    /// Horizontal displacement.
    pub dx: f64,
    /// Vertical displacement.
    pub dy: f64,
}

impl Delta2 {
    /// The displacement's own magnitude.
    #[must_use]
    pub fn length(&self) -> f64 {
        self.dx.hypot(self.dy)
    }
}

/// What changed about one grob (or matched pair) between `before` and `after`.
#[derive(Debug, Clone, PartialEq)]
pub enum GeometricChangeKind {
    /// Present in `after` only.
    Added,
    /// Present in `before` only.
    Removed,
    /// Matched, and moved beyond the policy's tolerance.
    Moved(Delta2),
    /// Matched, and its extent's shape changed beyond tolerance.
    ExtentChanged,
    /// Matched, and its derived skyline profile changed beyond tolerance (today, this always
    /// co-varies with `ExtentChanged` — see `crate::collision::skyline`'s own module
    /// documentation on why no independent skyline data exists yet).
    SkylineChanged,
    /// Matched, and its X-parent or Y-parent (logical identity, ignoring piece) changed.
    Reparented,
    /// Matched, and its system assignment changed.
    SystemChanged,
    /// Matched, and its page assignment changed.
    PageChanged,
    /// Matched at the logical tier with a different piece count on each side — a spanner that
    /// became broken, unbroken, or broken differently.
    BreakChanged {
        /// How many pieces existed before.
        before_pieces: usize,
        /// How many pieces exist after.
        after_pieces: usize,
    },
    /// No tier could uniquely pair this grob with one on the other side.
    UnmatchedAmbiguous {
        /// Whether `grob` (carried on the enclosing [`GeometryChange`]) is the `before`-side or
        /// `after`-side member of the ambiguity.
        before_side: bool,
        /// Every equally-plausible candidate considered.
        candidates: Vec<GrobId>,
    },
}

/// One reported change, with the match tier (when matched) that found its pairing.
#[derive(Debug, Clone, PartialEq)]
pub struct GeometryChange {
    /// The `before`-build identity, when this grob existed there.
    pub before: Option<GrobId>,
    /// The `after`-build identity, when this grob exists there.
    pub after: Option<GrobId>,
    /// How the pairing (if any) was found.
    pub tier: Option<MatchTier>,
    /// What changed.
    pub kind: GeometricChangeKind,
}

fn extent_changed(
    before: &groblens::geometry::Extent,
    after: &groblens::geometry::Extent,
    tolerance: f64,
) -> bool {
    (before.negative - after.negative).abs() > tolerance
        || (before.positive - after.positive).abs() > tolerance
}

/// Compare one matched pair's geometry, returning every [`GeometryChange`] it produced (zero or
/// more — a pair may be simultaneously moved, reparented and system-changed).
fn changes_for_pair(
    before_tree: &GrobTree,
    after_tree: &GrobTree,
    before_id: &GrobId,
    after_id: &GrobId,
    tier: MatchTier,
    tolerance: f64,
) -> Vec<GeometryChange> {
    let mut out = Vec::new();
    let Some(before_node) = before_tree.get(before_id) else {
        return out;
    };
    let Some(after_node) = after_tree.get(after_id) else {
        return out;
    };

    if let (Some((bx, by)), Some((ax, ay))) = (
        before_tree.absolute_position_staff_space(before_id),
        after_tree.absolute_position_staff_space(after_id),
    ) {
        let delta = Delta2 {
            dx: ax.0 - bx.0,
            dy: ay.0 - by.0,
        };
        if delta.length() > tolerance {
            out.push(GeometryChange {
                before: Some(before_id.clone()),
                after: Some(after_id.clone()),
                tier: Some(tier),
                kind: GeometricChangeKind::Moved(delta),
            });
        }
    }

    if extent_changed(&before_node.extent_x, &after_node.extent_x, tolerance)
        || extent_changed(&before_node.extent_y, &after_node.extent_y, tolerance)
    {
        out.push(GeometryChange {
            before: Some(before_id.clone()),
            after: Some(after_id.clone()),
            tier: Some(tier),
            kind: GeometricChangeKind::ExtentChanged,
        });
        out.push(GeometryChange {
            before: Some(before_id.clone()),
            after: Some(after_id.clone()),
            tier: Some(tier),
            kind: GeometricChangeKind::SkylineChanged,
        });
    }

    let logical = |id: &Option<GrobId>| {
        id.as_ref().map(|id| {
            let mut key = id.clone();
            key.piece = None;
            key
        })
    };
    if logical(&before_node.x_parent) != logical(&after_node.x_parent)
        || logical(&before_node.y_parent) != logical(&after_node.y_parent)
    {
        out.push(GeometryChange {
            before: Some(before_id.clone()),
            after: Some(after_id.clone()),
            tier: Some(tier),
            kind: GeometricChangeKind::Reparented,
        });
    }

    if before_node.system != after_node.system {
        out.push(GeometryChange {
            before: Some(before_id.clone()),
            after: Some(after_id.clone()),
            tier: Some(tier),
            kind: GeometricChangeKind::SystemChanged,
        });
    }
    if before_node.page != after_node.page {
        out.push(GeometryChange {
            before: Some(before_id.clone()),
            after: Some(after_id.clone()),
            tier: Some(tier),
            kind: GeometricChangeKind::PageChanged,
        });
    }

    out
}

/// Turn every [`GrobMatch`] into zero or more [`GeometryChange`]s.
#[must_use]
pub fn geometric_changes(
    before_tree: &GrobTree,
    after_tree: &GrobTree,
    matches: &[GrobMatch],
    tolerance: f64,
) -> Vec<GeometryChange> {
    let mut out = Vec::new();
    for m in matches {
        match m {
            GrobMatch::Matched {
                tier,
                before,
                after,
            } => {
                if *tier == MatchTier::Logical && before.piece != after.piece {
                    // Piece-count change is reported once per logical grob at the mod.rs level
                    // (it needs the whole group, not one pair); per-pair geometry is still
                    // meaningful for the pieces that did pair up.
                }
                out.extend(changes_for_pair(
                    before_tree,
                    after_tree,
                    before,
                    after,
                    *tier,
                    tolerance,
                ));
            }
            GrobMatch::RemovedOnly(id) => out.push(GeometryChange {
                before: Some(id.clone()),
                after: None,
                tier: None,
                kind: GeometricChangeKind::Removed,
            }),
            GrobMatch::AddedOnly(id) => out.push(GeometryChange {
                before: None,
                after: Some(id.clone()),
                tier: None,
                kind: GeometricChangeKind::Added,
            }),
            GrobMatch::Ambiguous {
                before: is_before,
                grob,
                candidates,
            } => out.push(GeometryChange {
                before: is_before.then(|| grob.clone()),
                after: (!is_before).then(|| grob.clone()),
                tier: None,
                kind: GeometricChangeKind::UnmatchedAmbiguous {
                    before_side: *is_before,
                    candidates: candidates.clone(),
                },
            }),
        }
    }
    out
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

    fn id(grob_type: &str, ordinal: u32) -> GrobId {
        GrobId {
            grob_type: grob_type.to_owned(),
            context_path: vec!["Voice=one".to_owned()],
            moment: ProbeMoment::zero(),
            ordinal,
            piece: None,
        }
    }

    fn record(
        grob_type: &str,
        ordinal: u32,
        obj_id: u64,
        extent: (f64, f64),
        page: u32,
    ) -> GrobRecord {
        GrobRecord {
            id: id(grob_type, ordinal),
            interfaces: Vec::new(),
            cause_context: None,
            page,
            system: Some(0),
            geometry: RawGeometry {
                x_extent: Some(extent),
                y_extent: Some(extent),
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
    fn an_extent_change_beyond_tolerance_is_reported() {
        let before = tree(vec![record("NoteHead", 0, 1, (0.0, 1.0), 0)]);
        let after = tree(vec![record("NoteHead", 0, 1, (0.0, 2.0), 0)]);
        let matches = super::super::matching::match_grobs(&before, &after);
        let changes = geometric_changes(&before, &after, &matches, 0.01);
        assert!(changes
            .iter()
            .any(|c| c.kind == GeometricChangeKind::ExtentChanged));
    }

    #[test]
    fn sub_tolerance_extent_noise_is_not_reported() {
        let before = tree(vec![record("NoteHead", 0, 1, (0.0, 1.0), 0)]);
        let after = tree(vec![record("NoteHead", 0, 1, (0.0, 1.0001), 0)]);
        let matches = super::super::matching::match_grobs(&before, &after);
        let changes = geometric_changes(&before, &after, &matches, 0.01);
        assert!(changes.is_empty());
    }

    #[test]
    fn a_page_change_is_reported() {
        let before = tree(vec![record("NoteHead", 0, 1, (0.0, 1.0), 0)]);
        let after = tree(vec![record("NoteHead", 0, 1, (0.0, 1.0), 1)]);
        let matches = super::super::matching::match_grobs(&before, &after);
        let changes = geometric_changes(&before, &after, &matches, 0.01);
        assert!(changes
            .iter()
            .any(|c| c.kind == GeometricChangeKind::PageChanged));
    }
}
