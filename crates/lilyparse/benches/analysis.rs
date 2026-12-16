// SPDX-License-Identifier: MIT OR Apache-2.0

//! Benchmarks for `crates/lilyparse/README.md`'s *Performance* table, the analysis targets: `Index`
//! construction and update, the full diagnostic-conversion pass, and `format`/`format_range`.

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use lilycore::id::FileId;
use lilycore::span::{TextRange, TextSize};
use lilycore::text::Text;
use lilyfixtures::Corpus;
use lilyparse::builtins::{BuiltinDb, BuiltinDbVersion};
use lilyparse::diagnostics::analyze_file;
use lilyparse::fmt::{format, format_range, FormatOptions};
use lilyparse::index::Index;
use lilyparse::parser::parse;

/// The corpus's largest fixture, by source length — the same choice every other benchmark in this
/// crate makes for a "largest realistic input" measurement. `None` if the corpus cannot be loaded
/// or is empty, in which case every benchmark using it is skipped rather than panicking.
fn largest_fixture() -> Option<Text> {
    let corpus = Corpus::load().ok()?;
    let mut largest: Option<String> = None;
    for fixture in corpus.all() {
        if let Ok(text) = fixture.text() {
            if largest
                .as_ref()
                .is_none_or(|current| current.len() < text.len())
            {
                largest = Some(text);
            }
        }
    }
    Text::from_str(&largest?).ok()
}

/// A typical, small fixture (`minimal/bare-note`) — see `examples/measure_analysis.rs`'s identical
/// choice and its own comment for why a 50-file compilation unit is built from a small fixture
/// rather than 50 copies of [`largest_fixture`].
fn typical_fixture() -> Option<Text> {
    let corpus = Corpus::load().ok()?;
    let source = corpus.get("minimal/bare-note")?.text().ok()?;
    Text::from_str(&source).ok()
}

fn bench_index(c: &mut Criterion) {
    let Some(text) = typical_fixture() else {
        return;
    };
    let files: Vec<(FileId, Text)> = (0..50)
        .map(|i| (FileId::from_raw(i), text.clone()))
        .collect();

    c.bench_function("index_build_50_typical_files", |b| {
        b.iter(|| {
            let roots: Vec<(FileId, _)> = files
                .iter()
                .map(|(id, text)| (*id, parse(text).syntax()))
                .collect();
            black_box(Index::build(&roots))
        });
    });
}

fn bench_diagnostics(c: &mut Criterion) {
    let Some(db) = BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)) else {
        return;
    };
    let Some(text) = largest_fixture() else {
        return;
    };
    let file = FileId::from_raw(0);
    let parsed = parse(&text);
    let index = Index::build(&[(file, parsed.syntax())]);

    c.bench_function("diagnostics_analyze_file_largest_fixture", |b| {
        b.iter(|| black_box(analyze_file(&text, file, db, db.version(), &index)));
    });
}

fn bench_format(c: &mut Criterion) {
    let Some(text) = largest_fixture() else {
        return;
    };
    let parsed = parse(&text);
    let options = FormatOptions::default();

    c.bench_function("format_largest_fixture", |b| {
        b.iter(|| black_box(format(&parsed, &options)));
    });

    let mid = text.len().to_usize() / 2;
    let Ok(mid) = u32::try_from(mid) else {
        return;
    };
    let range = TextRange::at(TextSize::new(mid), TextSize::new(1))
        .unwrap_or_else(|_| TextRange::empty(TextSize::ZERO));
    c.bench_function("format_range_typical_selection", |b| {
        b.iter(|| black_box(format_range(&parsed, range, &options)));
    });
}

criterion_group!(benches, bench_index, bench_diagnostics, bench_format);
criterion_main!(benches);
