// SPDX-License-Identifier: MIT OR Apache-2.0

//! The `grob` domain: a projection of `groblens::model`/`groblens::manifest`/`groblens::query` —
//! the Grob Inspector's own wire shape.
//!
//! Every type here mirrors a real `groblens` type field-for-field; none decides anything
//! (`crate::dto`'s own module doc). [`GrobDetailDto`] keeps `x_parent`/`y_parent` as two separate
//! optional fields rather than one — collapsing dual X/Y parentage into a single "parent" is the
//! exact mistake `docs/GLOSSARY.md`'s `reference point` entry calls "lying."

use groblens::manifest::{GrobId, ProbeMoment, PropertyValue};
use groblens::model::{Classified, GrobNode};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::dto::geometry::RectDto;

/// A 2D coordinate, in the same SVG-user-unit space `groblens::overlay::OverlayPrimitive` already
/// resolved its own coordinates to. **Never a bare `(f64, f64)` tuple**: `cargo xtask gen-ts`'s
/// TypeScript generator (`json-schema-to-typescript`) cannot resolve a Rust tuple's JSON-Schema
/// shape (`prefixItems`) and silently degrades every element to `unknown` — verified directly, not
/// a hypothetical. A named `x`/`y` struct sidesteps the generator limitation entirely and is more
/// self-documenting on the wire than a positional pair besides.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PointDto {
    /// The X coordinate.
    pub x: f64,
    /// The Y coordinate.
    pub y: f64,
}

impl From<(f64, f64)> for PointDto {
    fn from((x, y): (f64, f64)) -> Self {
        Self { x, y }
    }
}

impl From<PointDto> for (f64, f64) {
    fn from(point: PointDto) -> Self {
        (point.x, point.y)
    }
}

/// A one-axis extent — `(negative, positive)` staff-space offsets from a grob's own reference
/// point, mirroring [`groblens::geometry::Extent`]'s own field names exactly. Never a bare tuple —
/// see [`PointDto`]'s own doc for why.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ExtentDto {
    /// The extent toward the negative direction (left, or down) from the reference point.
    pub negative: f64,
    /// The extent toward the positive direction (right, or up) from the reference point.
    pub positive: f64,
}

/// Mirrors [`groblens::manifest::format::Rational`] (`num_rational::Ratio<i64>`) — a fraction
/// crossing the wire as its own two integers, never a floating-point approximation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct RationalDto {
    /// The numerator.
    pub numer: i64,
    /// The denominator.
    pub denom: i64,
}

impl From<num_rational::Ratio<i64>> for RationalDto {
    fn from(value: num_rational::Ratio<i64>) -> Self {
        Self {
            numer: *value.numer(),
            denom: *value.denom(),
        }
    }
}

/// Mirrors [`ProbeMoment`]: real musical time, plus the grace-note offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ProbeMomentDto {
    /// [`ProbeMoment::main`].
    pub main: RationalDto,
    /// [`ProbeMoment::grace`].
    pub grace: RationalDto,
}

impl From<&ProbeMoment> for ProbeMomentDto {
    fn from(moment: &ProbeMoment) -> Self {
        Self {
            main: moment.main.into(),
            grace: moment.grace.into(),
        }
    }
}

/// Mirrors [`GrobId`] exactly — every field the probe uses to identify a grob, never the
/// `TYPE|CONTEXT|MOMENT|ORDINAL|PIECE` handle string `apps/lilyforge-cli`'s own `grob` subcommand
/// prints for a shell (that string form is a CLI-only convenience; the wire form keeps every field
/// distinct so the frontend never has to parse it back apart).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct GrobIdDto {
    /// [`GrobId::grob_type`].
    pub grob_type: String,
    /// [`GrobId::context_path`].
    pub context_path: Vec<String>,
    /// [`GrobId::moment`].
    pub moment: ProbeMomentDto,
    /// [`GrobId::ordinal`].
    pub ordinal: u32,
    /// [`GrobId::piece`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub piece: Option<u32>,
}

impl From<&GrobId> for GrobIdDto {
    fn from(id: &GrobId) -> Self {
        Self {
            grob_type: id.grob_type.clone(),
            context_path: id.context_path.clone(),
            moment: ProbeMomentDto::from(&id.moment),
            ordinal: id.ordinal,
            piece: id.piece,
        }
    }
}

/// The inverse of [`RationalDto`]'s `From` — needed wherever a request DTO (`grob/query`'s
/// `moment` filter, `trace`'s `EditIntentDto::Range`) crosses back into a real
/// [`num_rational::Ratio`].
#[must_use]
pub fn to_rational(dto: RationalDto) -> num_rational::Ratio<i64> {
    num_rational::Ratio::new_raw(dto.numer, dto.denom)
}

