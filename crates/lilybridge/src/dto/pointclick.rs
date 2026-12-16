// SPDX-License-Identifier: MIT OR Apache-2.0

//! The `pointclick` domain: a thin, honest projection of
//! [`lilybuild::pointclick::SourceMap::at`]/[`lilybuild::pointclick::SourceMap::at_region`] —
//! nothing here decides a correspondence, it only carries one across the wire.
//!
//! # Why not [`crate::dto::diagnostic::LocationDto`]
//!
//! `diagnostic`'s `LocationDto` is a *range* — a `RangeDto` with a `start` and an `end` — because
//! `lilycore::diagnostic::Diagnostic` spans real source ranges. Every
//! [`lilybuild::pointclick::SourceMapEntry`] is different: its `span` is always a **zero-width
//! point** (`lilybuild::pointclick::TexteditUri::to_span`'s own `Span::empty`, never a range),
//! because LilyPond's `textedit:` URI names one `LINE:CHAR` position, not a start and an end.
//! Reusing `LocationDto` here and asking every caller to remember "start always equals end for
//! this one domain" is exactly the kind of implicit convention `docs/CONVENTIONS.md` warns
//! against; [`SourcePositionDto`] states the real shape instead.
//!
//! # Why [`SvgRegionDto`] is index-based, not `{ artifact, element_id }`
//!
//! Not `SvgRegionDto { artifact: String, element_id: String }`: this projects the identification
//! mechanism `lilybuild` actually has, and does not invent a new one. That mechanism,
//! [`lilybuild::pointclick::SvgRegion`], identifies a region by two plain indices — which artifact
//! in the build's own artifact list, and which `textedit:` anchor within that SVG's document order
//! — not by any string id, because LilyPond's SVG output never assigns point-and-click anchors an
//! id of their own. Projecting that faithfully means [`SvgRegionDto`] is index-based too. This also
//! happens to be more convenient for the frontend, which already holds `BuildOutcomeDto.artifacts`
//! (from the Build Manager's history) in the same order `artifact_index` refers to, and can count
//! anchors in its own inlined copy of the SVG to get `element_index` — but convenience is a side
//! effect here, not the reason; the reason is that this is what `SourceMap::build` actually
//! computed.
//!
//! # Why `build: String` exists
//!
//! `lilybridge` retains one [`lilybuild::pointclick::SourceMap`] per completed build
//! (`crate::preview::PreviewState`), not one single global map — a session with two open preview
//! panels showing two different past builds must be able to ask each of them independently, and
//! `cached.source_map` itself is not reusable here at all (see `crate::preview`'s own module doc
//! for why: its `Vfs`-minted `FileId`s do not survive past the scheduler's own dispatch). `build`
//! is [`crate::dto::build::BuildHistoryEntryDto::id`], which the frontend already has from
//! `build/queue`'s response or a `build/queue-changed` event — no new id-minting request is
//! needed to supply it.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::dto::diagnostic::PositionDto;

/// A source position crossing the wire: a file URI and a zero-based UTF-16 line/character.
///
/// Distinct from [`crate::dto::diagnostic::LocationDto`] (a range) for the reason given in this
/// module's own doc: every [`lilybuild::pointclick::SourceMap`] entry is a zero-width point, never
/// a range, and this type says so directly rather than asking a caller to infer it from
/// `start == end`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SourcePositionDto {
    /// The file, as a `file://` URI ([`lilycore::vfs::VfsPath::to_uri`]) — the included file the
    /// note actually came from, not necessarily the build's entry point (point-and-click works
    /// through includes), and never the internal `FileId`, which means nothing outside the `Vfs`
    /// that issued it.
    pub uri: String,
    /// Where in that file.
    pub position: PositionDto,
}

/// Mirrors [`lilybuild::pointclick::SvgRegion`] — see this module's own doc for why this is
/// index-based (artifact position within the build's own `BuildOutcomeDto.artifacts`, element
/// position within that SVG's `<a xlink:href="textedit:…">` elements in document order), never an
/// opaque id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SvgRegionDto {
    /// [`lilybuild::pointclick::SvgRegion::artifact_index`] — the same position
    /// `BuildOutcomeDto.artifacts` enumerates that artifact at, for this same build.
    pub artifact_index: u32,
    /// [`lilybuild::pointclick::SvgRegion::element_index`] — the anchor's position among every
    /// `textedit:` anchor in that artifact's SVG, in document order.
    pub element_index: u32,
}

