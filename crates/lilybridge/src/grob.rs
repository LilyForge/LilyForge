// SPDX-License-Identifier: MIT OR Apache-2.0

//! This session's own per-build grob/geometry index.
//!
//! # Why this holds no [`Vfs`](lilycore::vfs::Vfs) of its own, unlike `crate::preview::PreviewState`
//!
//! Point-and-click's [`lilybuild::pointclick::SourceMap`] only ever compares its own spans against
//! other spans this same session mints later, so `crate::preview::PreviewState` keeps one
//! dedicated, long-lived `Vfs` for its whole life. A provenance or override-proposal query is
//! different: `grobtrace::override_gen::propose`'s [`groblens::sourcemap::GrobSourceMap`] and its
//! [`lilyparse::semantic::ContextTree`]/`file: FileId` must agree on the very same `FileId` space,
//! and the context tree can only be built **fresh, per request**, against the source text as it
//! currently stands (which may have changed since the instrumented build ran). So this module
//! caches only what does not depend on any `Vfs` at all — the manifest-derived
//! [`groblens::model::GrobTree`], its per-page spatial/overlay indices, and the build's own SVG
//! artifact paths — and rebuilds the `GrobSourceMap` fresh, per request, over the same throwaway
//! `Vfs` the request's own static analysis already needs. This mirrors
//! `apps/lilyforge-cli/src/cmd/grob.rs`'s `build_static_analysis`/`find_sibling_source_map`
//! exactly, translated from "once per CLI invocation" to "once per bridge request."

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex as StdMutex};

use groblens::geometry::StaffSize;
use groblens::manifest::{GrobId, GrobRecord, ManifestReader};
use groblens::model::{DefaultGrobProperties, GrobTree};
use groblens::overlay::{build_primitives, Axis, OverlayPrimitive, OverlayScene};
use groblens::query::SpatialIndex;
use groblens::svg::SvgIndex;
use grobtrace::collision::skyline::ObjectProfile;
use grobtrace::collision::SweepAxis;
use lilybuild::artifact::{Artifact, ArtifactKind};
use lilycore::vfs::VfsPath;
use lilytool::LilyPondVersion;

