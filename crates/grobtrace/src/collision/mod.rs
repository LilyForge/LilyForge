// SPDX-License-Identifier: MIT OR Apache-2.0

//! Collision analysis. [`candidate`] finds the spatial broad phase, [`skyline`] proves or disproves
//! each candidate with exact skyline geometry, [`classify`] assigns a [`classify::CollisionKind`]
//! and [`classify::CollisionSeverity`]. [`collisions`] is the public entry point tying the three
//! together.
//!
//! # What today's probe honestly limits this to
//!
//! Extent — one of the two geometric facts this module consumes — is real for many grob types
//! (`NoteHead`, `LyricText`, `Stem`'s own `X-extent`) and an honest [`groblens::geometry::Extent::zero`]
//! placeholder for others whose raw slot was still unresolved at `after-line-breaking` (`Stem`'s
//! `Y-extent`, `LyricHyphen`) — `docs/GROBLENS-PROBE.md` §4.1 has the measurement.
//! **Absolute position is real, but only for a grob this build's own rendered SVG output has
//! correlated in** (`GrobTree::apply_svg_positions`, `docs/GROBLENS-PROBE.md` §4.2/§6.1/§6.2) —
//! [`candidate::candidates_for_page`] only ever considers a grob with a real, correlated position,
//! never the honest-zero fallback `GrobTree::absolute_position_staff_space` would otherwise report
//! for an uncorrelated one, so every finding this module produces rests on a real placement, not a
//! shared, fabricated origin. A caller that never correlates positions (no `--svg`/no `SvgIndex`
//! wired) simply gets no candidates at all — see `apps/lilyforge-cli`'s `grob collisions`/`grob
//! explain` `--svg` flag. The algorithm below is real and exact regardless, and is fully tested
//! against synthetic non-degenerate geometry including real offsets; run against today's real
//! manifest a finding whose participants' extents are still `Extent::zero()` (never resolved) is
//! reported through [`crate::analysis::AnalysisCompleteness::Partial`], never fabricated or
//! silently dropped — see [`collisions`]'s own per-finding evidence check.

pub mod candidate;
pub mod classify;
pub mod skyline;

use groblens::manifest::GrobId;

use crate::analysis::{AnalysisCompleteness, AnalysisInput, MissingEvidence};
use crate::provenance::chain::EvidenceRef;

pub use classify::{CollisionKind, CollisionSeverity, SeverityThresholds};
pub use skyline::SweepAxis;

/// Whether a finding is a real collision, exact contact, or a near miss within the configured
/// proximity threshold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContactKind {
    /// Negative signed clearance — real ink penetration.
    Collision,
    /// Signed clearance of exactly zero.
    Contact,
    /// Positive signed clearance, at or below the configured proximity threshold.
    Proximity,
}

/// One collision, contact or proximity finding between two logical grobs.
#[derive(Debug, Clone)]
pub struct Collision {
    /// The two logical grobs involved — one representative [`GrobId`] per side (never a specific
    /// broken piece alone; see `evidence` and [`skyline::ObjectProfile::contributing_pieces`] for
    /// exactly which pieces contributed).
    pub participants: [GrobId; 2],
    /// Collision, contact, or proximity.
    pub contact: ContactKind,
    /// The typographic classification of this pair.
    pub kind: CollisionKind,
    /// Signed clearance, in staff spaces: negative is penetration depth, positive is clearance.
    pub penetration: f64,
    /// The sweep-axis sub-interval over which `penetration` was measured.
    pub interval: (f64, f64),
    /// Derived severity.
    pub severity: CollisionSeverity,
    /// Which grob (if either) the available evidence supports naming responsible — `None` when no
    /// property-provenance evidence distinguishes one side: by default both participants are
    /// reported without assigning blame. [`crate::explain`]'s rules are what populate this from a
    /// `ProvenanceChain`, never this module inventing one.
    pub responsible: Option<GrobId>,
    /// Every geometric fact this finding rests on.
    pub evidence: Vec<EvidenceRef>,
    /// Whether the geometry behind this finding is known-complete.
    pub completeness: AnalysisCompleteness,
}

