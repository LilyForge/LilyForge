// SPDX-License-Identifier: MIT OR Apache-2.0

//! Benchmarks for the grob model's performance targets: `GrobTree::from_manifest`,
//! `SpatialIndex::build`, `hit_test`, and `absolute_position` over varying parent-chain depths.
//!
//! # The corpus
//!
//! A deterministically generated, 100-page-scale synthetic manifest (`synthetic_manifest`) rather
//! than a real 100-page LilyPond score: constructing and committing one would carry the same cost
//! `crates/lilycore/benches/core.rs`'s own module documentation already argues against for its
//! megabyte text corpus — a large generated artifact nobody reads and nobody can regenerate
//! identically. Each page holds a fixed number of `PaperColumn -> NoteColumn -> {NoteHead, Stem}`
//! chains — the real three-level shape a `NoteHead`'s own parent chain has, measured directly in
//! `docs/GROBLENS-PROBE.md` §9.2 — so `from_manifest`'s obj-id resolution and `SpatialIndex`'s
//! bounding-box construction both exercise the real code paths, not a degenerate flat list.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use groblens::geometry::StaffSize;
use groblens::manifest::{GrobId, GrobRecord, ProbeMoment, PropertyValue, Rational, RawGeometry};
use groblens::model::GrobTree;
use groblens::query::SpatialIndex;

const PAGES: u32 = 100;
const COLUMNS_PER_PAGE: u32 = 20;

fn id(grob_type: &str, ordinal: u32, moment: i64) -> GrobId {
    GrobId {
        grob_type: grob_type.to_owned(),
        context_path: vec!["Voice=one".to_owned(), "Staff".to_owned()],
        moment: ProbeMoment {
            main: Rational::from_integer(moment),
            grace: Rational::from_integer(0),
        },
        ordinal,
        piece: None,
    }
}

// A synthetic `GrobRecord` constructor mirroring every field this benchmark's fixtures need to
// vary; splitting it into a builder would only move the same eight values one call further away.
#[allow(clippy::too_many_arguments)]
fn record(
    grob_type: &str,
    ordinal: u32,
    moment: i64,
    page: u32,
    obj_id: u64,
    extent: (f64, f64),
    x_parent_obj_id: Option<u64>,
    y_parent_obj_id: Option<u64>,
) -> GrobRecord {
    GrobRecord {
        id: id(grob_type, ordinal, moment),
        interfaces: vec!["grob-interface".to_owned()],
        cause_context: None,
        page,
        system: Some(0),
        geometry: RawGeometry {
            x_extent: Some(extent),
            y_extent: Some(extent),
            x_offset: 0.0,
            y_offset: 0.0,
        },
        properties: Vec::<(String, PropertyValue)>::new(),
        obj_id,
        x_parent_obj_id,
        y_parent_obj_id,
    }
}

/// A `PAGES`-page-scale manifest: `PAGES * COLUMNS_PER_PAGE` `PaperColumn -> NoteColumn ->
/// {NoteHead, Stem}` chains, spread across pages and increasing moments.
fn synthetic_manifest() -> Vec<GrobRecord> {
    let mut records = Vec::with_capacity((PAGES * COLUMNS_PER_PAGE * 4) as usize);
    let mut next_obj_id = 0_u64;
    for page in 0..PAGES {
        for column in 0..COLUMNS_PER_PAGE {
            let moment = i64::from(column);
            let paper_column_id = next_obj_id;
            next_obj_id += 1;
            records.push(record(
                "PaperColumn",
                column,
                moment,
                page,
                paper_column_id,
                (0.0, 0.0),
                None,
                None,
            ));

            let note_column_id = next_obj_id;
            next_obj_id += 1;
            records.push(record(
                "NoteColumn",
                column,
                moment,
                page,
                note_column_id,
                (0.0, 0.0),
                Some(paper_column_id),
                Some(paper_column_id),
            ));

            let note_head_id = next_obj_id;
            next_obj_id += 1;
            records.push(record(
                "NoteHead",
                column,
                moment,
                page,
                note_head_id,
                (-0.5, 0.5),
                Some(note_column_id),
                Some(note_column_id),
            ));

            let stem_id = next_obj_id;
            next_obj_id += 1;
            records.push(record(
                "Stem",
                column,
                moment,
                page,
                stem_id,
                (-0.05, 0.05),
                Some(note_column_id),
                Some(note_column_id),
            ));
        }
    }
    records
}

/// A single chain of `depth` grobs, each the next's sole parent on both axes — isolates
/// `absolute_position`'s chain-walk cost from everything else `synthetic_manifest` also exercises.
fn chain_of_depth(depth: u32) -> (Vec<GrobRecord>, GrobId) {
    let mut records = Vec::with_capacity(depth as usize);
    let mut parent: Option<u64> = None;
    let mut leaf_id = id("NoteHead", 0, 0);
    for level in 0..depth {
        let obj_id = u64::from(level);
        let grob_type = if level == depth - 1 {
            "NoteHead"
        } else {
            "NoteColumn"
        };
        leaf_id = id(grob_type, level, 0);
        let mut r = record(grob_type, level, 0, 0, obj_id, (0.0, 0.0), parent, parent);
        r.id = leaf_id.clone();
        records.push(r);
        parent = Some(obj_id);
    }
    (records, leaf_id)
}

fn bench_from_manifest(c: &mut Criterion) {
    let records = synthetic_manifest();
    c.bench_function("GrobTree::from_manifest (100-page scale)", |b| {
        b.iter(|| {
            let tree = GrobTree::from_manifest(
                black_box(&records),
                StaffSize::from_points_per_staff_space(5.0),
            );
            black_box(tree);
        });
    });
}

fn bench_spatial_index_build(c: &mut Criterion) {
    let records = synthetic_manifest();
    let tree = GrobTree::from_manifest(&records, StaffSize::from_points_per_staff_space(5.0));
    c.bench_function("SpatialIndex::build (per page)", |b| {
        b.iter(|| {
            let index = SpatialIndex::build(black_box(&tree), black_box(0));
            black_box(index);
        });
    });
}

fn bench_hit_test(c: &mut Criterion) {
    let records = synthetic_manifest();
    let tree = GrobTree::from_manifest(&records, StaffSize::from_points_per_staff_space(5.0));
    let index = SpatialIndex::build(&tree, 0);
    c.bench_function("SpatialIndex::hit_test", |b| {
        b.iter(|| {
            let hits = index.hit_test(black_box((5.0, 0.0)), black_box(1.0));
            black_box(hits);
        });
    });
}

fn bench_absolute_position_by_depth(c: &mut Criterion) {
    let mut group = c.benchmark_group("GrobTree::absolute_position (chain depth)");
    for depth in [1_u32, 5, 10, 20, 50] {
        let (records, leaf) = chain_of_depth(depth);
        let tree = GrobTree::from_manifest(&records, StaffSize::from_points_per_staff_space(5.0));
        group.bench_with_input(format!("depth-{depth}"), &depth, |b, _| {
            b.iter(|| {
                let position = tree.absolute_position(black_box(&leaf));
                black_box(position);
            });
        });
    }
    group.finish();
}

criterion_group!(
    benches,
    bench_from_manifest,
    bench_spatial_index_build,
    bench_hit_test,
    bench_absolute_position_by_depth
);
criterion_main!(benches);