/// The `Skylines`/`References` overlay layers `groblens::overlay::build_primitives` never
/// produces on its own — its own doc says so explicitly: "a caller with skyline or anchor data
/// from elsewhere constructs those variants directly." This is that caller.
///
/// Reuses `grobtrace::collision::skyline::ObjectProfile`, the exact-skyline machinery collision
/// detection already relies on, rather than a second skyline computation — the same "no second
/// geometry engine" boundary `grobtrace/src/collision/skyline.rs`'s own module doc states for
/// itself. Sweeps [`SweepAxis::Vertical`] — the common vertical-stacking case
/// (`SpacingPanel`/`CollisionsPanel`'s own default axis) — since the overlay has no per-primitive
/// axis toggle to pick the other one from.
///
/// # One continuous profile per system, not one fragment per grob
///
/// An earlier version of this function called `ObjectProfile::build` per grob and emitted that
/// grob's own tiny 1-2-building skyline as its own primitive — mathematically correct in isolation
/// (each fragment was that grob's real, correctly-signed box) but visually useless: the Geometry
/// Overlay's "Skylines" layer showed a scatter of disconnected segments, never the single
/// continuous boundary a page or system's own skyline actually is. This version instead unions
/// every logical grob's own profile on a page, grouped by [`groblens::model::GrobNode::system`]
/// (never merged *across* systems — two systems' sweep-axis ranges routinely overlap, and merging
/// them would blend two unrelated musical lines into one nonsensical shape), into one continuous
/// [`groblens::geometry::Skyline`] pair per system: `above` via [`groblens::geometry::Skyline::union`]
/// (the *greatest*-edge merge, correct for this crate's `above` convention — see that method's own
/// doc), `below` via [`groblens::geometry::Skyline::union_lower`] (the *least*-edge merge `below`'s
/// opposite convention needs — using `union` there would have silently shrunk the lower envelope
/// instead of extending it, the same kind of sign mistake the Y-axis convention
/// invites elsewhere). The same merged pair is then emitted once per
/// contributing grob id (identical `buildings`, cheap to clone) purely so
/// [`OverlayScene`]'s existing per-grob viewport culling — built around one [`GrobId`] per
/// primitive — still shows the system's skyline whenever any grob belonging to it is in view,
/// without this function or its caller needing a second, grob-independent spatial index of its
/// own.
///
/// Only ever considers a grob with a **real**, SVG-correlated position, exactly like
/// [`build_primitives`]'s own extent box — `ObjectProfile::build` internally falls back to
/// [`GrobTree::absolute_position_staff_space`]'s shared-origin placeholder for an uncorrelated
/// grob (collision detection's own documented, deliberate trade-off, `docs/GROBLENS-PROBE.md`
/// §4.2), which would anchor a skyline at that same misleading shared point — the same "honest
/// silence over a misleading shape" this crate already applies everywhere else.
fn build_skyline_primitives(tree: &GrobTree, page: u32) -> Vec<OverlayPrimitive> {
    let mut by_system: BTreeMap<Option<u32>, Vec<GrobId>> = BTreeMap::new();
    let mut seen: BTreeSet<GrobId> = BTreeSet::new();
    for node in tree.nodes() {
        if node.page != page || node.absolute_position.is_none() {
            continue;
        }
        let mut logical = node.id.clone();
        logical.piece = None;
        if seen.insert(logical.clone()) {
            by_system.entry(node.system).or_default().push(logical);
        }
    }

    let mut primitives = Vec::new();
    for ids in by_system.into_values() {
        let mut above = groblens::geometry::Skyline::empty();
        let mut below = groblens::geometry::Skyline::empty();
        let mut contributing: Vec<GrobId> = Vec::new();
        for id in &ids {
            let Some(profile) = ObjectProfile::build(tree, id, SweepAxis::Vertical) else {
                continue;
            };
            above = above.union(&profile.skylines.above);
            below = below.union_lower(&profile.skylines.below);
            contributing.push(id.clone());
        }
        if contributing.is_empty() {
            continue;
        }
        let above_buildings = above.to_buildings();
        let below_buildings = below.to_buildings();
        for id in contributing {
            // Both `above` and `below` are built from the same `SweepAxis::Vertical` profile —
            // both sweep along X, and both must therefore carry `Axis::X` here: `axis` on
            // `SkylineOutline` names the *sweep* axis a `(start, end, height)` building is
            // expressed along (the frontend's own `GeometryOverlayLayer.tsx` renders `Axis::X` as
            // a horizontal segment at constant `height`, `Axis::Y` as a vertical one), never which
            // side (above/below) a building belongs to — the two are independent, and an earlier
            // version of this function conflated them (`Axis::X` for `above`, `Axis::Y` for
            // `below`), which happened to render as a barely-visible artifact for a single grob's
            // own tiny 1-2-building skyline but became an obvious scatter of stray vertical ticks
            // once `below` grew into a real, many-building merged system profile.
            primitives.push(OverlayPrimitive::SkylineOutline {
                grob: id.clone(),
                axis: Axis::X,
                buildings: above_buildings.clone(),
            });
            primitives.push(OverlayPrimitive::SkylineOutline {
                grob: id,
                axis: Axis::X,
                buildings: below_buildings.clone(),
            });
        }
    }
    primitives
}

/// One page's spatial-hit-test and overlay-primitive indices — built once, eagerly, alongside the
/// rest of a build's grob index.
#[derive(Debug)]
pub(crate) struct PageIndex {
    pub(crate) spatial: SpatialIndex,
    pub(crate) scene: OverlayScene,
}

