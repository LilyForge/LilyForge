// SPDX-License-Identifier: MIT OR Apache-2.0

//! Point-and-click and artifact-fetch session state.
//!
//! # Why this crate re-derives its own [`SourceMap`], rather than reusing a build's own
//!
//! `lilybuild::cache::ArtifactStore::get`/`put` both return a
//! [`lilybuild::cache::CachedOutcome`] carrying a `source_map: SourceMap` field already, computed
//! once by `lilybuild` itself. Reusing it directly would be the obviously simpler design, and was
//! the first one considered — it does not work, for a concrete, verifiable reason:
//!
//! `crate::handlers::run_tracked_build` obtains a `CachedOutcome` by calling `Scheduler::request`,
//! which internally constructs its own, **throwaway** `Vfs` (`crates/lilybuild/src/scheduler.rs`'s
//! `dispatch`, `Vfs::new(...)` local to that function) to mint the `FileId`s every `Span` in that
//! `SourceMap` is expressed against, and drops it before `request` returns. Every `Span` inside
//! `cached.source_map` therefore names a `FileId` from a `Vfs` instance that no longer exists
//! anywhere in this process. A later `pointclick/at-source` query — built from a
//! `SourcePositionDto` naming a file URI and a line/column, with no `Vfs` of its own — cannot be
//! turned into a `Span` comparable against those stale `FileId`s at all: there is no `Vfs` left to
//! mint one against. Even setting that aside, `SourceMap`'s own fields (and `SvgRegion`'s) are
//! `pub(crate)` to `lilybuild` outside of the accessors `lilybuild::pointclick` exposes
//! (`SvgRegion::artifact_index`/`element_index`, `SourceMap::at_indices`) — this crate cannot reach
//! into `cached.source_map`'s entries directly, only call `.at`/ `.at_region`/`.at_indices` with a
//! `Span`/indices it already holds, which is exactly the problem above.
//!
//! The fix this module takes is the one `lilybuild::pointclick::SourceMap::build`'s own public
//! contract already supports: call it a **second** time, from here, against a `Vfs` this module
//! owns and retains for the life of the session (never the scheduler's throwaway one). This is not
//! a reimplementation of `SourceMap`'s logic — nothing here parses a `textedit:` URI or an SVG
//! `<a>` element; that is entirely `lilybuild::pointclick::textedit_hrefs`/`TexteditUri::parse`,
//! called through the same public `SourceMap::build` `lilybuild`'s own tests already exercise. It
//! is a second, deliberate *invocation* of tested code, chosen because `outcome.artifacts`' paths
//! are stable (they live in the content-addressed artifact store's directory, untouched until a
//! `gc` runs) and the original `.ly` project sources are still on disk — re-reading and re-parsing
//! a build's own SVG output a second time is cheap (a handful of files, already the same cost
//! `lilybuild` itself paid once) and, unlike trying to make the scheduler's `Vfs` outlive its own
//! function, actually correct. This follows this codebase's convention of naming a deliberate,
//! non-obvious shape and the reasoning behind it — see `crate::dto::build::BuildQueueStatusDto`'s
//! doc, `crate::handlers::prepare_build`'s doc, and `lilybuild::cache::ArtifactStore::get`'s own
//! doc for the same kind of note applied elsewhere.

use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex};

use lilybuild::artifact::Artifact;
use lilybuild::pointclick::{SourceMap, SvgRegion};
use lilybuild::request::BuildProfile;
use lilycore::span::{Span, TextRange};
use lilycore::text::{LineCol, PositionEncoding};
use lilycore::vfs::{CaseSensitivity, OsFileSystem, Vfs, VfsPath};
use lilytool::{Backend, LilyPondVersion};
use tokio::sync::Mutex;

use crate::dto::build::ArtifactHandleDto;
use crate::dto::diagnostic::PositionDto;
use crate::dto::pointclick::SourcePositionDto;

