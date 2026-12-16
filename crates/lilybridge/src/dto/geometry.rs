// SPDX-License-Identifier: MIT OR Apache-2.0

//! The `geometry` domain: a projection of `groblens::overlay` — the Geometry Overlay renderer's own
//! wire shape.
//!
//! Every [`OverlayPrimitiveDto`] variant carries coordinates exactly as
//! [`groblens::overlay::OverlayPrimitive`] already resolved them — "already converted to
//! staff-space/SVG units... the two coincide 1:1" (that type's own module doc). This crate does
//! not convert, round or otherwise touch a single coordinate; the frontend's overlay layer draws
//! what it is given, in the same coordinate space the SVG preview already uses.

use groblens::overlay::{Axis, Layer, OverlayPrimitive};
use groblens::query::Rect;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::dto::grob::{GrobIdDto, PointDto};

/// One skyline "building" — `(start, end, height)`, mirroring
/// [`OverlayPrimitive::SkylineOutline`]'s own tuple element exactly, but as a named struct: see
/// [`PointDto`]'s own doc for why a bare Rust tuple never crosses this wire.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct BuildingDto {
    /// Where the building starts.
    pub start: f64,
    /// Where the building ends.
    pub end: f64,
    /// The building's height.
    pub height: f64,
}

impl From<(f64, f64, f64)> for BuildingDto {
    fn from((start, end, height): (f64, f64, f64)) -> Self {
        Self { start, end, height }
    }
}

/// Mirrors [`Axis`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum AxisDto {
    /// [`Axis::X`].
    X,
    /// [`Axis::Y`].
    Y,
}

impl From<Axis> for AxisDto {
    fn from(axis: Axis) -> Self {
        match axis {
            Axis::X => Self::X,
            Axis::Y => Self::Y,
        }
    }
}

/// Mirrors [`Layer`] — which independently-toggleable overlay layer a primitive belongs to (extent
/// boxes, reference points, skylines, anchors, parent-relation lines — each independently
/// toggleable).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum LayerDto {
    /// [`Layer::Extents`].
    Extents,
    /// [`Layer::Skylines`].
    Skylines,
    /// [`Layer::Parentage`].
    Parentage,
    /// [`Layer::References`].
    References,
}

impl From<Layer> for LayerDto {
    fn from(layer: Layer) -> Self {
        match layer {
            Layer::Extents => Self::Extents,
            Layer::Skylines => Self::Skylines,
            Layer::Parentage => Self::Parentage,
            Layer::References => Self::References,
        }
    }
}

/// Mirrors [`OverlayPrimitive`] — one variant per case, no more, no fewer. Every coordinate here
/// is already absolute/resolved; see this module's own doc.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum OverlayPrimitiveDto {
    /// [`OverlayPrimitive::ExtentBox`].
    ExtentBox {
        /// The grob this box describes.
        grob: GrobIdDto,
        /// The box's minimum corner.
        min: PointDto,
        /// The box's maximum corner.
        max: PointDto,
    },
    /// [`OverlayPrimitive::ReferencePointMarker`].
    ReferencePointMarker {
        /// The grob whose reference point this marks.
        grob: GrobIdDto,
        /// The point.
        at: PointDto,
    },
    /// [`OverlayPrimitive::SkylineOutline`].
    SkylineOutline {
        /// The grob this skyline belongs to.
        grob: GrobIdDto,
        /// Which axis.
        axis: AxisDto,
        /// The buildings, in skyline-building order.
        buildings: Vec<BuildingDto>,
    },
    /// [`OverlayPrimitive::AnchorPoint`].
    AnchorPoint {
        /// The grob this anchor belongs to.
        grob: GrobIdDto,
        /// The point.
        at: PointDto,
    },
    /// [`OverlayPrimitive::ParentRelationLine`].
    ParentRelationLine {
        /// The child grob.
        grob: GrobIdDto,
        /// Which axis this parent relation is along.
        axis: AxisDto,
        /// The child's own reference point.
        from: PointDto,
        /// The parent's reference point.
        to: PointDto,
    },
}