/// Parameters for `pointclick/at-source`: "which rendered regions correspond to this source
/// position (or selection)?" — the cursor-to-highlight direction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct AtSourceParamsDto {
    /// Which build's [`lilybuild::pointclick::SourceMap`] to query — see this module's own doc for
    /// why a build id is needed at all.
    pub build: String,
    /// The cursor's current position, or a selection's start.
    pub position: SourcePositionDto,
    /// A selection's end, in the same file `position.uri` names — when present, every region
    /// whose recorded source position falls anywhere within `[position.position, end)` is
    /// returned, not only the ones exactly at `position` itself
    /// ([`lilybuild::pointclick::SourceMap::at_range`]). `None` (the collapsed-cursor case, and
    /// the only shape this request had before selection support) preserves the original
    /// exact-point query ([`lilybuild::pointclick::SourceMap::at`]) exactly — half-open-range
    /// semantics do not apply to a bare point, which is why this is a whole extra field rather
    /// than a `position == end` convention a caller would have to remember to construct.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub end: Option<PositionDto>,
}

/// `pointclick/at-source`'s response.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct AtSourceResultDto {
    /// Every rendered region whose recorded source position is `position` (or, when `end` was
    /// given, falls within `[position, end)`) — one-to-many even for a bare point
    /// (`lilybuild::pointclick::SourceMap::at`'s own doc: a chord's notes, a spanner's broken
    /// pieces). Empty, never an error, when `build` names a build this session no longer has
    /// indexed (evicted from history) or when nothing in range was attributed a region — both
    /// are ordinary, expected outcomes (this crate's "failure is data" policy,
    /// `crate::handlers`'s own module doc).
    pub regions: Vec<SvgRegionDto>,
}

/// Parameters for `pointclick/at-region`: "which source position produced this rendered region?" —
/// the click-to-source direction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct AtRegionParamsDto {
    /// Which build's [`lilybuild::pointclick::SourceMap`] to query.
    pub build: String,
    /// The clicked region, identified the way `preview/pointclick`'s `onPageClick` computed it — by
    /// counting the clicked anchor's position among its inlined SVG's own `textedit:` anchors,
    /// never by reading what the anchor's `href` says (this module's own doc).
    pub region: SvgRegionDto,
}

/// `pointclick/at-region`'s response.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct AtRegionResultDto {
    /// The source position, if this build's map has one for `region` — `None` for a click on
    /// something `lilybuild` never attributed a source position to (an automatic bar line, a
    /// default clef; see `lilybuild::pointclick`'s own module doc, "what an unattributed grob looks
    /// like in practice") or a `build` this session no longer has indexed. Both are the ordinary,
    /// expected `None`, never an error.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub position: Option<SourcePositionDto>,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn a_source_position_is_never_confused_with_a_range() {
        let dto = SourcePositionDto {
            uri: "file:///scores/score.ly".to_owned(),
            position: PositionDto {
                line: 2,
                character: 19,
            },
        };
        let json = serde_json::to_value(&dto).unwrap();
        // A point has one `position`, never a `range`/`start`/`end` pair — pinning the wire shape
        // so a future change does not silently widen this back toward `LocationDto`'s shape.
        assert!(json.get("range").is_none());
        assert!(json.get("start").is_none());
        assert_eq!(json["position"]["line"], 2);
    }

    #[test]
    fn an_svg_region_round_trips_its_two_indices() {
        let region = SvgRegionDto {
            artifact_index: 3,
            element_index: 12,
        };
        let json = serde_json::to_value(region).unwrap();
        let back: SvgRegionDto = serde_json::from_value(json).unwrap();
        assert_eq!(back, region);
    }

    #[test]
    fn at_source_result_defaults_to_no_regions_not_an_error() {
        let dto = AtSourceResultDto::default();
        assert!(dto.regions.is_empty());
    }

    #[test]
    fn at_region_result_omits_position_when_absent() {
        let dto = AtRegionResultDto::default();
        let json = serde_json::to_value(&dto).unwrap();
        assert!(json.get("position").is_none());
    }
}