/// The settings file [`with_print_fonts`] writes into a build's output directory. A change to
/// [`PRINT_FONT_SETTINGS`] needs a new name (`BuildProfile::with_global_settings`).
const PRINT_FONT_SETTINGS_FILE_NAME: &str = "lilyforge-print-fonts.ly";

/// The text fonts `LilyPond` gives its PDF output, as defaults for the SVG output too. A score
/// that names its own fonts still overrides them.
const PRINT_FONT_SETTINGS: &str = r#"% Written by LilyForge: the preview engraves with the same default text fonts as the PDF.
\paper {
  property-defaults.fonts.serif = "LilyPond Serif"
  property-defaults.fonts.sans = "LilyPond Sans Serif"
  property-defaults.fonts.typewriter = "LilyPond Monospace"
}
"#;

/// `profile` engraving SVG pages with the fonts, and so the layout, of the PDF.
///
/// For its SVG backend `LilyPond` defaults the text families to `serif`, `sans` and `monospace`,
/// and measures them with whatever the system gives those names. Words then take other widths than
/// in the PDF, and lines and pages can break elsewhere, which a preview must not do.
///
/// Unchanged for another backend, for a release before 2.26 (which spells these settings
/// differently), and, with a warning, when the file cannot be written: a build is never refused for
/// want of it.
pub(crate) fn with_print_fonts(
    profile: BuildProfile,
    output_dir: &VfsPath,
    version: LilyPondVersion,
) -> BuildProfile {
    if profile.backend() != Some(&Backend::Svg) || version < LilyPondVersion::new(2, 26, 0) {
        return profile;
    }
    let directory = output_dir.as_std_path();
    let path = directory.join(PRINT_FONT_SETTINGS_FILE_NAME);
    let written = std::fs::create_dir_all(directory)
        .and_then(|()| std::fs::write(&path, PRINT_FONT_SETTINGS));
    match written {
        Ok(()) => profile.with_global_settings(&lilyplay::expressive::lilypond_path(&path)),
        Err(error) => {
            tracing::warn!(%error, "could not write the font defaults; the preview uses LilyPond's SVG fonts");
            profile
        }
    }
}

/// Point-and-click and artifact-fetch state for one running IDE session — one [`Vfs`] retained for
/// the session's lifetime (see the module doc for why it must outlive any single build), one
/// [`SourceMap`] per completed build that produced SVG output, and one handle-to-path table for
/// `build/fetch-artifact`, covering every format, not only SVG.
#[derive(Debug)]
pub(crate) struct PreviewState {
    /// Dedicated to this module: never `crate::handlers::LiveProject::vfs`, which serves the
    /// Project Explorer's own disk-facing index (D1) and has nothing to do with build output. A
    /// separate `Vfs` here is deliberate, not an oversight — see the module doc's "why this crate
    /// re-derives its own `SourceMap`" for the reasoning that makes a *dedicated*, long-lived
    /// instance the whole point.
    vfs: Mutex<Vfs>,
    /// One [`SourceMap`] per build id that has been indexed and not yet evicted (the Build
    /// Manager's `BUILD_HISTORY_LIMIT`, mirrored here by [`PreviewState::evict`]). `Arc` so a
    /// lookup can clone the handle out and release the lock before doing any `Vfs` work — the map
    /// itself is read far more often than it is written.
    by_build: StdMutex<HashMap<String, Arc<SourceMap>>>,
    /// [`ArtifactHandleDto::id`] -> real path, for `build/fetch-artifact`. Global and content-
    /// addressed, **not** scoped per build id: [`ArtifactHandleDto::from`]'s own doc already
    /// establishes that identical content across two builds yields the same handle id and the
    /// same artifact-store path, so there is exactly one path per handle regardless of how many
    /// builds produced (or reused, on a cache hit) that same content.
    artifact_paths: StdMutex<HashMap<String, VfsPath>>,
}

impl PreviewState {
    /// A fresh, empty state with its own dedicated `Vfs`.
    pub(crate) fn new() -> Self {
        Self {
            vfs: Mutex::new(Vfs::new(
                Arc::new(OsFileSystem),
                CaseSensitivity::default_for_platform(),
            )),
            by_build: StdMutex::new(HashMap::new()),
            artifact_paths: StdMutex::new(HashMap::new()),
        }
    }

