// SPDX-License-Identifier: MIT OR Apache-2.0

//! Spatial hit-testing ([`spatial`]) and query by musical position ([`temporal`]), plus
//! [`QueryFilter`] — the type/interface/property filter shared by both.

pub mod spatial;
pub mod temporal;

pub use spatial::{Hit, Rect, SpatialIndex};
pub use temporal::{at_moment, in_measure, measure_boundaries};

use crate::model::{Classified, GrobNode, PropertySnapshot};

/// A filter over [`GrobNode`]s: by grob type, by supported interface (`docs/GLOSSARY.md`'s
/// `grob interface` entry — a grob may support several), and by a property snapshot predicate (the
/// property classification — "only grobs with a modified `color`"). Every field left `None` matches
/// everything; a filter with every field `None` matches every grob.
#[derive(Debug, Clone, Default)]
pub struct QueryFilter {
    /// Keep only grobs whose `kind` equals this exactly.
    pub kind: Option<String>,
    /// Keep only grobs supporting this interface.
    pub interface: Option<String>,
    /// Keep only grobs whose [`PropertySnapshot`] classifies this property as
    /// [`Classified::Modified`] — the caller supplies the snapshot (classification is a
    /// per-manifest-record operation; this filter does not compute one itself).
    pub modified_property: Option<String>,
}

impl QueryFilter {
    /// Whether `node` (with `snapshot`, when the caller has one) satisfies every field this filter
    /// sets. `modified_property` never matches when `snapshot` is `None` — a caller that cares
    /// about property classification is expected to supply one.
    #[must_use]
    pub fn matches(&self, node: &GrobNode, snapshot: Option<&PropertySnapshot>) -> bool {
        if let Some(kind) = &self.kind {
            if &node.kind != kind {
                return false;
            }
        }
        if let Some(interface) = &self.interface {
            if !node.interfaces.iter().any(|i| i == interface) {
                return false;
            }
        }
        if let Some(property) = &self.modified_property {
            let is_modified = snapshot.is_some_and(|snapshot| {
                snapshot.values.iter().any(|(name, classified)| {
                    name == property && matches!(classified, Classified::Modified { .. })
                })
            });
            if !is_modified {
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::geometry::Extent;
    use crate::manifest::{GrobId, ProbeMoment, PropertyValue};

    fn node(kind: &str, interfaces: &[&str]) -> GrobNode {
        GrobNode {
            id: GrobId {
                grob_type: kind.to_owned(),
                context_path: vec!["Voice=one".to_owned()],
                moment: ProbeMoment::zero(),
                ordinal: 0,
                piece: None,
            },
            kind: kind.to_owned(),
            interfaces: interfaces.iter().map(|s| (*s).to_owned()).collect(),
            x_parent: None,
            y_parent: None,
            system: None,
            page: 0,
            extent_x: Extent::zero(),
            extent_y: Extent::zero(),
            cause_engraver: None,
            absolute_position: None,
        }
    }

    #[test]
    fn an_empty_filter_matches_everything() {
        let filter = QueryFilter::default();
        assert!(filter.matches(&node("NoteHead", &[]), None));
    }

    #[test]
    fn kind_filter_matches_only_the_named_type() {
        let filter = QueryFilter {
            kind: Some("NoteHead".to_owned()),
            ..QueryFilter::default()
        };
        assert!(filter.matches(&node("NoteHead", &[]), None));
        assert!(!filter.matches(&node("Stem", &[]), None));
    }

    #[test]
    fn interface_filter_matches_a_grob_supporting_it_among_several() {
        let filter = QueryFilter {
            interface: Some("side-position-interface".to_owned()),
            ..QueryFilter::default()
        };
        assert!(filter.matches(
            &node("Fingering", &["grob-interface", "side-position-interface"]),
            None
        ));
        assert!(!filter.matches(&node("Fingering", &["grob-interface"]), None));
    }

    #[test]
    fn modified_property_filter_requires_a_matching_snapshot() {
        let filter = QueryFilter {
            modified_property: Some("color".to_owned()),
            ..QueryFilter::default()
        };
        let n = node("NoteHead", &[]);

        assert!(!filter.matches(&n, None), "no snapshot: never matches");

        let unmodified_snapshot = PropertySnapshot {
            grob: n.id.clone(),
            values: vec![("color".to_owned(), Classified::Default)],
        };
        assert!(!filter.matches(&n, Some(&unmodified_snapshot)));

        let modified_snapshot = PropertySnapshot {
            grob: n.id.clone(),
            values: vec![(
                "color".to_owned(),
                Classified::Modified {
                    value: PropertyValue::Symbol("red".to_owned()),
                },
            )],
        };
        assert!(filter.matches(&n, Some(&modified_snapshot)));
    }
}
