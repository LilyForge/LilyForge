// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`OverlayPrimitive`] — declarative, renderer-independent overlay data.
//!
//! # No colour, no stroke width, no styling
//!
//! `docs/ARCHITECTURE.md` §3.8: `groblens` "does not own... drawing anything." Every variant here
//! carries only geometry (already converted to staff-space/SVG units — the two coincide 1:1, per
//! `crate::geometry`'s measured chain) and a reference back to the [`GrobId`] it describes.
//! Presentation — colour, whether a layer is currently toggled on, line thickness — belongs to
//! whatever renders this (the IDE's grob tools), never to this crate.

use crate::manifest::GrobId;

/// Which reference-point axis a value on [`OverlayPrimitive::SkylineOutline`] or
/// [`OverlayPrimitive::ParentRelationLine`] belongs to — `docs/GLOSSARY.md`'s `reference point`
/// entry: X and Y are frequently answered by different parents, so a primitive that mixes them
/// without saying which would be exactly the "shows only one" failure that entry warns against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    /// The horizontal axis.
    X,
    /// The vertical axis.
    Y,
}

/// The semantic layer a primitive belongs to — a caller (the eventual IDE) toggles whole
/// categories on or off without this crate knowing anything about a layer-toggle widget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    /// [`OverlayPrimitive::ExtentBox`].
    Extents,
    /// [`OverlayPrimitive::SkylineOutline`].
    Skylines,
    /// [`OverlayPrimitive::ParentRelationLine`].
    Parentage,
    /// [`OverlayPrimitive::ReferencePointMarker`] and [`OverlayPrimitive::AnchorPoint`].
    References,
}

/// One declarative overlay shape, in staff-space/SVG units — a small, closed enumeration. See the
/// module documentation for the styling-free design.
#[derive(Debug, Clone, PartialEq)]
pub enum OverlayPrimitive {
    /// A grob's combined X/Y extent, drawn as a box at its absolute position — `crate::model`'s
    /// `extent_x`/`extent_y`, already resolved to an absolute box by whoever built this
    /// primitive (never a raw, still-relative [`crate::geometry::Extent`]).
    ExtentBox {
        /// The grob this box describes.
        grob: GrobId,
        /// `(min_x, min_y)`.
        min: (f64, f64),
        /// `(max_x, max_y)`.
        max: (f64, f64),
    },
    /// The single point marking a grob's own reference point (`docs/GLOSSARY.md`'s `reference
    /// point` entry) — its absolute position.
    ReferencePointMarker {
        /// The grob this marker describes.
        grob: GrobId,
        /// The marker's absolute position.
        at: (f64, f64),
    },
    /// A skyline's outline (`docs/GLOSSARY.md`'s `skyline` entry), as its raw buildings —
    /// see `crate::geometry::Skyline::to_buildings`.
    SkylineOutline {
        /// The grob this skyline describes.
        grob: GrobId,
        /// Which physical axis this outline **sweeps along** — `X` for a
        /// `crate::geometry::SkylinePair` built from a vertical-stacking sweep (each building is
        /// `(start_x, end_x, height_y)`, drawn as a horizontal segment), `Y` for one built from a
        /// horizontal-adjacency sweep (`(start_y, end_y, height_x)`, drawn as a vertical segment).
        /// **Not** which side of the pair (`above`/`below`, `left`/`right`) this outline is — both
        /// sides of one `SkylinePair` share the same sweep axis and so always carry the same
        /// `Axis` here; a caller building both from one pair must never tag one side `X` and the
        /// other `Y` on the mistaken assumption that `axis` distinguishes them (a bug this crate
        /// once had: it renders as a stray vertical tick or two for a single grob's own tiny
        /// skyline, but a scattered, clearly-wrong mess once several grobs' `below` sides are
        /// merged into one real multi-building profile).
        axis: Axis,
        /// `(start, end, height)` triples, in absolute staff-space/SVG units along the outline's
        /// own axis.
        buildings: Vec<(f64, f64, f64)>,
    },
    /// A notable point associated with a grob, distinct from its reference point — reserved for a
    /// future, independently meaningful anchor (for example a source-mapped rendering anchor); kept
    /// as its own variant now, since the enum is closed, rather than added later and risking a
    /// breaking change to this type.
    AnchorPoint {
        /// The grob this anchor describes.
        grob: GrobId,
        /// The anchor's absolute position.
        at: (f64, f64),
    },
    /// A line from a grob to its X-parent or Y-parent's absolute position — the dual-parentage
    /// relationship itself, drawn.
    ParentRelationLine {
        /// The grob whose parent this line points to.
        grob: GrobId,
        /// Which axis's parent this line shows.
        axis: Axis,
        /// The grob's own absolute position.
        from: (f64, f64),
        /// The parent's absolute position.
        to: (f64, f64),
    },
}

impl OverlayPrimitive {
    /// The [`GrobId`] every variant carries.
    #[must_use]
    pub fn grob(&self) -> &GrobId {
        match self {
            Self::ExtentBox { grob, .. }
            | Self::ReferencePointMarker { grob, .. }
            | Self::SkylineOutline { grob, .. }
            | Self::AnchorPoint { grob, .. }
            | Self::ParentRelationLine { grob, .. } => grob,
        }
    }

    /// This primitive's semantic layer.
    #[must_use]
    pub fn layer(&self) -> Layer {
        match self {
            Self::ExtentBox { .. } => Layer::Extents,
            Self::SkylineOutline { .. } => Layer::Skylines,
            Self::ParentRelationLine { .. } => Layer::Parentage,
            Self::ReferencePointMarker { .. } | Self::AnchorPoint { .. } => Layer::References,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::manifest::ProbeMoment;

    fn id(grob_type: &str) -> GrobId {
        GrobId {
            grob_type: grob_type.to_owned(),
            context_path: vec!["Voice=one".to_owned()],
            moment: ProbeMoment::zero(),
            ordinal: 0,
            piece: None,
        }
    }

    #[test]
    fn every_variant_reports_its_own_grob_and_layer() {
        let cases: Vec<(OverlayPrimitive, Layer)> = vec![
            (
                OverlayPrimitive::ExtentBox {
                    grob: id("NoteHead"),
                    min: (0.0, 0.0),
                    max: (1.0, 1.0),
                },
                Layer::Extents,
            ),
            (
                OverlayPrimitive::ReferencePointMarker {
                    grob: id("NoteHead"),
                    at: (0.0, 0.0),
                },
                Layer::References,
            ),
            (
                OverlayPrimitive::SkylineOutline {
                    grob: id("NoteHead"),
                    axis: Axis::X,
                    buildings: vec![(0.0, 1.0, 2.0)],
                },
                Layer::Skylines,
            ),
            (
                OverlayPrimitive::AnchorPoint {
                    grob: id("NoteHead"),
                    at: (1.0, 1.0),
                },
                Layer::References,
            ),
            (
                OverlayPrimitive::ParentRelationLine {
                    grob: id("NoteHead"),
                    axis: Axis::Y,
                    from: (0.0, 0.0),
                    to: (0.0, 5.0),
                },
                Layer::Parentage,
            ),
        ];
        for (primitive, expected_layer) in cases {
            assert_eq!(primitive.grob(), &id("NoteHead"));
            assert_eq!(primitive.layer(), expected_layer);
        }
    }
}