    /// Discard every retained [`SourceMap`] and artifact handle: stale preview artifacts and
    /// point-and-click mappings are invalidated on a project switch. The dedicated `Vfs` itself is
    /// left in place — its entries are addressed by absolute path and cost nothing to keep, and a
    /// fresh build re-populates it exactly as [`PreviewState::index_build`] already does, so
    /// clearing it too would only add cost, not correctness.
    pub(crate) fn clear(&self) {
        self.by_build
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        self.artifact_paths
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }

    /// Index one completed build's artifacts: register every artifact's handle id -> path (any
    /// format, for `build/fetch-artifact`), then build this session's own [`SourceMap`] for
    /// `build_id` from the same `artifacts` slice `lilybuild` itself was given — see the module
    /// doc for why this is a second, deliberate call to `SourceMap::build`, not a reimplementation
    /// of it.
    ///
    /// `artifacts` is `outcome.artifacts` **unfiltered** — the full slice `lilybuild` confirmed
    /// for this build, in the same order `BuildOutcomeDto.artifacts` enumerates it — so that
    /// `SvgRegion::artifact_index`, which is a position within whatever slice `SourceMap::build`
    /// was given, agrees with `SvgRegionDto.artifact_index` the frontend computes by indexing into
    /// its own `BuildOutcomeDto.artifacts` array. Passing a pre-filtered, SVG-only slice here
    /// would silently break that agreement the moment a build produced a non-SVG artifact (a MIDI
    /// file, a log) interleaved with its pages.
    ///
    /// Called from `crate::handlers::run_tracked_build`'s own background task
    /// (`tokio::spawn`), never from a live request's dispatch path — the blocking file reads
    /// `SourceMap::build` performs (reading each SVG artifact from disk) therefore never stall a
    /// concurrent `pointclick/*` or `build/fetch-artifact` request, and are small and bounded (one
    /// score's worth of pages), matching this crate's own precedent elsewhere
    /// (`crate::handlers::apply_watch_batch`) for "small, bounded blocking work done directly in
    /// an async fn" rather than a dedicated `spawn_blocking`.
    pub(crate) async fn index_build(&self, build_id: String, artifacts: &[Artifact]) {
        {
            let mut paths = self
                .artifact_paths
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for artifact in artifacts {
                paths.insert(ArtifactHandleDto::from(artifact).id, artifact.path.clone());
            }
        }

        let mut vfs = self.vfs.lock().await;
        match SourceMap::build(artifacts, &mut vfs) {
            Ok(map) => {
                self.by_build
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .insert(build_id, Arc::new(map));
            }
            // `lilybuild::pointclick::SourceMap::build` only fails
            // (`PointClickError::Core`) if an artifact it was told exists cannot be opened at
            // all — an artifact confirmed moments ago by `lilybuild::artifact::confirm` going
            // missing before this second read. Degrading to "no point-and-click for this build"
            // rather than failing the whole build tracking follows this crate's own "failure is
            // data" policy (`crate::handlers`'s module doc): a preview panel showing pages with
            // no click correspondence is still far more useful than losing the build's outcome
            // entirely.
            Err(error) => {
                tracing::warn!(
                    build_id,
                    %error,
                    "could not build a point-and-click source map for this build; \
                     pointclick queries for it will return no results"
                );
            }
        }
    }