/// Everything this session indexed from one instrumented build's `Manifest` artifact — the `grob`/
/// `geometry` domains' entire backing state for that build.
#[derive(Debug)]
pub(crate) struct GrobBuildIndex {
    /// The manifest header's own `\version` string, e.g. `"2.26.0"` — kept as text (not a parsed
    /// [`LilyPondVersion`]): a provenance/propose request's own throwaway static analysis
    /// (`crate::handlers::build_static_analysis`) parses it fresh, per request, into the
    /// `BuiltinDb` it needs, the same way `apps/lilyforge-cli/src/cmd/grob.rs::build_static_analysis`
    /// does — nothing here pre-resolves a `BuiltinDb` of its own to cache.
    pub(crate) lilypond_version: String,
    /// The manifest's own header, kept in full: the collision/spacing/break/diff analyses all need
    /// a real `groblens::manifest::ManifestHeader` (staff size, probe version) to build an
    /// `grobtrace::analysis::AnalysisInput`, not merely its `lilypond_version` string.
    pub(crate) header: groblens::manifest::ManifestHeader,
    pub(crate) records: Vec<GrobRecord>,
    pub(crate) tree: GrobTree,
    pub(crate) defaults: DefaultGrobProperties,
    /// This build's own SVG artifacts, in [`crate::dto::build::BuildOutcomeDto::artifacts`] order
    /// — the input `groblens::svg::SvgIndex::build` (and, from it,
    /// `groblens::sourcemap::GrobSourceMap::build`) need, rebuilt fresh per provenance/propose
    /// request rather than cached (see this module's own doc for why).
    pub(crate) svg_paths: Vec<VfsPath>,
    pub(crate) pages: BTreeMap<u32, PageIndex>,
}

/// This session's own per-build grob/geometry index — one [`GrobBuildIndex`] per completed
/// instrumented build, mirroring `crate::preview::PreviewState`'s established shape (a bounded
/// `HashMap<String, Arc<_>>`, indexed eagerly in the same background task
/// (`crate::handlers::run_tracked_build`), evicted alongside the same build-history eviction).
#[derive(Debug, Default)]
pub(crate) struct GrobState {
    by_build: StdMutex<HashMap<String, Arc<GrobBuildIndex>>>,
}

impl GrobState {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Discard every retained index (stale state is invalidated on a project switch or close),
    /// mirroring `crate::preview::PreviewState::clear`.
    pub(crate) fn clear(&self) {
        self.by_build
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }

    /// Forget `build_id`'s index, alongside `crate::handlers::BuildSessionState::history`'s own
    /// eviction — mirrors `crate::preview::PreviewState::evict`.
    pub(crate) fn evict(&self, build_id: &str) {
        self.by_build
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(build_id);
    }

    /// `build_id`'s index, when this session has one — `None` for a build that never produced a
    /// `Manifest` artifact (an ordinary, non-instrumented build), one that did but whose manifest
    /// could not be parsed, or one this session no longer retains (evicted, or never indexed).
    pub(crate) fn index_for(&self, build_id: &str) -> Option<Arc<GrobBuildIndex>> {
        self.by_build
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(build_id)
            .cloned()
    }

    /// Index one completed build's `Manifest` artifact, when it produced one. A build with no
    /// `Manifest` artifact (the ordinary case — instrumentation is opt-in,
    /// `crate::dto::build::BuildRunParamsDto::instrumented`) is a documented no-op, never a
    /// warning:
    /// most builds are not instrumented, and that is the expected, common case, not a degraded
    /// one. A `Manifest` artifact that exists but fails to parse degrades the same way
    /// `crate::preview::PreviewState::index_build` degrades an unreadable SVG — logged, not
    /// panicked, leaving `index_for` return `None` for this build.
    ///
    /// Called from `crate::handlers::run_tracked_build`'s own background task, alongside (never
    /// instead of) `crate::preview::PreviewState::index_build` — see that call site's own comment
    /// for why indexing happens there rather than lazily on a request's own hot path.
    pub(crate) async fn index_build(&self, build_id: String, artifacts: &[Artifact]) {
        let Some(manifest_artifact) = artifacts
            .iter()
            .find(|artifact| artifact.kind == ArtifactKind::Manifest)
        else {
            return;
        };
        let manifest_path = manifest_artifact.path.clone();
        let svg_paths: Vec<VfsPath> = artifacts
            .iter()
            .filter(|artifact| {
                matches!(artifact.kind, ArtifactKind::Score | ArtifactKind::Page(_))
                    && artifact.format == "svg"
            })
            .map(|artifact| artifact.path.clone())
            .collect();

        let built = tokio::task::spawn_blocking(move || build_index(&manifest_path, svg_paths))
            .await
            .ok()
            .flatten();
        if let Some(index) = built {
            self.by_build
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(build_id, Arc::new(index));
        } else {
            tracing::warn!(
                build_id,
                "this build's grob manifest could not be read or parsed; grob/geometry/trace \
                 queries for it will report no instrumented data"
            );
        }
    }
}