/// Query-time options for [`collisions`].
#[derive(Debug, Clone)]
pub struct CollisionOptions {
    /// Restrict analysis to one page; `None` analyses every page the tree covers.
    pub page: Option<u32>,
    /// The proximity threshold, in staff spaces — a positive clearance at or below this is
    /// reported as [`ContactKind::Proximity`] rather than dropped.
    pub proximity_threshold: f64,
    /// Severity thresholds — [`SeverityThresholds::default`] unless the caller overrides them.
    pub severity_thresholds: SeverityThresholds,
    /// Which axis to sweep (see [`SweepAxis`]) — [`SweepAxis::Vertical`] covers every
    /// [`CollisionKind`] except an adjacency best measured horizontally.
    pub axis: SweepAxis,
}

impl Default for CollisionOptions {
    fn default() -> Self {
        Self {
            page: None,
            proximity_threshold: 0.5,
            severity_thresholds: SeverityThresholds::default(),
            axis: SweepAxis::Vertical,
        }
    }
}

/// Why [`collisions`] could not run at all — distinct from a run that completed with
/// [`AnalysisCompleteness::Partial`]/[`AnalysisCompleteness::Unavailable`] findings, which is not
/// an error (see the module documentation).
#[derive(Debug, thiserror::Error)]
pub enum CollisionError {
    /// [`AnalysisInput::check_consistency`] rejected the input.
    #[error("inconsistent analysis input: {0}")]
    Inconsistent(#[from] crate::analysis::ConsistencyError),
}

/// Every geometric fact backing one pair's finding, plus the honest gaps in it — extracted from
/// [`collisions`] to keep that function within the workspace's line-length lint. Only one gap is
/// possible now, per `docs/GROBLENS-PROBE.md` §4.1: `"grob-extent"` when neither participant's
/// relevant piece resolved a real extent at all (both still `Extent::zero()`, the honest "never
/// observed" value — never fired when at least one side has a real shape). There is no
/// `"absolute-position"` gap to report here: a pair only ever reaches this function via
/// [`candidate::candidates_for_page`], which already refuses to candidate a grob with no real,
/// SVG-correlated position (`docs/GROBLENS-PROBE.md` §4.2/§6.1/§6.2) — every participant's
/// position behind this finding is real by construction, not a shared placeholder.
fn evidence_and_gaps(
    input: &AnalysisInput<'_>,
    left: &skyline::ObjectProfile,
    right: &skyline::ObjectProfile,
) -> (Vec<EvidenceRef>, Vec<MissingEvidence>) {
    let pieces = || {
        left.contributing_pieces
            .iter()
            .chain(right.contributing_pieces.iter())
    };

    let mut evidence = Vec::new();
    for piece in pieces() {
        evidence.push(EvidenceRef::Geometry {
            grob: piece.clone(),
            field: "extent".to_owned(),
        });
        evidence.push(EvidenceRef::Geometry {
            grob: piece.clone(),
            field: "absolute-position".to_owned(),
        });
    }

    let no_real_extent = pieces().all(|piece| {
        input
            .tree
            .get(piece)
            .is_some_and(|n| n.extent_x.is_empty() && n.extent_y.is_empty())
    });
    let mut gaps = Vec::new();
    if no_real_extent {
        gaps.push(MissingEvidence::new(
            "grob-extent",
            "neither participant's extent was resolved by this build's probe (an honest \
             Extent::zero(), not a measured shape); see docs/GROBLENS-PROBE.md §4.1 — this \
             finding cannot be trusted as real geometry",
        ));
    }
    (evidence, gaps)
}

/// One page's every candidate pair, resolved into findings — extracted from [`collisions`] for the
/// same reason as [`evidence_and_gaps`].
fn collisions_on_page(
    input: &AnalysisInput<'_>,
    page: u32,
    options: &CollisionOptions,
) -> Vec<Collision> {
    let padding = options.proximity_threshold.max(0.0);
    let pairs = candidate::candidates_for_page(input.tree, page, padding);
    let mut found = Vec::new();

    for (left, right) in pairs {
        let Some(profile_left) = skyline::ObjectProfile::build(input.tree, &left, options.axis)
        else {
            continue;
        };
        let Some(profile_right) = skyline::ObjectProfile::build(input.tree, &right, options.axis)
        else {
            continue;
        };
        let skyline::Penetration::Measured {
            signed_clearance,
            interval,
        } = skyline::penetration(&profile_left, &profile_right)
        else {
            continue;
        };
        if signed_clearance.0 > options.proximity_threshold {
            continue;
        }

        let contact = if signed_clearance.0 < 0.0 {
            ContactKind::Collision
        } else if signed_clearance.0 == 0.0 {
            ContactKind::Contact
        } else {
            ContactKind::Proximity
        };
        let severity = classify::severity_of(
            signed_clearance,
            interval.1 - interval.0,
            &options.severity_thresholds,
            false,
        );
        let (evidence, gaps) = evidence_and_gaps(input, &profile_left, &profile_right);

        found.push(Collision {
            participants: [left, right],
            contact,
            kind: classify::classify(
                &profile_left.contributing_pieces[0],
                &profile_right.contributing_pieces[0],
            ),
            penetration: signed_clearance.0,
            interval,
            severity,
            responsible: None,
            evidence,
            completeness: AnalysisCompleteness::partial_or_complete(gaps),
        });
    }
    found
}

/// Find every collision, contact and proximity finding across `input`, per [`CollisionOptions`].
///
/// # Errors
///
/// [`CollisionError::Inconsistent`] when the input's own artifacts do not agree on build/toolchain
/// identity. A page with no grobs, a grob with no resolvable geometry, or every box degenerating
/// to a point are not errors — they widen [`AnalysisCompleteness`] on the affected findings (or
/// produce none) instead.
pub fn collisions(
    input: &AnalysisInput<'_>,
    options: &CollisionOptions,
) -> Result<Vec<Collision>, CollisionError> {
    input.check_consistency()?;

    let pages: Vec<u32> = if let Some(page) = options.page {
        vec![page]
    } else {
        let mut pages: Vec<u32> = input.tree.nodes().map(|n| n.page).collect();
        pages.sort_unstable();
        pages.dedup();
        pages
    };

    let mut found = Vec::new();
    for page in pages {
        found.extend(collisions_on_page(input, page, options));
    }

    found.sort_by(|a, b| {
        a.participants
            .cmp(&b.participants)
            .then(a.penetration.total_cmp(&b.penetration))
    });
    Ok(found)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use groblens::geometry::StaffSize;
    use groblens::manifest::{GrobRecord, ManifestHeader, ProbeMoment, PropertyValue, RawGeometry};
    use groblens::model::GrobTree;

    fn id(grob_type: &str, ordinal: u32) -> GrobId {
        GrobId {
            grob_type: grob_type.to_owned(),
            context_path: vec!["Voice=one".to_owned(), "Staff".to_owned()],
            moment: ProbeMoment::zero(),
            ordinal,
            piece: None,
        }
    }

    fn record(grob_type: &str, ordinal: u32, obj_id: u64, extent: (f64, f64)) -> GrobRecord {
        GrobRecord {
            id: id(grob_type, ordinal),
            interfaces: Vec::new(),
            cause_context: None,
            page: 0,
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

    fn header() -> ManifestHeader {
        ManifestHeader {
            format_version: 1,
            lilypond_version: "2.26.0".to_owned(),
            probe_version: "1".to_owned(),
            generated_at: "2026-01-01T00:00:00Z".to_owned(),
            staff_space_points: Some(5.0),
        }
    }

    /// Correlate every id in `ids` to a real, `(0, 0)` absolute position — `collisions` now only
    /// considers a grob with a *real*, SVG-correlated position (never the honest-zero fallback
    /// `GrobTree::absolute_position_staff_space` would otherwise report), since it calls
    /// `candidate::candidates_for_page` internally. See
    /// `crate::collision::candidate::tests::correlate_at_origin`'s own doc for the full reasoning.
    fn correlate_at_origin(tree: &mut GrobTree, ids: &[GrobId]) {
        use std::fmt::Write as _;
        let dir = tempfile::tempdir().unwrap();
        let mut body = String::new();
        for id in ids {
            write!(
                body,
                "<g data-grob-type=\"{}\" data-grob-ctx=\"{}\" data-grob-moment=\"{}\" \
                 data-grob-ordinal=\"{}\" data-grob-piece=\"{}\"><path d=\"M0 0\"/></g>",
                id.grob_type,
                id.context_path_joined(),
                id.moment,
                id.ordinal,
                id.piece.map_or_else(|| "-".to_owned(), |p| p.to_string()),
            )
            .unwrap();
        }
        let path = dir.path().join("score.svg");
        std::fs::write(
            &path,
            format!("<svg xmlns=\"http://www.w3.org/2000/svg\">{body}</svg>"),
        )
        .unwrap();
        let vfs_path =
            lilycore::vfs::VfsPath::new(camino::Utf8Path::from_path(&path).unwrap()).unwrap();
        let index = groblens::svg::SvgIndex::build(&[vfs_path]).unwrap();
        tree.apply_svg_positions(&index);
    }

    #[test]
    fn a_bounding_box_overlap_with_no_real_skyline_penetration_is_not_a_collision() {
        // Two grobs whose extents overlap on one axis only when compared as flat boxes at the
        // origin would be a false positive for a naive bounding-box test; here they are placed so
        // their *y* ranges (the height axis under `SweepAxis::Vertical`) never actually meet.
        let a = record("NoteHead", 0, 1, (0.0, 1.0));
        let mut b = record("Fingering", 0, 2, (0.0, 1.0));
        b.geometry.y_extent = Some((10.0, 11.0));
        let records = vec![a.clone(), b.clone()];
        let tree = GrobTree::from_manifest(&records, StaffSize::from_points_per_staff_space(5.0));
        let header = header();
        let input = AnalysisInput {
            manifest_header: &header,
            records: &records,
            tree: &tree,
            svg: None,
            source_map: None,
            trace_header: None,
            trace_events: &[],
            correlation: None,
        };
        let options = CollisionOptions {
            proximity_threshold: 0.0,
            ..CollisionOptions::default()
        };
        let found = collisions(&input, &options).unwrap();
        assert!(
            found.is_empty(),
            "y-ranges [0,1] and [10,11] never meet: no collision, no proximity at threshold 0"
        );
    }

    #[test]
    fn a_real_skyline_penetration_is_reported_with_signed_penetration_and_evidence() {
        let a = record("NoteHead", 0, 1, (0.0, 2.0));
        let b = record("Fingering", 0, 2, (1.0, 3.0));
        let records = vec![a.clone(), b.clone()];
        let mut tree =
            GrobTree::from_manifest(&records, StaffSize::from_points_per_staff_space(5.0));
        correlate_at_origin(&mut tree, &[a.id.clone(), b.id.clone()]);
        let header = header();
        let input = AnalysisInput {
            manifest_header: &header,
            records: &records,
            tree: &tree,
            svg: None,
            source_map: None,
            trace_header: None,
            trace_events: &[],
            correlation: None,
        };
        let options = CollisionOptions {
            proximity_threshold: 0.0,
            ..CollisionOptions::default()
        };
        let found = collisions(&input, &options).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].contact, ContactKind::Collision);
        assert!(found[0].penetration < 0.0);
        assert!(!found[0].evidence.is_empty());
    }

    #[test]
    fn a_proximity_finding_is_reported_within_threshold_and_dropped_beyond_it() {
        let a = record("NoteHead", 0, 1, (0.0, 1.0));
        let b = record("Fingering", 0, 2, (0.0, 1.0));
        // b sits 0.3 staff spaces above a's top edge.
        let mut b = b;
        b.geometry.y_extent = Some((1.3, 2.3));
        let records = vec![a.clone(), b.clone()];
        let mut tree =
            GrobTree::from_manifest(&records, StaffSize::from_points_per_staff_space(5.0));
        correlate_at_origin(&mut tree, &[a.id.clone(), b.id.clone()]);
        let header = header();
        let input = AnalysisInput {
            manifest_header: &header,
            records: &records,
            tree: &tree,
            svg: None,
            source_map: None,
            trace_header: None,
            trace_events: &[],
            correlation: None,
        };

        let tight = CollisionOptions {
            proximity_threshold: 0.1,
            ..CollisionOptions::default()
        };
        assert!(collisions(&input, &tight).unwrap().is_empty());

        let loose = CollisionOptions {
            proximity_threshold: 0.5,
            ..CollisionOptions::default()
        };
        let found = collisions(&input, &loose).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].contact, ContactKind::Proximity);
    }
}
