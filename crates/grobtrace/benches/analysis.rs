// SPDX-License-Identifier: MIT OR Apache-2.0

//! Benchmarks for the analysis performance targets: collision candidate generation plus exact
//! skyline penetration, geometric diff matching, and explanation rule evaluation. All three
//! synthetic, deterministic, and generator-visible — the same reasoning
//! `crates/grobtrace/benches/trace.rs`'s own module documentation gives.
//!
//! Real-process benchmarks (`grobtrace::scheme::eval` startup/timeout overhead, spacing-trace
//! collection overhead against a real LilyPond build) need a real toolchain and are left to the
//! gated integration tests (`crates/grobtrace/tests/scheme.rs`) rather than this pure-Rust harness,
//! the same distinction `docs/GROBTRACE.md` §7 already draws for `propose`'s own verification half.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use groblens::geometry::StaffSize;
use groblens::manifest::{GrobId, GrobRecord, ProbeMoment, PropertyValue, RawGeometry};
use groblens::model::GrobTree;

use grobtrace::analysis::AnalysisInput;
use grobtrace::collision::{self, CollisionOptions};
use grobtrace::diff::{self, DiffPolicy};
use grobtrace::explain::{self, ExplanationInput};

const PAGES: u32 = 4;
const COLUMNS_PER_PAGE: u32 = 40;
const GROBS_PER_COLUMN: u32 = 4;

fn id(grob_type: &str, ordinal: u32) -> GrobId {
    GrobId {
        grob_type: grob_type.to_owned(),
        context_path: vec!["Voice=one".to_owned(), "Staff".to_owned()],
        moment: ProbeMoment {
            main: groblens::manifest::Rational::from_integer(i64::from(ordinal)),
            grace: groblens::manifest::Rational::from_integer(0),
        },
        ordinal,
        piece: None,
    }
}

/// A `PAGES`-page synthetic score: each page has `COLUMNS_PER_PAGE` clusters of
/// `GROBS_PER_COLUMN` grobs, densely packed so real skyline candidates (some overlapping, most
/// not) are actually generated — mirrors `crates/groblens/benches/model.rs`'s own page/column
/// scale reasoning.
fn synthetic_records() -> Vec<GrobRecord> {
    let mut records = Vec::new();
    let mut obj_id = 0u64;
    let mut ordinal = 0u32;
    for page in 0..PAGES {
        for column in 0..COLUMNS_PER_PAGE {
            let base_x = f64::from(column) * 3.0;
            for grob_index in 0..GROBS_PER_COLUMN {
                let y = f64::from(grob_index) * 1.1;
                obj_id += 1;
                ordinal += 1;
                records.push(GrobRecord {
                    id: id("NoteHead", ordinal),
                    interfaces: Vec::new(),
                    cause_context: None,
                    page,
                    system: Some(page),
                    geometry: RawGeometry {
                        x_extent: Some((base_x, base_x + 1.5)),
                        y_extent: Some((y, y + 1.0)),
                        x_offset: 0.0,
                        y_offset: 0.0,
                    },
                    properties: Vec::<(String, PropertyValue)>::new(),
                    obj_id,
                    x_parent_obj_id: None,
                    y_parent_obj_id: None,
                });
            }
        }
    }
    records
}

fn synthetic_tree() -> GrobTree {
    GrobTree::from_manifest(
        &synthetic_records(),
        StaffSize::from_points_per_staff_space(5.0),
    )
}

fn synthetic_header() -> groblens::manifest::ManifestHeader {
    groblens::manifest::ManifestHeader {
        format_version: 1,
        lilypond_version: "2.26.0".to_owned(),
        probe_version: "1".to_owned(),
        generated_at: "2026-01-01T00:00:00Z".to_owned(),
        staff_space_points: Some(5.0),
    }
}

fn bench_collision_candidates_and_skyline(c: &mut Criterion) {
    let records = synthetic_records();
    let tree = synthetic_tree();
    let header = synthetic_header();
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

    c.bench_function("collision_candidates_and_skyline_4_pages", |b| {
        b.iter(|| {
            let found = collision::collisions(&input, &CollisionOptions::default()).unwrap();
            black_box(found.len());
        });
    });
}

fn bench_explanation_rules(c: &mut Criterion) {
    let records = synthetic_records();
    let tree = synthetic_tree();
    let header = synthetic_header();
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
    let findings = collision::collisions(&input, &CollisionOptions::default()).unwrap();

    c.bench_function("explanation_rules_over_synthetic_findings", |b| {
        b.iter(|| {
            let explanation_input = ExplanationInput {
                lilypond_version: "2.26.0".to_owned(),
                collisions: &findings,
                diff: None,
                provenance: &[],
            };
            let explanation = explain::explain(&explanation_input);
            black_box(explanation.claims.len());
        });
    });
}

fn bench_geometric_diff(c: &mut Criterion) {
    let before_records = synthetic_records();
    let mut after_records = before_records.clone();
    // A local edit: move every grob on the last page by a real, tolerance-exceeding amount, and
    // add one new grob — a realistic small diff over an otherwise identical large manifest.
    for record in &mut after_records {
        if record.page == PAGES - 1 {
            if let Some((neg, pos)) = record.geometry.x_extent {
                record.geometry.x_extent = Some((neg + 5.0, pos + 5.0));
            }
        }
    }
    let before_tree =
        GrobTree::from_manifest(&before_records, StaffSize::from_points_per_staff_space(5.0));
    let after_tree =
        GrobTree::from_manifest(&after_records, StaffSize::from_points_per_staff_space(5.0));
    let header = synthetic_header();

    let before_input = AnalysisInput {
        manifest_header: &header,
        records: &before_records,
        tree: &before_tree,
        svg: None,
        source_map: None,
        trace_header: None,
        trace_events: &[],
        correlation: None,
    };
    let after_input = AnalysisInput {
        manifest_header: &header,
        records: &after_records,
        tree: &after_tree,
        svg: None,
        source_map: None,
        trace_header: None,
        trace_events: &[],
        correlation: None,
    };

    c.bench_function("geometric_diff_4_pages", |b| {
        b.iter(|| {
            let result = diff::diff(&before_input, &after_input, &DiffPolicy::default()).unwrap();
            black_box(result.changes.len());
        });
    });
}

criterion_group!(
    benches,
    bench_collision_candidates_and_skyline,
    bench_explanation_rules,
    bench_geometric_diff
);
criterion_main!(benches);
