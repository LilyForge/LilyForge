// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`at_moment`] and [`in_measure`] — query by musical position, using `groblens`'s **own**
//! [`ProbeMoment`] (`crate::manifest::ProbeMoment`), never `lilyparse::Moment`.
//!
//! # Measure boundaries, derived from the manifest's own recorded moments
//!
//! `groblens` has no independent notion of a time-signature-driven measure grid — nothing in this
//! crate's dependency graph parses `\time` — so [`in_measure`] derives boundaries the only way the
//! manifest itself makes possible: the distinct, sorted moments of every `NonMusicalPaperColumn`
//! and `BarLine` grob in the tree (`docs/GLOSSARY.md`'s `non-musical column` entry: "line breaks
//! may only occur at non-musical columns," and a bar line is exactly where LilyPond itself marks a
//! measure boundary). Measure `N` (0-based) is every grob whose moment falls in
//! `[boundaries[N], boundaries[N + 1))`; a `measure` beyond the last boundary yields an empty
//! result rather than a fabricated one.
//!
//! # The degenerate-moment fallback
//!
//! A grob the probe could not attach to a context (`crate::manifest::UNATTACHED_CONTEXT`,
//! `docs/GROBLENS-PROBE.md` §2.1 — `StaffSymbol`, `Clef`, `TimeSignature`, a piece's final
//! `BarLine`) carries whatever moment `lilyforge-find-moment`'s bounded recursive walk happened to
//! land on, which is not a musically meaningful position for that grob — the probe's own finding on
//! grobs with no clear musical-time attachment. [`in_measure`] excludes every such grob from every
//! measure's result, rather than attributing it to whichever measure its degenerate moment happens
//! to coincide with.

use crate::manifest::{GrobId, ProbeMoment, UNATTACHED_CONTEXT};
use crate::model::GrobTree;

/// Every grob whose [`ProbeMoment`] equals `moment` exactly.
#[must_use]
pub fn at_moment(tree: &GrobTree, moment: ProbeMoment) -> Vec<GrobId> {
    tree.nodes()
        .filter(|node| node.id.moment == moment)
        .map(|node| node.id.clone())
        .collect()
}

/// The distinct, sorted moments of every `NonMusicalPaperColumn`/`BarLine` grob in `tree` — see
/// the module documentation for why this, and not a time-signature grid, is how measure
/// boundaries are derived.
#[must_use]
pub fn measure_boundaries(tree: &GrobTree) -> Vec<ProbeMoment> {
    let mut boundaries: Vec<ProbeMoment> = tree
        .nodes()
        .filter(|node| node.kind == "NonMusicalPaperColumn" || node.kind == "BarLine")
        .map(|node| node.id.moment)
        .collect();
    boundaries.sort_unstable();
    boundaries.dedup();
    boundaries
}

/// Whether `id` is the [`crate::manifest::UNATTACHED_CONTEXT`] sentinel — the module
/// documentation's degenerate-moment fallback signal.
fn has_unattached_context(id: &GrobId) -> bool {
    id.context_path.len() == 1 && id.context_path[0] == UNATTACHED_CONTEXT
}