    /// Forget `build_id`'s [`SourceMap`] — called alongside
    /// `crate::handlers::BuildSessionState::history`'s own eviction, so this module's memory
    /// stays bounded by the same `BUILD_HISTORY_LIMIT` the Build Manager's history already is,
    /// rather than growing without bound across a long IDE session.
    ///
    /// Deliberately does **not** evict from [`PreviewState::artifact_paths`]: that table is
    /// content-addressed and global (see its own doc), and an artifact from an evicted build may
    /// be byte-identical to — and therefore share a handle id with — one still reachable from a
    /// newer build's history entry. Evicting it here on this build's turn would risk breaking a
    /// still-valid `build/fetch-artifact` request for the surviving build, for no benefit: unlike
    /// `by_build`'s `SourceMap`s, this table holds no per-build state, only paths, and its total
    /// size is bounded by how many distinct artifact contents this session has ever produced —
    /// small in practice, and never unbounded within one IDE process's own build cache.
    pub(crate) fn evict(&self, build_id: &str) {
        self.by_build
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(build_id);
    }

    /// The real path behind `handle`, for `build/fetch-artifact` and
    /// `crate::handlers::ShellState::read_artifact_bytes` (the Tauri custom-protocol handler's own
    /// entry point). `None` for a handle this session never indexed, or one whose build has since
    /// been evicted from the artifact store's own on-disk cache — `FetchArtifactParamsDto`'s
    /// caller (`crate::handlers::handle_fetch_artifact`) turns that into the documented "no longer
    /// available; rebuild to view it" response, never a panic.
    pub(crate) fn artifact_path(&self, handle: &str) -> Option<VfsPath> {
        self.artifact_paths
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(handle)
            .cloned()
    }

    /// `pointclick/at-source`: every rendered region whose source position is `position` — or, when
    /// `end` is given, every region within the half-open selection `[position, end)`, its own
    /// file's counterpart of [`lilybuild::pointclick::SourceMap::at_range`] — for `build_id`'s
    /// [`SourceMap`]. The cursor-to-highlight direction, extended to a real editor selection rather
    /// than only its collapsed, single-point case.
    ///
    /// An unindexed or evicted `build_id`, a `position.uri` that is not a valid `file://` URI, or
    /// a `position`/`end` past the end of the named file's *current* content (the file changed
    /// since the build that produced this `SourceMap` ran) all degrade to an empty result — never
    /// an error — matching `AtSourceResultDto`'s own doc. An unresolvable `end` specifically falls
    /// back to the plain point query at `position` alone, rather than discarding the whole
    /// request: the collapsed-cursor case this method already had to support unconditionally.
    pub(crate) async fn at_source(
        &self,
        build_id: &str,
        position: &SourcePositionDto,
        end: Option<&PositionDto>,
    ) -> Vec<SvgRegion> {
        let Some(map) = self.map_for(build_id) else {
            return Vec::new();
        };
        let Ok(path) = VfsPath::from_uri(&position.uri) else {
            return Vec::new();
        };
        // `TexteditUri::to_span` resolves symlinks before interning a `FileId` for every entry in
        // `map` (`lilybuild::pointclick`'s own doc on that method); an incoming editor cursor
        // position must be resolved the same way before minting *its* `FileId`, or the two would
        // silently never agree on a project whose root (or an included file) is reached through a
        // symlink — `Vfs::file_id` interns exactly the path it is given, with no symlink
        // resolution of its own. Falls back to the path as given if it cannot be resolved (a file
        // the editor has open that no longer exists on disk, for instance) — the same "match on
        // what the URI names" the module doc's failure-is-data policy elsewhere in this crate
        // already prefers over refusing the query outright.
        let path = lilycore::vfs::resolve_symlinks(&path).unwrap_or(path);

        let mut vfs = self.vfs.lock().await;
        let id = vfs.file_id(&path);
        let Ok(text) = vfs.contents(id) else {
            return Vec::new();
        };
        let index = text.line_index();
        let Some(start_offset) = index.line_col_to_offset(
            LineCol::new(position.position.line, position.position.character),
            PositionEncoding::Utf16,
        ) else {
            return Vec::new();
        };

        let point_query = || map.at(Span::empty(id, start_offset)).copied().collect();

        let Some(end) = end else {
            return point_query();
        };
        let Some(end_offset) = index.line_col_to_offset(
            LineCol::new(end.line, end.character),
            PositionEncoding::Utf16,
        ) else {
            return point_query();
        };
        // A selection's anchor can be on either side of its active end (dragging right-to-left);
        // `TextRange::new` itself requires `start <= end`, so the two are sorted here rather than
        // asking the caller to have already normalised them.
        let (lo, hi) = if start_offset <= end_offset {
            (start_offset, end_offset)
        } else {
            (end_offset, start_offset)
        };
        let Ok(range) = TextRange::new(lo, hi) else {
            return Vec::new();
        };

        map.at_range(id, range).copied().collect()
    }

