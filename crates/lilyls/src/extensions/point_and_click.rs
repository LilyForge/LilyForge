// SPDX-License-Identifier: MIT OR Apache-2.0

//! `lilyforge/pointAndClick`: a thin, versioned wrapper over [`lilybuild::SourceMap`]'s existing
//! bidirectional query surface — never a reimplementation of it.
//!
//! # Why regions cross the wire as opaque handles, not [`lilybuild::SvgRegion`] itself
//!
//! `lilybuild::pointclick`'s own module documentation is explicit that [`lilybuild::SvgRegion`] is
//! "opaque to callers outside this crate, by design", with `pub(crate)` fields "solely so that
//! [`lilybuild::cache::ArtifactStore`] can persist and restore a [`lilybuild::SourceMap`]... without
//! this module growing a public serialisation API of its own." Deriving `Serialize` on it directly
//! would be exactly the public serialisation API that documentation says not to add. Instead, this
//! module keeps its own per-document table (in [`crate::server::LanguageServer::point_and_click_state`])
//! mapping small `u32` handles to the real, opaque `SvgRegion`s a query has actually produced —
//! `SvgRegion`'s public `Copy + Eq + Hash` impls are enough to key that table without ever reading
//! its private fields. A handle from a stale (pre-restart, or pre-rebuild) session simply resolves
//! to nothing, which is exactly the honest answer.

use std::sync::Mutex;

use rustc_hash::FxHashMap;

use crate::negotiate;
use crate::server::LanguageServer;

/// One document's retained source map plus the handle table built lazily against it — see this
/// module's own documentation for why the table exists at all.
#[derive(Debug)]
pub(crate) struct RetainedSourceMap {
    source_map: lilybuild::SourceMap,
    next_handle: u32,
    forward: FxHashMap<lilybuild::SvgRegion, u32>,
    backward: FxHashMap<u32, lilybuild::SvgRegion>,
}

/// Held behind a [`Mutex`], not a `RefCell`, because assigning a fresh handle is itself a small
/// mutation that `LanguageServer::point_and_click`'s `&self` (matching every other query method)
/// cannot express directly, and `apps/lilyls-server`'s bounded worker pool calls query methods from
/// more than one thread at once — exactly the precedent `semtok::TokenCache` already set for this
/// crate.
pub(crate) type SourceMapCache = Mutex<FxHashMap<lilycore::id::FileId, RetainedSourceMap>>;

impl RetainedSourceMap {
    fn new(source_map: lilybuild::SourceMap) -> Self {
        Self {
            source_map,
            next_handle: 0,
            forward: FxHashMap::default(),
            backward: FxHashMap::default(),
        }
    }

    fn handle_for(&mut self, region: lilybuild::SvgRegion) -> u32 {
        if let Some(&handle) = self.forward.get(&region) {
            return handle;
        }
        let handle = self.next_handle;
        self.next_handle += 1;
        self.forward.insert(region, handle);
        self.backward.insert(handle, region);
        handle
    }

    fn region_for(&self, handle: u32) -> Option<lilybuild::SvgRegion> {
        self.backward.get(&handle).copied()
    }
}

/// `lilyforge/pointAndClick`'s request parameters: either direction of the correspondence.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", tag = "direction")]
pub enum PointAndClickParams {
    /// Source position to rendered regions.
    #[serde(rename = "sourceToRegions")]
    SourceToRegions {
        /// The document the position is in.
        text_document: lsp_types::TextDocumentIdentifier,
        /// The position to resolve.
        position: lsp_types::Position,
    },
    /// A previously issued region handle back to its source position.
    #[serde(rename = "regionToSource")]
    RegionToSource {
        /// The document whose retained source map the handle was issued against.
        text_document: lsp_types::TextDocumentIdentifier,
        /// A handle previously returned in a [`PointAndClickResult::regions`] list.
        region: u32,
    },
}

