// SPDX-License-Identifier: MIT OR Apache-2.0

//! Benchmarks for `crates/lilyparse/README.md`'s *Performance* table: raw lexing throughput per
//! corpus category, `parse` end to end, round-trip reconstruction in isolation from parsing, and
//! the recovery-overhead ratio (a fixture with one deliberate error, versus the same fixture fixed)
//! measured directly rather than estimated. Recorded, not gated: CI's performance budgets are the
//! workspace's.

use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion};
use lilycore::text::Text;
use lilyfixtures::Corpus;
use lilyparse::lexer::Lexer;
use lilyparse::parse;
use std::hint::black_box;

fn lex_all(text: &Text) -> usize {
    let mut lexer = Lexer::new(text);
    let mut count = 0usize;
    while lexer.next_token().is_some() {
        count += 1;
    }
    count
}

fn bench_lexing_by_category(c: &mut Criterion) {
    let Ok(corpus) = Corpus::load() else {
        return;
    };
    let mut group = c.benchmark_group("lex_by_category");
    for fixture in corpus.all() {
        let Ok(source) = fixture.text() else { continue };
        let Ok(text) = Text::from_str(&source) else {
            continue;
        };
        group.bench_with_input(
            BenchmarkId::from_parameter(fixture.id()),
            &text,
            |b, text| {
                b.iter(|| black_box(lex_all(text)));
            },
        );
    }
    group.finish();
}

fn bench_parse(c: &mut Criterion) {
    let Ok(corpus) = Corpus::load() else {
        return;
    };
    let mut group = c.benchmark_group("parse");
    for fixture in corpus.all() {
        let Ok(source) = fixture.text() else { continue };
        let Ok(text) = Text::from_str(&source) else {
            continue;
        };
        group.bench_with_input(
            BenchmarkId::from_parameter(fixture.id()),
            &text,
            |b, text| {
                b.iter(|| black_box(parse(text)));
            },
        );
    }
    group.finish();
}

fn bench_round_trip_reconstruction(c: &mut Criterion) {
    let Ok(corpus) = Corpus::load() else {
        return;
    };
    let mut group = c.benchmark_group("round_trip_reconstruction");
    for fixture in corpus.all() {
        let Ok(source) = fixture.text() else { continue };
        let Ok(text) = Text::from_str(&source) else {
            continue;
        };
        let result = parse(&text);
        let root = result.syntax();
        group.bench_with_input(
            BenchmarkId::from_parameter(fixture.id()),
            &root,
            |b, root| {
                b.iter(|| black_box(root.text()));
            },
        );
    }
    group.finish();
}

/// The *Performance* table's recovery-overhead ratio: the toplevel cascading-recovery fixture
/// (one deliberate unclosed brace, one recorded diagnostic) against the same source with the
/// missing `}` added back — otherwise byte-for-byte identical, so the difference measured is
/// recovery's own cost, not a different fixture's shape.
fn bench_recovery_overhead(c: &mut Criterion) {
    let broken = "\\version \"2.24.0\"\n\\score { { c4 d e f }\n\\score { { g4 a b c } }\n";
    let fixed = "\\version \"2.24.0\"\n\\score { { c4 d e f } }\n\\score { { g4 a b c } }\n";
    let mut group = c.benchmark_group("recovery_overhead");
    for (label, source) in [("broken", broken), ("fixed", fixed)] {
        let Ok(text) = Text::from_str(source) else {
            continue;
        };
        group.bench_with_input(BenchmarkId::from_parameter(label), &text, |b, text| {
            b.iter(|| black_box(parse(text)));
        });
    }
    group.finish();
}

criterion_group!(
    benches,
    bench_lexing_by_category,
    bench_parse,
    bench_round_trip_reconstruction,
    bench_recovery_overhead
);
criterion_main!(benches);