/// `"2.26.0"` -> the [`LilyPondVersion`] [`groblens::model::DefaultGrobProperties::for_version`]
/// and [`BuiltinDb::for_version`] look up against — mirrors
/// `apps/lilyforge-cli/src/cmd/grob.rs::parse_lilypond_version`'s own tolerant parse (a version
/// this crate cannot parse degrades to no defaults/no builtin db, never a panic).
pub(crate) fn parse_lilypond_version(text: &str) -> Option<LilyPondVersion> {
    let mut parts = text.splitn(3, '.');
    let major: u16 = parts.next()?.parse().ok()?;
    let minor: u16 = parts.next()?.parse().ok()?;
    let patch: u16 = parts.next().unwrap_or("0").parse().unwrap_or(0);
    Some(LilyPondVersion {
        major,
        minor,
        patch,
    })
}

fn build_index(manifest_path: &VfsPath, svg_paths: Vec<VfsPath>) -> Option<GrobBuildIndex> {
    let file = std::fs::File::open(manifest_path.as_std_path()).ok()?;
    let (header, reader) = ManifestReader::new(file).ok()?;

    let mut records = Vec::new();
    for record in reader.records().flatten() {
        records.push(record);
    }

    let staff_size = StaffSize::from_header_value(header.staff_space_points);
    let mut tree = GrobTree::from_manifest(&records, staff_size);

    // `GrobRecord::page` is always `0` — the probe cannot know its eventual page (page-breaking
    // runs after the hook it fires from) — and `GrobNode::absolute_position` starts `None`, since
    // the probe's raw offset slot is unresolved for most grob types at the hook this crate reads
    // from (`docs/GROBLENS-PROBE.md` §4.2). `SvgIndex`, built from this build's own per-page SVG
    // output, is the authoritative source for both: correlating it in is what lets
    // `SpatialIndex`/`OverlayScene` below group by a real page instead of everything landing in
    // page `0`, and what lets every overlay primitive draw at the grob's own real, rendered
    // position instead of clustering at the origin. A build whose SVG output cannot be read or
    // parsed (should not happen for a build that produced a `Manifest` artifact at all, but
    // degraded honestly rather than assumed) leaves every node at the manifest's own always-`0`
    // page and always-`(0, 0)` position — the same behaviour this crate had before this
    // correlation step existed, never a panic.
    match SvgIndex::build(&svg_paths) {
        Ok(svg_index) => {
            tree.apply_svg_pages(&svg_index);
            tree.apply_svg_positions(&svg_index);
        }
        Err(error) => {
            tracing::warn!(
                %error,
                "could not build an SvgIndex for this build; grob page assignment and absolute \
                 position both stay at the manifest's own always-0 value"
            );
        }
    }

    let version = parse_lilypond_version(&header.lilypond_version);
    let defaults = version
        .and_then(DefaultGrobProperties::for_version)
        .cloned()
        .unwrap_or_else(DefaultGrobProperties::empty);

    let pages: BTreeSet<u32> = tree.nodes().map(|node| node.page).collect();
    let mut page_indices = BTreeMap::new();
    for page in pages {
        let spatial = SpatialIndex::build(&tree, page);
        let mut primitives: Vec<_> = tree
            .nodes()
            .filter(|node| node.page == page)
            .flat_map(|node| build_primitives(&tree, &node.id))
            .collect();
        primitives.extend(build_skyline_primitives(&tree, page));
        let scene = OverlayScene::build(&tree, page, primitives);
        page_indices.insert(page, PageIndex { spatial, scene });
    }

    Some(GrobBuildIndex {
        lilypond_version: header.lilypond_version.clone(),
        header,
        records,
        tree,
        defaults,
        svg_paths,
        pages: page_indices,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[tokio::test]
    async fn a_build_with_no_manifest_artifact_indexes_nothing() {
        let state = GrobState::new();
        state.index_build("build-1".to_owned(), &[]).await;
        assert!(state.index_for("build-1").is_none());
    }

    #[test]
    fn version_parsing_degrades_to_none_rather_than_panicking() {
        assert_eq!(parse_lilypond_version("not-a-version"), None);
        assert_eq!(
            parse_lilypond_version("2.26.0"),
            Some(LilyPondVersion {
                major: 2,
                minor: 26,
                patch: 0
            })
        );
    }
}