/// `lilyforge/pointAndClick`'s response: [`crate::extensions::EXTENSIONS_VERSION`], plus whichever
/// side of the correspondence the request asked for. The side not asked for is always empty/`None`
/// — never fabricated to fill the other shape.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PointAndClickResult {
    /// The `lilyforge/*` wire version this response's shape follows.
    pub version: u32,
    /// For [`PointAndClickParams::SourceToRegions`]: the region handles the position maps to, in
    /// [`lilybuild::SourceMap::at`]'s own order. Empty if there is no retained source map for the
    /// document, or the position maps to nothing.
    pub regions: Vec<u32>,
    /// For [`PointAndClickParams::RegionToSource`]: the source location the handle resolves to, or
    /// `None` if the handle is unrecognised (a stale handle from before the retained source map
    /// was last replaced).
    pub location: Option<lsp_types::Location>,
}

impl LanguageServer {
    /// Records `source_map` as `uri`'s document's retained source map, from the same successful
    /// build's [`lilybuild::cache::CachedOutcome`] whose [`lilybuild::BuildOutcome`] half a caller
    /// also passes to [`LanguageServer::record_build_outcome`]. Replacing it invalidates every
    /// handle issued against the previous one — see this module's own documentation.
    pub fn record_source_map(&mut self, uri: &lsp_types::Uri, source_map: lilybuild::SourceMap) {
        let Ok(path) = negotiate::uri_to_vfs_path(uri) else {
            return;
        };
        let Some(file) = self.workspace.vfs().existing_file_id(&path) else {
            return;
        };
        self.point_and_click_state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(file, RetainedSourceMap::new(source_map));
    }

    /// `lilyforge/pointAndClick`: version `1`; regions or a location filled in according to which
    /// [`PointAndClickParams`] variant was asked for, both empty/`None` if there is no retained
    /// source map for the named document (no successful build yet, or a source-only session with
    /// no `apps/lilyls-server` driver behind it at all) — never an error, per the degradation
    /// contract every `lilyforge/*` method follows.
    #[must_use]
    #[allow(clippy::needless_pass_by_value)]
    pub fn point_and_click(&self, params: PointAndClickParams) -> PointAndClickResult {
        let empty = PointAndClickResult {
            version: super::EXTENSIONS_VERSION,
            ..PointAndClickResult::default()
        };
        match params {
            PointAndClickParams::SourceToRegions {
                text_document,
                position,
            } => self
                .regions_for_position(&text_document.uri, position)
                .unwrap_or(empty),
            PointAndClickParams::RegionToSource {
                text_document,
                region,
            } => self
                .location_for_region(&text_document.uri, region)
                .unwrap_or(empty),
        }
    }

    fn regions_for_position(
        &self,
        uri: &lsp_types::Uri,
        position: lsp_types::Position,
    ) -> Option<PointAndClickResult> {
        let encoding = self.position_encoding()?;
        let path = negotiate::uri_to_vfs_path(uri).ok()?;
        let file = self.workspace.vfs().existing_file_id(&path)?;
        let text = self.workspace.vfs().contents(file).ok()?;
        let offset = negotiate::lsp_position_to_offset(&text, position, encoding)?;

        // `SourceMap::at` matches an entry's span exactly, and every entry is a zero-width point
        // (`TexteditUri::to_span` builds `Span::empty`, never a range) at the *start* of whichever
        // construct LilyPond attributed a grob to — so the query must be the start offset of
        // whichever token sits under the cursor, not the cursor's own raw offset (which would miss
        // a click anywhere but the token's very first character) and not the token's full range
        // (which would never match a point-shaped entry at all).
        let token = lilycore::cancel::CancellationToken::new();
        let snapshot = self.host.snapshot();
        let parse = snapshot.parse(file, &token)?;
        let hovered = crate::cst::token_at_offset(&parse.syntax(), offset)?;
        let span = lilycore::span::Span::empty(file, hovered.text_range().start());

        let mut cache = self
            .point_and_click_state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let retained = cache.get_mut(&file)?;
        let regions: Vec<u32> = retained
            .source_map
            .at(span)
            .copied()
            .collect::<Vec<_>>()
            .into_iter()
            .map(|region| retained.handle_for(region))
            .collect();

        Some(PointAndClickResult {
            version: super::EXTENSIONS_VERSION,
            regions,
            location: None,
        })
    }

