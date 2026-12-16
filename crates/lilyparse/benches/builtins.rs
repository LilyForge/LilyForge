// SPDX-License-Identifier: MIT OR Apache-2.0

//! Benchmarks for `crates/lilyparse/README.md`'s *Performance* table: warm `BuiltinDb` query
//! throughput and a full semantic pass (context tree + override tracking) over the largest
//! `large/` corpus fixture. `BuiltinDb::for_version`'s first-call (deserialisation) cost is a
//! one-shot measurement, not a repeated benchmark — see the README for how it was taken and why a
//! `criterion` loop cannot isolate a `OnceLock`'s first fill from its every-later warm read.

use criterion::{criterion_group, criterion_main, Criterion};
use lilycore::text::Text;
use lilyfixtures::{Category, Corpus, FixtureFilter};
use lilyparse::builtins::{BuiltinDb, BuiltinDbVersion};
use lilyparse::parser::parse;
use lilyparse::semantic::{collect_override_sites, ContextTree};
use std::hint::black_box;

fn bench_query(c: &mut Criterion) {
    let Some(db) = BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)) else {
        return;
    };

    // Warm the `OnceLock` before measuring — this group is about query cost, not first-call cost.
    let _ = db.grob("NoteHead");

    c.bench_function("builtin_db_grob_query_warm", |b| {
        b.iter(|| black_box(db.grob("NoteHead")));
    });
    c.bench_function("builtin_db_grob_property_query_warm", |b| {
        b.iter(|| black_box(db.grob_property("color")));
    });
    c.bench_function("builtin_db_markup_command_query_warm", |b| {
        b.iter(|| black_box(db.markup_command("bold")));
    });
    c.bench_function("builtin_db_music_function_query_warm", |b| {
        b.iter(|| black_box(db.music_function("relative")));
    });
    c.bench_function("builtin_db_pitch_names_query_warm", |b| {
        b.iter(|| black_box(db.pitch_names("nederlands")));
    });
}

fn bench_full_semantic_pass(c: &mut Criterion) {
    let Ok(corpus) = Corpus::load() else {
        return;
    };
    let Some(large) = corpus
        .select(&FixtureFilter::new().with_category(Category::Large))
        .into_iter()
        .max_by_key(|fixture| fixture.text().map(|text| text.len()).unwrap_or(0))
    else {
        return;
    };
    let Ok(source) = large.text() else {
        return;
    };
    let Ok(text) = Text::from_str(&source) else {
        return;
    };
    let Some(db) = BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)) else {
        return;
    };

    c.bench_function("full_semantic_pass_largest_large_fixture", |b| {
        b.iter(|| {
            let parsed = parse(&text);
            let root = parsed.syntax();
            let tree = ContextTree::build(&root, db);
            let sites = collect_override_sites(&root, &tree);
            black_box((tree.nodes.len(), sites.len()))
        });
    });
}

criterion_group!(benches, bench_query, bench_full_semantic_pass);
criterion_main!(benches);