/// The inverse of [`ProbeMomentDto`]'s `From`.
#[must_use]
pub fn to_probe_moment(dto: &ProbeMomentDto) -> ProbeMoment {
    ProbeMoment {
        main: to_rational(dto.main),
        grace: to_rational(dto.grace),
    }
}

/// The inverse of [`GrobIdDto`]'s `From` — a request DTO naming a grob (`grob/inspect`,
/// `trace/propose`'s target) becomes a real [`GrobId`] this way, once, at the boundary; nothing
/// downstream ever reconstructs one from a string handle.
#[must_use]
pub fn to_grob_id(dto: &GrobIdDto) -> GrobId {
    GrobId {
        grob_type: dto.grob_type.clone(),
        context_path: dto.context_path.clone(),
        moment: to_probe_moment(&dto.moment),
        ordinal: dto.ordinal,
        piece: dto.piece,
    }
}

/// Mirrors [`PropertyValue`] — one property value the probe observed, tagged by shape so a
/// consumer never has to guess which variant is present.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum PropertyValueDto {
    /// [`PropertyValue::Number`].
    Number {
        /// The value.
        value: f64,
    },
    /// [`PropertyValue::Symbol`].
    Symbol {
        /// The value.
        value: String,
    },
    /// [`PropertyValue::Bool`].
    Bool {
        /// The value.
        value: bool,
    },
    /// [`PropertyValue::Str`].
    Str {
        /// The value.
        value: String,
    },
    /// [`PropertyValue::Pair`] — `first`/`second` are formatted for display
    /// (`{value:?}`, matching `apps/lilyforge-cli/src/json.rs::ProvenanceValueResponse::Pair`'s
    /// own established precedent for the same value shape), not a recursive DTO: a `PropertyValue`
    /// is display-only data projected from a manifest record, never round-tripped back into a
    /// domain value, so there is no reason to pay a self-referential wire schema's cost for it
    /// (`json-schema-to-typescript` cannot generate one — verified directly, `cargo xtask gen-ts`
    /// stack-overflows on a `Box<Self>`-shaped variant here).
    Pair {
        /// The pair's car, formatted.
        first: String,
        /// The pair's cdr, formatted.
        second: String,
    },
    /// [`PropertyValue::Callback`].
    Callback {
        /// The callback's name, `"anonymous"` when the probe could not recover one.
        name: String,
    },
    /// [`PropertyValue::Unrepresentable`] — a real, observed value the probe cannot show, never
    /// confused with a property that was simply never set (which is absent from the wire
    /// altogether, not this variant).
    Unrepresentable,
}

impl From<&PropertyValue> for PropertyValueDto {
    fn from(value: &PropertyValue) -> Self {
        match value {
            PropertyValue::Number(n) => Self::Number { value: *n },
            PropertyValue::Symbol(s) => Self::Symbol { value: s.clone() },
            PropertyValue::Bool(b) => Self::Bool { value: *b },
            PropertyValue::Str(s) => Self::Str { value: s.clone() },
            PropertyValue::Pair(a, b) => Self::Pair {
                first: format!("{a:?}"),
                second: format!("{b:?}"),
            },
            PropertyValue::Callback(name) => Self::Callback { name: name.clone() },
            PropertyValue::Unrepresentable => Self::Unrepresentable,
        }
    }
}

/// Mirrors [`Classified`] exactly — three cases, never collapsed: a property is a builtin
/// default, an explicitly modified value, or driven by a callback (whose value this generation of
/// the probe does not evaluate — see [`Classified::Computed`]'s own documentation).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ClassifiedDto {
    /// [`Classified::Default`].
    Default,
    /// [`Classified::Modified`].
    Modified {
        /// The observed value.
        value: PropertyValueDto,
    },
    /// [`Classified::Computed`].
    Computed {
        /// The callback's name.
        callback_name: String,
    },
}

impl From<&Classified> for ClassifiedDto {
    fn from(classified: &Classified) -> Self {
        match classified {
            Classified::Default => Self::Default,
            Classified::Modified { value } => Self::Modified {
                value: PropertyValueDto::from(value),
            },
            Classified::Computed { callback_name } => Self::Computed {
                callback_name: callback_name.clone(),
            },
        }
    }
}

/// One property, name plus classification — [`groblens::model::PropertySnapshot`]'s
/// `values: Vec<(String, Classified)>` entries, named rather than left as a tuple on the wire.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PropertySnapshotEntryDto {
    /// The property's name.
    pub name: String,
    /// Its classification.
    pub classified: ClassifiedDto,
}

/// A grob's full property snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PropertySnapshotDto {
    /// The grob this snapshot belongs to.
    pub grob: GrobIdDto,
    /// Every property, in the order [`groblens::model::classify`] produced them.
    pub values: Vec<PropertySnapshotEntryDto>,
}