    fn location_for_region(
        &self,
        uri: &lsp_types::Uri,
        handle: u32,
    ) -> Option<PointAndClickResult> {
        let encoding = self.position_encoding()?;
        let path = negotiate::uri_to_vfs_path(uri).ok()?;
        let file = self.workspace.vfs().existing_file_id(&path)?;

        let cache = self
            .point_and_click_state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let retained = cache.get(&file)?;
        let region = retained.region_for(handle)?;
        let span = retained.source_map.at_region(&region)?;
        drop(cache);

        let location = crate::navigation::span_to_location(self, span, encoding)?;
        Some(PointAndClickResult {
            version: super::EXTENSIONS_VERSION,
            regions: Vec::new(),
            location: Some(location),
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use lilybuild::artifact::{Artifact, ArtifactKind};
    use lilycore::vfs::{MemoryFileSystem, Vfs, VfsPath};

    use super::*;
    use crate::server::ServerConfig;
    use crate::test_support;

    fn fingerprint() -> lilytool::BinaryFingerprint {
        let memfs = MemoryFileSystem::new();
        let bin = VfsPath::new("/opt/lily/bin/lilypond").unwrap();
        memfs.insert_str(bin.clone(), "binary");
        lilytool::BinaryFingerprint::of(&memfs, &bin).unwrap()
    }

    /// End to end through the real `lilybuild::SourceMap::build` (not a hand-rolled stand-in for
    /// it): a crafted SVG naming one `textedit:` link, resolved into a region handle from a source
    /// position, and back from that handle to the same source location.
    #[test]
    fn a_position_resolves_to_a_region_handle_and_back_to_its_source() {
        let (vfs, fs) = Vfs::in_memory();
        let path = VfsPath::new("/score.ly").unwrap();
        let content = "{ c4 d4 }\n";
        fs.insert_str(path.clone(), content);

        let mut server = LanguageServer::new(vfs, ServerConfig::default());
        server
            .initialize(test_support::fake_initialize_params())
            .unwrap();
        server.initialized();
        let uri = negotiate::vfs_path_to_uri(&path).unwrap();
        server.did_open(test_support::fake_did_open(uri.as_str(), content));

        let dir = tempfile::tempdir().unwrap();
        let svg_path = dir.path().join("score.svg");
        // Line 1 (1-based), char0 2: the `c` of `c4` in `"{ c4 d4 }\n"`.
        let href = "textedit:///score.ly:1:2:3";
        std::fs::write(
            &svg_path,
            format!(r#"<svg><a xlink:href="{href}"><g/></a></svg>"#),
        )
        .unwrap();

        let artifacts = vec![Artifact {
            path: VfsPath::new(camino::Utf8Path::from_path(&svg_path).unwrap()).unwrap(),
            kind: ArtifactKind::Page(1),
            format: "svg".to_owned(),
            size: 0,
            modified: None,
            toolchain_fingerprint: fingerprint(),
        }];

        let source_map = {
            let vfs_mut = server.workspace.vfs_mut();
            lilybuild::SourceMap::build(&artifacts, vfs_mut).expect("building the source map")
        };
        server.record_source_map(&uri, source_map);

        let result = server.point_and_click(PointAndClickParams::SourceToRegions {
            text_document: lsp_types::TextDocumentIdentifier { uri: uri.clone() },
            position: lsp_types::Position {
                line: 0,
                character: 2,
            },
        });
        assert_eq!(result.version, super::super::EXTENSIONS_VERSION);
        assert_eq!(
            result.regions.len(),
            1,
            "exactly one region maps to this position"
        );
        let handle = result.regions[0];

        let back = server.point_and_click(PointAndClickParams::RegionToSource {
            text_document: lsp_types::TextDocumentIdentifier { uri: uri.clone() },
            region: handle,
        });
        let location = back
            .location
            .expect("the handle resolves back to a location");
        assert_eq!(location.uri, uri);
        assert_eq!(
            location.range.start,
            lsp_types::Position {
                line: 0,
                character: 2
            }
        );
    }

    #[test]
    fn an_unrecognised_handle_resolves_to_nothing() {
        let (vfs, _fs) = Vfs::in_memory();
        let mut server = LanguageServer::new(vfs, ServerConfig::default());
        server
            .initialize(test_support::fake_initialize_params())
            .unwrap();
        server.initialized();

        let uri: lsp_types::Uri = "file:///score.ly".parse().unwrap();
        let result = server.point_and_click(PointAndClickParams::RegionToSource {
            text_document: lsp_types::TextDocumentIdentifier { uri },
            region: 999,
        });
        assert!(result.location.is_none());
    }
}