impl From<&OverlayPrimitive> for OverlayPrimitiveDto {
    fn from(primitive: &OverlayPrimitive) -> Self {
        match primitive {
            OverlayPrimitive::ExtentBox { grob, min, max } => Self::ExtentBox {
                grob: GrobIdDto::from(grob),
                min: PointDto::from(*min),
                max: PointDto::from(*max),
            },
            OverlayPrimitive::ReferencePointMarker { grob, at } => Self::ReferencePointMarker {
                grob: GrobIdDto::from(grob),
                at: PointDto::from(*at),
            },
            OverlayPrimitive::SkylineOutline {
                grob,
                axis,
                buildings,
            } => Self::SkylineOutline {
                grob: GrobIdDto::from(grob),
                axis: AxisDto::from(*axis),
                buildings: buildings.iter().copied().map(BuildingDto::from).collect(),
            },
            OverlayPrimitive::AnchorPoint { grob, at } => Self::AnchorPoint {
                grob: GrobIdDto::from(grob),
                at: PointDto::from(*at),
            },
            OverlayPrimitive::ParentRelationLine {
                grob,
                axis,
                from,
                to,
            } => Self::ParentRelationLine {
                grob: GrobIdDto::from(grob),
                axis: AxisDto::from(*axis),
                from: PointDto::from(*from),
                to: PointDto::from(*to),
            },
        }
    }
}

/// One page's overlay scene — mirrors [`groblens::overlay::OverlayScene`]'s public fields.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct OverlaySceneDto {
    /// The page this scene belongs to.
    pub page: u32,
    /// Every primitive, already culled to the requested viewport when one was given (a client
    /// requests only the primitives for the currently visible viewport — the backend does the
    /// culling, via [`groblens::overlay::OverlayScene::culled`], never the frontend).
    pub primitives: Vec<OverlayPrimitiveDto>,
}

/// An axis-aligned rectangle in SVG user units — `geometry/scene`'s optional culling viewport, and
/// each hit's box in `grob/hit-test`'s answer. Mirrors [`groblens::query::Rect`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct RectDto {
    /// The rectangle's minimum corner.
    pub min: PointDto,
    /// The rectangle's maximum corner.
    pub max: PointDto,
}

impl From<Rect> for RectDto {
    fn from(rect: Rect) -> Self {
        Self {
            min: rect.min.into(),
            max: rect.max.into(),
        }
    }
}

impl From<RectDto> for Rect {
    fn from(rect: RectDto) -> Self {
        Self {
            min: rect.min.into(),
            max: rect.max.into(),
        }
    }
}

/// `geometry/scene`'s parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct GeometrySceneParamsDto {
    /// Which build's instrumented manifest to draw an overlay for.
    pub build: String,
    /// Which page.
    pub page: u32,
    /// Restrict to primitives whose grob's bounding box intersects this viewport — omitted means
    /// the whole page's scene (culling is opt-in per request, not a standing server decision).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub viewport: Option<RectDto>,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn every_overlay_primitive_variant_round_trips() {
        use groblens::manifest::{GrobId, ProbeMoment};

        let grob = GrobId {
            grob_type: "NoteHead".to_owned(),
            context_path: vec!["Voice".to_owned()],
            moment: ProbeMoment::zero(),
            ordinal: 0,
            piece: None,
        };
        let primitives = [
            OverlayPrimitive::ExtentBox {
                grob: grob.clone(),
                min: (0.0, 0.0),
                max: (1.0, 1.0),
            },
            OverlayPrimitive::ReferencePointMarker {
                grob: grob.clone(),
                at: (0.0, 0.0),
            },
            OverlayPrimitive::SkylineOutline {
                grob: grob.clone(),
                axis: Axis::Y,
                buildings: vec![(0.0, 1.0, 2.0)],
            },
            OverlayPrimitive::AnchorPoint {
                grob: grob.clone(),
                at: (0.0, 0.0),
            },
            OverlayPrimitive::ParentRelationLine {
                grob: grob.clone(),
                axis: Axis::X,
                from: (0.0, 0.0),
                to: (1.0, 1.0),
            },
        ];
        for primitive in &primitives {
            let dto = OverlayPrimitiveDto::from(primitive);
            let json = serde_json::to_value(&dto).unwrap();
            let back: OverlayPrimitiveDto = serde_json::from_value(json).unwrap();
            assert_eq!(back, dto);
        }
    }
}