/// A summary row for the Grob Inspector's tree/list: type, interfaces, cause engraver, system/page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct GrobSummaryDto {
    /// This grob's identity.
    pub id: GrobIdDto,
    /// [`GrobNode::kind`] — the grob's type name.
    pub kind: String,
    /// [`GrobNode::interfaces`].
    pub interfaces: Vec<String>,
    /// [`GrobNode::cause_engraver`] — **not an engraver**, despite the field's name: the causing
    /// music event's name (`NoteEvent`, `SlurEvent`) or, when `cause` names a `Grob` rather than
    /// an event, that grob's type name (a `Stem`'s cause is its `NoteHead`). `None` for a grob
    /// LilyPond synthesised without a direct cause. `docs/GROBLENS-PROBE.md` §5 explains why the
    /// field is secondary to [`GrobIdDto::context_path`] and records the two probe-side defects
    /// that once left it empty for every event-caused grob. The name is kept as-is rather than
    /// corrected in place: it is part of the published bridge protocol.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub cause_engraver: Option<String>,
    /// [`GrobNode::system`] — a global, book-wide system ordinal, `None` when unresolved.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub system: Option<u32>,
    /// [`GrobNode::page`].
    pub page: u32,
}

/// The full detail view for one selected grob — its dual X/Y navigable tree data and its full
/// property snapshot, together.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct GrobDetailDto {
    /// The summary fields, repeated here so a caller holding only a [`GrobDetailDto`] never needs
    /// a second request to get them.
    pub summary: GrobSummaryDto,
    /// This grob's X-axis reference-point parent — see this module's own doc for why this is
    /// never merged with `y_parent`.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub x_parent: Option<GrobIdDto>,
    /// This grob's Y-axis reference-point parent.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub y_parent: Option<GrobIdDto>,
    /// Staff-space extent, X axis, relative to this grob's own reference point — never an
    /// absolute box; see `docs/GLOSSARY.md`'s `extent` entry.
    pub extent_x: ExtentDto,
    /// The same, Y axis.
    pub extent_y: ExtentDto,
    /// Every fragment sharing this grob's logical identity (a broken spanner's pieces) — a
    /// single-element list for a grob that was never broken.
    pub pieces: Vec<GrobIdDto>,
    /// The full property snapshot, when this manifest's records include one for this grob.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub properties: Option<PropertySnapshotDto>,
}

impl GrobDetailDto {
    /// Project `node` (plus its `pieces` and an optional `snapshot`) into a [`GrobDetailDto`] —
    /// the direct mirror `crate::dto`'s own module doc requires; nothing here classifies, ranks or
    /// recomputes anything `groblens` did not already decide.
    #[must_use]
    pub fn project(
        id: &GrobId,
        node: &GrobNode,
        pieces: &[&GrobNode],
        snapshot: Option<&groblens::model::PropertySnapshot>,
    ) -> Self {
        Self {
            summary: GrobSummaryDto {
                id: GrobIdDto::from(id),
                kind: node.kind.clone(),
                interfaces: node.interfaces.clone(),
                cause_engraver: node.cause_engraver.clone(),
                system: node.system,
                page: node.page,
            },
            x_parent: node.x_parent.as_ref().map(GrobIdDto::from),
            y_parent: node.y_parent.as_ref().map(GrobIdDto::from),
            extent_x: ExtentDto {
                negative: node.extent_x.negative,
                positive: node.extent_x.positive,
            },
            extent_y: ExtentDto {
                negative: node.extent_y.negative,
                positive: node.extent_y.positive,
            },
            pieces: pieces
                .iter()
                .map(|piece| GrobIdDto::from(&piece.id))
                .collect(),
            properties: snapshot.map(|snapshot| PropertySnapshotDto {
                grob: GrobIdDto::from(&snapshot.grob),
                values: snapshot
                    .values
                    .iter()
                    .map(|(name, classified)| PropertySnapshotEntryDto {
                        name: name.clone(),
                        classified: ClassifiedDto::from(classified),
                    })
                    .collect(),
            }),
        }
    }
}

/// `grob/hit-test`'s response — every [`GrobId`] at the queried point, ranked exactly as
/// [`groblens::query::SpatialIndex::hits`] returned them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct HitTestResultDto {
    /// The hits, nearest/most-relevant first.
    pub grobs: Vec<GrobIdDto>,
    /// Each hit's absolute bounding box, index-aligned with `grobs`, in the same SVG-user-unit
    /// space as the queried point — what the preview's hover highlight draws. A separate list
    /// rather than a field on each hit so the protocol stays backward compatible: `grobs` keeps
    /// its exact shape, and this one is optional (`crate::version`'s rule 1).
    #[serde(default)]
    pub boxes: Vec<RectDto>,
}