    /// `pointclick/at-region`: the source position that produced `(artifact_index, element_index)`
    /// within `build_id`'s [`SourceMap`], if it has one — the click-to-source direction.
    ///
    /// Resolves the byte offset back to a UTF-16 line/character by reading the file fresh from
    /// disk, mirroring `crate::dto::diagnostic::resolve_range`'s own approach exactly (rather than
    /// reusing `self.vfs`'s own `contents`, which would work identically here since neither path
    /// ever carries an overlay — the fresh-disk-read form is kept because it is what this crate's
    /// one other line/column-resolution site already does, and matching it means a reader who has
    /// seen one has effectively seen both).
    pub(crate) async fn at_region(
        &self,
        build_id: &str,
        artifact_index: usize,
        element_index: usize,
    ) -> Option<SourcePositionDto> {
        let map = self.map_for(build_id)?;
        let span = map.at_indices(artifact_index, element_index)?;

        let path = {
            let vfs = self.vfs.lock().await;
            vfs.path(span.file)?.clone()
        };
        let bytes = std::fs::read(path.as_std_path()).ok()?;
        let text = lilycore::text::Text::from_bytes(&bytes, path.as_utf8_path()).ok()?;
        let position = text
            .line_index()
            .offset_to_line_col(span.range.start(), PositionEncoding::Utf16)?;

        Some(SourcePositionDto {
            uri: path.to_uri(),
            position: PositionDto {
                line: position.line,
                character: position.col,
            },
        })
    }

