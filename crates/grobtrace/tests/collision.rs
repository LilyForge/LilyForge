// SPDX-License-Identifier: MIT OR Apache-2.0

//! Real-LilyPond-gated: [`grobtrace::collision::collisions`] against real instrumented builds of
//! the `fixtures/collisions/` corpus. `docs/CONVENTIONS.md` §6 via `lilyfixtures::require_lilypond`.
//!
//! These fixtures exercise real collision-adjacent engraving (articulations, dynamics, overlapping
//! note columns, slurs crossing beams, text scripts, ties across ledger lines). `extent_x`/
//! `extent_y` are real for many grob types today (`docs/GROBLENS-PROBE.md` §4.1), and absolute
//! position is now real too, for any grob this build's own rendered SVG output correlates in
//! (`groblens::model::GrobTree::apply_svg_positions`, §4.2/§6.1/§6.2) — the build here uses
//! [`BuildProfile::default_svg`] specifically so that correlation has real SVG to read, mirroring
//! `crates/lilybridge/src/grob.rs::build_index`'s own artifact selection. `grobtrace::collision`'s
//! `candidate::candidates_for_page` only ever considers a grob with a real, correlated position, so
//! these tests assert the pipeline runs end to end against real manifests with no panic, at least
//! one grob resolves real (non-placeholder) extent, and every finding — when one is found — rests
//! on real geometry throughout (no finding may claim a fabricated shared-origin position).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;

use groblens::geometry::StaffSize;
use groblens::inject::ProbeRegistry;
use groblens::manifest::{GrobRecord, ManifestReader};
use groblens::model::GrobTree;
use groblens::svg::SvgIndex;
use grobtrace::analysis::AnalysisInput;
use grobtrace::collision::{self, CollisionOptions};
use lilybuild::artifact::ArtifactKind;
use lilybuild::outcome::BuildStatus;
use lilybuild::request::{BuildProfile, BuildRequest};
use lilybuild::Builder;
use lilycore::cancel::CancellationToken;
use lilycore::vfs::VfsPath;
use lilyproject::include::CompilationUnit;
use lilyproject::model::ProjectFileId;
use lilytool::Toolchain;

fn request(
    toolchain: &Toolchain,
    entry_path: VfsPath,
    output_dir: VfsPath,
    working_dir: VfsPath,
) -> BuildRequest {
    let entry = ProjectFileId::from_raw(0);
    let mut paths = BTreeMap::new();
    paths.insert(entry, entry_path);
    BuildRequest {
        unit: CompilationUnit {
            entry,
            files: vec![entry],
            system_includes: Vec::new(),
            unresolved: Vec::new(),
        },
        paths,
        profile: BuildProfile::default_svg(),
        toolchain: toolchain.clone(),
        working_dir,
        output_dir,
        include_paths: Vec::new(),
        timeout: None,
        approval: lilybuild::trust::Approval::for_level(lilybuild::trust::TrustLevel::Trusted),
    }
}

async fn build_and_analyse(fixture: &std::path::Path) {
    let Some(toolchain) = lilyfixtures::require_lilypond() else {
        return;
    };

    let dir = tempfile::tempdir().expect("a temporary directory");
    let entry_path =
        VfsPath::new(camino::Utf8Path::from_path(fixture).expect("a UTF-8 fixture path"))
            .expect("an absolute fixture path");
    let root =
        VfsPath::new(camino::Utf8Path::from_path(dir.path()).expect("a UTF-8 temporary path"))
            .expect("an absolute path");
    let output_dir = root.join("out").expect("a joinable output dir");
    let base = request(&toolchain, entry_path, output_dir.clone(), root);

    let instrumented = groblens::inject::instrumented_request(base, &ProbeRegistry::committed())
        .expect("attaching the probe");
    let extra_env = groblens::inject::manifest_environment(&instrumented)
        .map(|(k, v)| vec![(k.to_owned(), v)])
        .unwrap_or_default();

    let outcome = Builder::new()
        .with_extra_env(extra_env)
        .run(&instrumented, &CancellationToken::new())
        .await
        .expect("the build runs");
    assert!(
        matches!(
            outcome.status,
            BuildStatus::Succeeded | BuildStatus::SucceededWithWarnings
        ),
        "{:?}",
        outcome.status
    );

    let manifest_artifact = outcome
        .artifacts
        .iter()
        .find(|artifact| artifact.kind == ArtifactKind::Manifest)
        .expect("the instrumented build produced a manifest artifact");
    let file = std::fs::File::open(manifest_artifact.path.as_std_path())
        .expect("the manifest was written");
    let (header, reader) = ManifestReader::new(file).expect("a well-formed manifest header");
    let records: Vec<GrobRecord> = reader.records().filter_map(Result::ok).collect();
    assert!(
        !records.is_empty(),
        "the fixture produced at least one grob"
    );

    let staff_size = StaffSize::from_header_value(header.staff_space_points);
    let mut tree = GrobTree::from_manifest(&records, staff_size);

    assert!(
        tree.nodes()
            .any(|n| !n.extent_x.is_empty() || !n.extent_y.is_empty()),
        "at least one real grob type (NoteHead, LyricText, Stem's own X-extent, ...) should have \
         resolved a non-placeholder extent — docs/GROBLENS-PROBE.md §4.1's non-forcing read"
    );

    let svg_paths: Vec<VfsPath> = outcome
        .artifacts
        .iter()
        .filter(|artifact| {
            matches!(artifact.kind, ArtifactKind::Score | ArtifactKind::Page(_))
                && artifact.format == "svg"
        })
        .map(|artifact| artifact.path.clone())
        .collect();
    assert!(
        !svg_paths.is_empty(),
        "BuildProfile::default_svg() should have produced at least one SVG artifact"
    );
    let svg_index = SvgIndex::build(&svg_paths).expect("the real SVG output parses");
    tree.apply_svg_pages(&svg_index);
    tree.apply_svg_positions(&svg_index);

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

    // Real run against real data: never panics, never times out, and every finding rests on a
    // real, SVG-correlated position for both participants (see the module documentation) — the
    // only remaining gap a finding can honestly report is "grob-extent", when a participant's
    // extent was still an unresolved placeholder.
    let findings = collision::collisions(&input, &CollisionOptions::default())
        .expect("collision analysis runs without error against a real manifest");
    for finding in &findings {
        assert!(
            finding.evidence.iter().any(|e| matches!(
                e,
                grobtrace::provenance::chain::EvidenceRef::Geometry { .. }
            )),
            "a real finding always cites the geometry it rests on"
        );
    }
}

/// `CARGO_MANIFEST_DIR` is `<workspace>/crates/grobtrace`, so the corpus is two levels up — resolved
/// at compile time so this does not depend on whether the test is run from the workspace root
/// (`cargo test`) or the package directory (`cargo test -p grobtrace`), exactly the reasoning
/// `lilyfixtures::corpus::Corpus::load`'s own documentation already gives for the same pattern.
fn fixture(relative: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/collisions")
        .join(relative)
}

#[tokio::test]
async fn note_column_overlap_analyses_cleanly() {
    build_and_analyse(&fixture("note-column-overlap.ly")).await;
}

#[tokio::test]
async fn articulation_on_notehead_analyses_cleanly() {
    build_and_analyse(&fixture("articulation-on-notehead.ly")).await;
}

#[tokio::test]
async fn slur_through_beam_analyses_cleanly() {
    build_and_analyse(&fixture("slur-through-beam.ly")).await;
}