/// `grob/hit-test`'s parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct HitTestParamsDto {
    /// Which build's instrumented manifest to query.
    pub build: String,
    /// Which page — `groblens::query::SpatialIndex` is built per page.
    pub page: u32,
    /// The point, in the same SVG-user-unit coordinate space `groblens::overlay::OverlayPrimitive`
    /// already carries.
    pub point: PointDto,
    /// The hit-test radius, same units.
    pub radius: f64,
}

/// `grob/inspect`'s parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct GrobInspectParamsDto {
    /// Which build's instrumented manifest to query.
    pub build: String,
    /// The grob to inspect.
    pub id: GrobIdDto,
}

/// `grob/inspect`'s response — `None` when `id` names no grob in this build's manifest.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct GrobInspectResultDto {
    /// The detail, when found.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub detail: Option<GrobDetailDto>,
}

/// `grob/query`'s parameters — a thin pass-through to [`groblens::query::QueryFilter`] plus the
/// separate page/measure/moment query axes `groblens::query::temporal` exposes (confirmed:
/// `QueryFilter` itself carries no `page` field, so these stay distinct params rather than being
/// folded into one filter object).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct GrobQueryParamsDto {
    /// Which build's instrumented manifest to query.
    pub build: String,
    /// [`groblens::query::QueryFilter::kind`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub kind: Option<String>,
    /// [`groblens::query::QueryFilter::interface`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub interface: Option<String>,
    /// Keep only grobs on this page.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub page: Option<u32>,
    /// Keep only grobs in this 0-based measure ([`groblens::query::in_measure`]).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub measure: Option<u32>,
    /// Keep only grobs at this exact moment ([`groblens::query::at_moment`]).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub moment: Option<ProbeMomentDto>,
}

/// `grob/query`'s response.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct GrobQueryResultDto {
    /// Every grob matching the query, in [`GrobId`] order.
    pub grobs: Vec<GrobSummaryDto>,
}

/// `grob/source`'s parameters — jump to source: every grob detail view offers the same
/// jump-to-editor action point-and-click uses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct GrobSourceParamsDto {
    /// Which build's instrumented manifest to resolve against.
    pub build: String,
    /// The grob to locate.
    pub id: GrobIdDto,
}

/// `grob/source`'s response — reuses [`crate::dto::pointclick::SourcePositionDto`] rather than
/// inventing a second "a file URI plus a position" shape: this is the exact same kind of thing
/// `pointclick/at-region` already resolves, just keyed by grob identity instead of a clicked SVG
/// region. `None` for a grob with no source attachment of its own or nearby (`groblens::sourcemap::GrobSourceMap`'s
/// own doc: a grob LilyPond synthesised without a direct cause is simply never wrapped in a
/// `textedit:`-carrying element — no special case needed here either) — never an error.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct GrobSourceResultDto {
    /// Where, when known.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub position: Option<crate::dto::pointclick::SourcePositionDto>,
    /// The related grob `position` was borrowed from, when the requested one has no anchor of its
    /// own (`groblens::sourcemap::GrobSourceMap::nearest_to`).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub via: Option<GrobIdDto>,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn sample_id() -> GrobId {
        GrobId {
            grob_type: "NoteHead".to_owned(),
            context_path: vec!["Voice=one".to_owned(), "Staff".to_owned()],
            moment: ProbeMoment::zero(),
            ordinal: 0,
            piece: None,
        }
    }

    #[test]
    fn a_classified_default_serializes_with_no_value_field() {
        let dto = ClassifiedDto::Default;
        let json = serde_json::to_value(&dto).unwrap();
        assert_eq!(json["kind"], "default");
        assert!(json.get("value").is_none());
    }

    #[test]
    fn x_and_y_parent_are_never_merged() {
        let dto = GrobDetailDto {
            summary: GrobSummaryDto {
                id: GrobIdDto::from(&sample_id()),
                kind: "NoteHead".to_owned(),
                interfaces: vec![],
                cause_engraver: None,
                system: None,
                page: 0,
            },
            x_parent: Some(GrobIdDto::from(&sample_id())),
            y_parent: None,
            extent_x: ExtentDto {
                negative: 0.0,
                positive: 0.0,
            },
            extent_y: ExtentDto {
                negative: 0.0,
                positive: 0.0,
            },
            pieces: vec![],
            properties: None,
        };
        let json = serde_json::to_value(&dto).unwrap();
        assert!(json.get("x-parent").is_some());
        assert!(json.get("y-parent").is_none());
        assert!(json.get("parent").is_none());
    }

    #[test]
    fn piece_is_omitted_when_the_grob_was_never_broken() {
        let dto = GrobIdDto::from(&sample_id());
        let json = serde_json::to_value(&dto).unwrap();
        assert!(json.get("piece").is_none());
    }
}
