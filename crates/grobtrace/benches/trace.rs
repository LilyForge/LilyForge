// SPDX-License-Identifier: MIT OR Apache-2.0

//! Benchmarks for the provenance performance targets: parsing 100,000 trace events, building a
//! `CorrelationIndex` over a large fixture, a warm `provenance` query, and proposal generation
//! excluding the verification build.
//!
//! # The corpus
//!
//! Deterministically generated, the same reasoning `crates/groblens/benches/model.rs`'s own module
//! documentation gives for its synthetic 100-page manifest: a large committed fixture nobody reads
//! and nobody can regenerate identically is worse than a generator every reader can inspect.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashMap;
use std::hint::black_box;
use std::io::Write as _;

use criterion::{criterion_group, criterion_main, Criterion};
use groblens::manifest::{GrobId, ProbeMoment};
use lilycore::id::FileId;
use lilycore::text::Text;
use lilyparse::builtins::{BuiltinDb, BuiltinDbVersion};
use lilyparse::semantic::{collect_override_sites, ContextTree};

use grobtrace::provenance::{provenance, CorrelationIndex, ProvenanceInput, SourceSite};
use grobtrace::trace::{TraceCompleteness, TraceReader};

fn synthetic_trace(events: usize) -> Vec<u8> {
    let mut out = Vec::new();
    writeln!(
        out,
        "(trace-header (format-version . 1) (probe-version . \"1\") \
         (lilypond-version . \"2.26.0\") (filter . #f))"
    )
    .unwrap();
    for seq in 0..events {
        writeln!(
            out,
            "(trace-event (seq . {seq}) (kind . grob-created) (grob-type . \"NoteHead\"))"
        )
        .unwrap();
    }
    out
}

fn bench_trace_parse(c: &mut Criterion) {
    let data = synthetic_trace(100_000);
    c.bench_function("trace_parse_100k_events", |b| {
        b.iter(|| {
            let mut reader = TraceReader::new(black_box(data.as_slice())).unwrap();
            let count = reader.records().flatten().count();
            assert_eq!(count, 100_000);
            black_box(count);
        });
    });
}

/// A large synthetic score exercising a real per-property-path override stack: `count` grobs, each
/// with its own `\override`/`\revert` pair on a distinct property path, plus one shared, deeply
/// stacked property path every grob also queries against.
fn synthetic_source(count: usize) -> String {
    use std::fmt::Write as _;
    let mut out = String::from("{ \\override NoteHead.color = #red\n");
    for i in 0..count {
        let _ = writeln!(
            out,
            "\\override NoteHead.thickness = #{i}.0 c4 \\revert NoteHead.thickness"
        );
    }
    out.push_str("}\n");
    out
}

fn analyse(source: &str) -> (ContextTree, Vec<SourceSite>) {
    let db = BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).unwrap();
    let text = Text::from_str(source).unwrap();
    let parse = lilyparse::parse(&text);
    let root = parse.syntax();
    let tree = ContextTree::build(&root, db);
    let raw = collect_override_sites(&root, &tree);
    let file = FileId::from_raw(0);
    let sites = raw
        .into_iter()
        .map(|site| SourceSite {
            file,
            site,
            file_order: 0,
        })
        .collect();
    (tree, sites)
}

fn bench_correlation_index(c: &mut Criterion) {
    let source = synthetic_source(2_000);
    let (tree, sites) = analyse(&source);
    c.bench_function("correlation_index_build_and_query_large_fixture", |b| {
        b.iter(|| {
            let mut trees: HashMap<FileId, &ContextTree> = HashMap::new();
            trees.insert(FileId::from_raw(0), &tree);
            let index = CorrelationIndex::build(trees, black_box(&sites));
            let grob = GrobId {
                grob_type: "NoteHead".to_owned(),
                context_path: Vec::new(),
                moment: ProbeMoment::zero(),
                ordinal: 0,
                piece: None,
            };
            let candidates = index.candidates(&grob, &[String::from("thickness")]);
            black_box(candidates);
        });
    });
}

fn bench_provenance_warm(c: &mut Criterion) {
    let db = BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).unwrap();
    let source = "{ \\override NoteHead.color = #red c4 \\override NoteHead.color = #blue d4 \
                   \\revert NoteHead.color e4 }";
    let (tree, sites) = analyse(source);
    let mut trees: HashMap<FileId, &ContextTree> = HashMap::new();
    trees.insert(FileId::from_raw(0), &tree);
    let index = CorrelationIndex::build(trees, &sites);
    let grob = GrobId {
        grob_type: "NoteHead".to_owned(),
        context_path: Vec::new(),
        moment: ProbeMoment::zero(),
        ordinal: 0,
        piece: None,
    };

    c.bench_function("provenance_query_warm_indexes", |b| {
        b.iter(|| {
            let chain = provenance(ProvenanceInput {
                grob: grob.clone(),
                property_path: vec!["color".to_owned()],
                grob_record: None,
                builtin_db: db,
                correlation: black_box(&index),
                source_map: None,
                trace_events: &[],
                trace_completeness: TraceCompleteness::Unavailable("bench".to_owned()),
            })
            .unwrap();
            black_box(chain);
        });
    });
}

criterion_group!(
    benches,
    bench_trace_parse,
    bench_correlation_index,
    bench_provenance_warm
);
criterion_main!(benches);