/// Every grob (excluding the degenerate-moment fallback, per the module documentation) whose
/// moment falls within measure `measure` (0-based), per [`measure_boundaries`]. Empty for a
/// `measure` at or beyond the number of boundaries found — never a fabricated grouping.
#[must_use]
pub fn in_measure(tree: &GrobTree, measure: u32) -> Vec<GrobId> {
    let boundaries = measure_boundaries(tree);
    let Some(&start) = boundaries.get(measure as usize) else {
        return Vec::new();
    };
    let end = boundaries.get(measure as usize + 1).copied();

    tree.nodes()
        .filter(|node| !has_unattached_context(&node.id))
        .filter(|node| node.id.moment >= start && end.is_none_or(|end| node.id.moment < end))
        .map(|node| node.id.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::geometry::StaffSize;
    use crate::manifest::{GrobRecord, PropertyValue, Rational, RawGeometry};

    fn record_at(grob_type: &str, ordinal: u32, obj_id: u64, main: (i64, i64)) -> GrobRecord {
        GrobRecord {
            id: GrobId {
                grob_type: grob_type.to_owned(),
                context_path: vec!["Voice=one".to_owned(), "Staff".to_owned()],
                moment: ProbeMoment {
                    main: Rational::new(main.0, main.1),
                    grace: Rational::from_integer(0),
                },
                ordinal,
                piece: None,
            },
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

    fn build(records: &[GrobRecord]) -> GrobTree {
        GrobTree::from_manifest(records, StaffSize::from_points_per_staff_space(5.0))
    }

    #[test]
    fn at_moment_finds_every_grob_sharing_that_exact_moment() {
        let a = record_at("NoteHead", 0, 1, (1, 4));
        let b = record_at("Stem", 0, 2, (1, 4));
        let c = record_at("NoteHead", 1, 3, (1, 2));
        let tree = build(&[a.clone(), b.clone(), c.clone()]);
        let mut found = at_moment(
            &tree,
            ProbeMoment {
                main: Rational::new(1, 4),
                grace: Rational::from_integer(0),
            },
        );
        found.sort();
        let mut expected = vec![a.id, b.id];
        expected.sort();
        assert_eq!(found, expected);
    }

    #[test]
    fn in_measure_groups_grobs_by_bar_line_derived_boundaries() {
        // Two measures: [0, 1) and [1, 2), each with a NonMusicalPaperColumn marking its start
        // and one NoteHead inside it.
        let bar0 = record_at("NonMusicalPaperColumn", 0, 1, (0, 1));
        let note0 = record_at("NoteHead", 0, 2, (0, 1));
        let bar1 = record_at("NonMusicalPaperColumn", 1, 3, (1, 1));
        let note1 = record_at("NoteHead", 1, 4, (1, 1));
        let tree = build(&[bar0.clone(), note0.clone(), bar1.clone(), note1.clone()]);

        let measure0 = in_measure(&tree, 0);
        assert!(measure0.contains(&bar0.id));
        assert!(measure0.contains(&note0.id));
        assert!(!measure0.contains(&note1.id));

        let measure1 = in_measure(&tree, 1);
        assert!(measure1.contains(&bar1.id));
        assert!(measure1.contains(&note1.id));
        assert!(!measure1.contains(&note0.id));
    }

    #[test]
    fn in_measure_beyond_the_last_boundary_is_empty_not_fabricated() {
        let bar0 = record_at("NonMusicalPaperColumn", 0, 1, (0, 1));
        let tree = build(std::slice::from_ref(&bar0));
        assert!(in_measure(&tree, 5).is_empty());
    }

    #[test]
    fn in_measure_excludes_a_grob_with_the_unattached_context_fallback() {
        let bar0 = record_at("NonMusicalPaperColumn", 0, 1, (0, 1));
        let mut unattached = record_at("StaffSymbol", 0, 2, (0, 1));
        unattached.id.context_path = vec![UNATTACHED_CONTEXT.to_owned()];
        let tree = build(&[bar0.clone(), unattached.clone()]);
        let measure0 = in_measure(&tree, 0);
        assert!(!measure0.contains(&unattached.id));
    }

    #[test]
    fn measure_boundaries_is_sorted_and_deduplicated() {
        let a = record_at("NonMusicalPaperColumn", 0, 1, (1, 1));
        let b = record_at("BarLine", 0, 2, (0, 1));
        let c = record_at("NonMusicalPaperColumn", 1, 3, (1, 1)); // duplicate moment
        let tree = build(&[a, b, c]);
        let boundaries = measure_boundaries(&tree);
        assert_eq!(
            boundaries,
            vec![
                ProbeMoment {
                    main: Rational::from_integer(0),
                    grace: Rational::from_integer(0)
                },
                ProbeMoment {
                    main: Rational::from_integer(1),
                    grace: Rational::from_integer(0)
                },
            ]
        );
    }
}
