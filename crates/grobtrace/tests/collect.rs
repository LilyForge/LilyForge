// SPDX-License-Identifier: MIT OR Apache-2.0

//! Real-LilyPond-gated: the full trace collection round trip — `trace::collect::prepare` against
//! a real [`lilybuild::Builder`] run, then [`grobtrace::trace::TraceReader`] over the artifact it
//! produced. `docs/CONVENTIONS.md` §6 via `lilyfixtures::require_lilypond`.
//!
//! `docs/CONVENTIONS.md` §10.2(1): a file under `tests/` is its own crate, so the test carve-out
//! is written as a crate-level attribute here.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;

use groblens::inject::ProbeRegistry;
use grobtrace::trace::{TraceCompleteness, TraceEventKind, TraceFilter, TraceLimits, TraceReader};
use lilybuild::request::{BuildProfile, BuildRequest};
use lilybuild::Builder;
use lilycore::cancel::CancellationToken;
use lilycore::vfs::VfsPath;
use lilyproject::include::CompilationUnit;
use lilyproject::model::ProjectFileId;
use lilytool::Toolchain;

fn write_score(dir: &std::path::Path, name: &str, contents: &str) -> VfsPath {
    let path = dir.join(name);
    std::fs::write(&path, contents).expect("can write the fixture score");
    VfsPath::new(camino::Utf8Path::from_path(&path).expect("a UTF-8 temporary path"))
        .expect("an absolute path")
}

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
        profile: BuildProfile::print(),
        toolchain: toolchain.clone(),
        working_dir,
        output_dir,
        include_paths: Vec::new(),
        timeout: None,
        approval: lilybuild::trust::Approval::for_level(lilybuild::trust::TrustLevel::Trusted),
    }
}

#[tokio::test]
async fn a_filtered_trace_collects_only_the_requested_grob_types() {
    let Some(toolchain) = lilyfixtures::require_lilypond() else {
        return;
    };

    let dir = tempfile::tempdir().expect("a temporary directory");
    let entry = write_score(
        dir.path(),
        "score.ly",
        "\\version \"2.26.0\"\n{ \\override NoteHead.color = #red c4\\p( d8 e f4)\\< g\\f }\n",
    );
    let root = VfsPath::new(camino::Utf8Path::from_path(dir.path()).unwrap()).unwrap();
    let output_dir = root.join("out").unwrap();
    let base = request(&toolchain, entry, output_dir, root);

    let filter = TraceFilter::everything()
        .with_grob_types(["NoteHead"])
        .with_event_kinds(["grob-created", "property-observed"])
        .observing("NoteHead", ["color"]);

    let (instrumented, plan) = grobtrace::trace::collect::prepare(
        base,
        &ProbeRegistry::committed(),
        &filter,
        TraceLimits::DEFAULT,
    )
    .expect("preparing trace collection");

    let outcome = Builder::new()
        .with_extra_env(plan.extra_env.clone())
        .run(&instrumented, &CancellationToken::new())
        .await
        .expect("the build runs");
    assert!(
        matches!(
            outcome.status,
            lilybuild::outcome::BuildStatus::Succeeded
                | lilybuild::outcome::BuildStatus::SucceededWithWarnings
        ),
        "the build should have succeeded: {:?}",
        outcome.status
    );

    let trace_file =
        std::fs::File::open(plan.trace_path.as_std_path()).expect("the trace artifact was written");
    let mut reader = TraceReader::new(trace_file).expect("a well-formed trace header");
    let events: Vec<_> = reader.records().filter_map(Result::ok).collect();

    assert!(
        !events.is_empty(),
        "at least one NoteHead event was collected"
    );
    for event in &events {
        let grob_type = match &event.kind {
            TraceEventKind::GrobCreated { grob_type }
            | TraceEventKind::PropertyObserved { grob_type, .. } => grob_type,
            other => panic!(
                "unexpected event kind in a grob-created/property-observed-only filter: {other:?}"
            ),
        };
        assert_eq!(
            grob_type, "NoteHead",
            "the filter excludes every other grob type"
        );
    }
    assert!(
        events
            .iter()
            .any(|e| matches!(&e.kind, TraceEventKind::PropertyObserved { property, .. } if property == "color")),
        "the requested property was observed"
    );

    let header = reader.into_header();
    assert_eq!(header.completeness, TraceCompleteness::Complete);
}