    fn map_for(&self, build_id: &str) -> Option<Arc<SourceMap>> {
        self.by_build
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(build_id)
            .cloned()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use lilybuild::artifact::ArtifactKind;

    use super::*;

    fn fingerprint() -> lilytool::BinaryFingerprint {
        let filesystem = lilycore::vfs::MemoryFileSystem::new();
        let path = VfsPath::new("/tmp/fake-binary").unwrap();
        filesystem.insert_str(path.clone(), "binary");
        lilytool::BinaryFingerprint::of(&filesystem, &path).unwrap()
    }

    fn write_score_and_svg(dir: &std::path::Path) -> (VfsPath, VfsPath, String) {
        let score_path = dir.join("score.ly");
        std::fs::write(&score_path, "{ c4 d4 }\n").unwrap();
        let svg_path = dir.join("score.svg");
        let href = format!(
            "textedit://{}:1:2:3",
            VfsPath::new(camino::Utf8Path::from_path(&score_path).unwrap())
                .unwrap()
                .as_str()
        );
        std::fs::write(
            &svg_path,
            format!(r#"<svg><a xlink:href="{href}"><g/></a></svg>"#),
        )
        .unwrap();
        (
            VfsPath::new(camino::Utf8Path::from_path(&score_path).unwrap()).unwrap(),
            VfsPath::new(camino::Utf8Path::from_path(&svg_path).unwrap()).unwrap(),
            href,
        )
    }

    #[tokio::test]
    async fn a_build_with_no_svg_indexes_only_its_artifact_paths() {
        let dir = tempfile::tempdir().unwrap();
        let log_vfs_path =
            VfsPath::new(camino::Utf8Path::from_path(&dir.path().join("score.log")).unwrap())
                .unwrap();
        std::fs::write(log_vfs_path.as_std_path(), "log").unwrap();
        let artifact = Artifact {
            path: log_vfs_path.clone(),
            kind: ArtifactKind::Log,
            format: "log".to_owned(),
            size: 3,
            modified: None,
            toolchain_fingerprint: fingerprint(),
        };
        let handle = ArtifactHandleDto::from(&artifact).id;

        let state = PreviewState::new();
        state.index_build("build-1".to_owned(), &[artifact]).await;

        assert_eq!(state.artifact_path(&handle), Some(log_vfs_path));
        // No SVG in this build: neither direction resolves anything, but that is an ordinary
        // empty/`None` result, never a panic.
        assert!(state
            .at_source(
                "build-1",
                &SourcePositionDto {
                    uri: "file:///nowhere.ly".to_owned(),
                    position: PositionDto {
                        line: 0,
                        character: 0
                    },
                },
                None,
            )
            .await
            .is_empty());
        assert!(state.at_region("build-1", 0, 0).await.is_none());
    }

    #[test]
    fn only_a_2_26_svg_build_gets_the_pdf_fonts() {
        let dir = tempfile::tempdir().unwrap();
        let output = VfsPath::new(camino::Utf8Path::from_path(dir.path()).unwrap()).unwrap();
        let current = LilyPondVersion::new(2, 26, 0);

        let svg = with_print_fonts(BuildProfile::default_svg(), &output, current);
        assert_ne!(svg, BuildProfile::default_svg());
        // The probe and the performer own the `include-settings` option; this leaves it free.
        assert!(svg.option("include-settings").is_none());
        let written =
            std::fs::read_to_string(dir.path().join(PRINT_FONT_SETTINGS_FILE_NAME)).unwrap();
        assert_eq!(written, PRINT_FONT_SETTINGS);

        let print = with_print_fonts(BuildProfile::print(), &output, current);
        assert_eq!(print, BuildProfile::print());
        let older = LilyPondVersion::new(2, 24, 4);
        let old = with_print_fonts(BuildProfile::default_svg(), &output, older);
        assert_eq!(old, BuildProfile::default_svg());
    }

    #[tokio::test]
    async fn click_to_source_and_source_to_click_agree_end_to_end() {
        let dir = tempfile::tempdir().unwrap();
        let (score_path, svg_path, _href) = write_score_and_svg(dir.path());
        let artifact = Artifact {
            path: svg_path,
            kind: ArtifactKind::Score,
            format: "svg".to_owned(),
            size: 0,
            modified: None,
            toolchain_fingerprint: fingerprint(),
        };

        let state = PreviewState::new();
        state.index_build("build-1".to_owned(), &[artifact]).await;

        // Click -> source (`pointclick/at-region`): region (0, 0) is the only anchor in the only
        // artifact.
        let position = state
            .at_region("build-1", 0, 0)
            .await
            .expect("the one indexed anchor must resolve to a position");
        // Compared against `score_path` resolved through symlinks, exactly as
        // `TexteditUri::to_span` resolves it before interning a `FileId` — not against
        // `score_path` itself, which on a platform where the temp directory is reached through a
        // symlink (`/var` -> `/private/var` on macOS) would not be byte-identical to the resolved
        // path even though both name the same real file.
        let resolved_score_path =
            lilycore::vfs::resolve_symlinks(&score_path).unwrap_or(score_path);
        assert_eq!(position.uri, resolved_score_path.to_uri());
        // `char0 = 2` in the synthetic href above, and this file's one line has no multi-byte
        // characters, so the UTF-16 character offset is the same number.
        assert_eq!(position.position.line, 0);
        assert_eq!(position.position.character, 2);

        // Source -> highlight (`pointclick/at-source`): the exact position `at-region` returned
        // resolves back to exactly one region, the same one.
        let regions = state.at_source("build-1", &position, None).await;
        assert_eq!(regions.len(), 1);
        assert_eq!(regions[0].artifact_index(), 0);
        assert_eq!(regions[0].element_index(), 0);
    }

    #[tokio::test]
    async fn at_source_with_an_end_position_resolves_every_region_in_the_selection() {
        let dir = tempfile::tempdir().unwrap();
        let score_path = dir.path().join("score.ly");
        std::fs::write(&score_path, "{ c4 d4 }\n").unwrap();
        let vfs_score_path =
            VfsPath::new(camino::Utf8Path::from_path(&score_path).unwrap()).unwrap();
        // `c` at char 2, `d` at char 5 — a real LilyPond build would attribute both the same way
        // `write_score_and_svg` already demonstrates for one note; two anchors here, by hand, is
        // what a selection spanning both needs to exercise `at_range`.
        let href_c = format!("textedit://{}:1:2:3", vfs_score_path.as_str());
        let href_d = format!("textedit://{}:1:5:6", vfs_score_path.as_str());
        let svg_path = dir.path().join("score.svg");
        std::fs::write(
            &svg_path,
            format!(
                r#"<svg><a xlink:href="{href_c}"><g/></a><a xlink:href="{href_d}"><g/></a></svg>"#
            ),
        )
        .unwrap();
        let artifact = Artifact {
            path: VfsPath::new(camino::Utf8Path::from_path(&svg_path).unwrap()).unwrap(),
            kind: ArtifactKind::Score,
            format: "svg".to_owned(),
            size: 0,
            modified: None,
            toolchain_fingerprint: fingerprint(),
        };

        let state = PreviewState::new();
        state.index_build("build-1".to_owned(), &[artifact]).await;

        let resolved_score_path =
            lilycore::vfs::resolve_symlinks(&vfs_score_path).unwrap_or(vfs_score_path);
        let position = SourcePositionDto {
            uri: resolved_score_path.to_uri(),
            position: PositionDto {
                line: 0,
                character: 2,
            },
        };

        // `[2, 6)` covers both `c` (char 2) and `d` (char 5).
        let regions = state
            .at_source(
                "build-1",
                &position,
                Some(&PositionDto {
                    line: 0,
                    character: 6,
                }),
            )
            .await;
        assert_eq!(regions.len(), 2);

        // `[2, 5)` excludes `d`, which sits exactly at the (exclusive) end boundary.
        let regions = state
            .at_source(
                "build-1",
                &position,
                Some(&PositionDto {
                    line: 0,
                    character: 5,
                }),
            )
            .await;
        assert_eq!(regions.len(), 1);
        assert_eq!(regions[0].element_index(), 0);

        // A reversed selection (the caller's `position` is the drag's end, past `end`) is sorted
        // rather than treated as an empty/inverted range.
        let dragged_backwards = SourcePositionDto {
            uri: position.uri.clone(),
            position: PositionDto {
                line: 0,
                character: 6,
            },
        };
        let regions = state
            .at_source(
                "build-1",
                &dragged_backwards,
                Some(&PositionDto {
                    line: 0,
                    character: 2,
                }),
            )
            .await;
        assert_eq!(regions.len(), 2);

        // An unresolvable `end` (past the file's current content) degrades to the plain point
        // query at `position` alone, not to an empty result.
        let regions = state
            .at_source(
                "build-1",
                &position,
                Some(&PositionDto {
                    line: 99,
                    character: 0,
                }),
            )
            .await;
        assert_eq!(regions.len(), 1);
        assert_eq!(regions[0].element_index(), 0);
    }

    #[tokio::test]
    async fn an_evicted_build_degrades_to_empty_results_not_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let (_score_path, svg_path, _href) = write_score_and_svg(dir.path());
        let artifact = Artifact {
            path: svg_path,
            kind: ArtifactKind::Score,
            format: "svg".to_owned(),
            size: 0,
            modified: None,
            toolchain_fingerprint: fingerprint(),
        };

        let state = PreviewState::new();
        state.index_build("build-1".to_owned(), &[artifact]).await;
        state.evict("build-1");

        assert!(state.at_region("build-1", 0, 0).await.is_none());
        assert!(state
            .at_source(
                "build-1",
                &SourcePositionDto {
                    uri: "file:///scores/score.ly".to_owned(),
                    position: PositionDto {
                        line: 0,
                        character: 0
                    },
                },
                None,
            )
            .await
            .is_empty());
    }
}
