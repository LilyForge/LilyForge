// SPDX-License-Identifier: MIT OR Apache-2.0

//! Benchmarks for the operations whose performance targets `crates/lilycore/README.md` records.
//!
//! They exist to **establish a baseline**, not to gate CI: the regression budgets CI does enforce
//! are the workspace's, stated in `docs/PERFORMANCE.md`. These numbers are what a later measurement
//! is compared against, and the machine they were taken on is recorded beside them in
//! `crates/lilycore/README.md`.
//!
//! # The corpus
//!
//! One synthetic megabyte of LilyPond-like source, generated deterministically by [`corpus`], with
//! roughly five per cent of its lines containing non-ASCII characters — lyrics and markup, which is
//! where they occur in real scores. The **generator is committed and the file is not**: a megabyte of
//! generated `.ly` in the repository would be a file nobody reads, that nobody can regenerate
//! identically, and that `git` carries forever.
//!
//! Five per cent matters for the right reason. The line index takes an O(1) path for a line with no
//! non-ASCII byte and an O(k) path otherwise, so a corpus that was entirely ASCII would measure only
//! the fast path and a corpus that was entirely accented would measure only the slow one. Neither is
//! the shape of a real score.

// Benchmark code, which is test code for the purposes of `docs/CONVENTIONS.md` §10.2. In practice
// nothing below unwraps: the inputs are generated here, so every fallible call has a meaningful
// fallback.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::hint::black_box;
use std::sync::Arc;

use criterion::{criterion_group, criterion_main, Criterion, Throughput};
use lilycore::cancel::CancellationToken;
use lilycore::id::Interner;
use lilycore::span::{TextRange, TextSize};
use lilycore::text::{LineCol, PositionEncoding, Text, TextEdit, TextEdits};
use lilycore::vfs::{CaseSensitivity, FileSystem, MemoryFileSystem, Vfs, VfsPath};

/// The corpus size the performance table is stated against.
const TARGET_BYTES: usize = 1_024 * 1_024;

/// Roughly one line in twenty carries non-ASCII text.
const NON_ASCII_EVERY: u64 = 20;

/// Generate a deterministic, LilyPond-shaped source file of at least [`TARGET_BYTES`] bytes.
///
/// Deterministic so that two runs on two machines measure the same input. The pseudo-random sequence
/// is a plain linear congruential generator written out here rather than taken from a dependency: a
/// benchmark corpus needs reproducibility, not statistical quality, and a dependency added for six
/// lines of arithmetic is a dependency in the graph forever.
fn corpus() -> String {
    let mut source = String::with_capacity(TARGET_BYTES + 4_096);
    source.push_str("\\version \"2.26.0\"\n\n");

    let mut state: u64 = 0x2026_0728_1357_9bdf;
    let mut next = move || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        state >> 33
    };

    let pitches = ["c", "d", "e", "f", "g", "a", "b"];
    let durations = ["4", "8", "2", "16", "4.", "1"];
    // Lyrics and markup, which is where a real score's non-ASCII characters actually live.
    let syllables = [
        "Kyrie",
        "e-lé-i-son",
        "Christe",
        "Träu-me-rei",
        "à-men",
        "glo-ri-a",
    ];
    let markup = [
        "\\markup { \\italic \"Andante — con moto\" }",
        "\\markup { \\bold \"Fine ♭\" }",
        "\\markup { \"Segno 𝄋\" }",
    ];

    let mut line: u64 = 0;
    while source.len() < TARGET_BYTES {
        line += 1;

        if line.is_multiple_of(NON_ASCII_EVERY * 7) {
            let index = (next() % 3) as usize;
            source.push_str("  ");
            source.push_str(markup.get(index).copied().unwrap_or("\\markup { \"♭\" }"));
            source.push('\n');
            continue;
        }
        if line.is_multiple_of(NON_ASCII_EVERY) {
            let index = (next() % 6) as usize;
            source.push_str("  \\addlyrics { ");
            source.push_str(syllables.get(index).copied().unwrap_or("à-men"));
            source.push_str(" }\n");
            continue;
        }

        source.push_str("  ");
        for _ in 0..8 {
            let pitch = pitches.get((next() % 7) as usize).copied().unwrap_or("c");
            let duration = durations.get((next() % 6) as usize).copied().unwrap_or("4");
            let octave = match next() % 4 {
                0 => "'",
                1 => "''",
                2 => ",",
                _ => "",
            };
            source.push_str(pitch);
            source.push_str(octave);
            source.push_str(duration);
            source.push(' ');
        }
        source.push('\n');
    }

    source
}

/// The corpus as a [`Text`], or an empty one if it somehow does not fit — which a megabyte cannot,
/// but which is handled rather than unwrapped.
fn corpus_text(source: &str) -> Text {
    Text::from_str(source).unwrap_or_else(|_| Text::empty())
}

fn text_construction(c: &mut Criterion) {
    let source = corpus();
    let mut group = c.benchmark_group("text");
    group.throughput(Throughput::Bytes(source.len() as u64));

    group.bench_function("Text::from_str/1MiB", |b| {
        b.iter(|| corpus_text(black_box(&source)));
    });

    group.bench_function("LineIndex::build/1MiB", |b| {
        b.iter_batched(
            || corpus_text(&source),
            // The index is built lazily on first use, so this measures its construction.
            |document| black_box(document.line_index().line_count()),
            criterion::BatchSize::SmallInput,
        );
    });

    group.finish();
}

fn position_conversion(c: &mut Criterion) {
    let source = corpus();
    let document = corpus_text(&source);
    let index = document.line_index();

    // One offset on a purely ASCII line — the fast path — and one on a line with non-ASCII
    // characters, so that neither path is measured alone. Both are near the end of the document, so
    // that the binary search over line starts is not measured at its cheapest.
    let lines = index.line_count();
    let ascii_line = (lines / 2..lines)
        .find(|&line| {
            document
                .line(line)
                .is_some_and(|text| text.is_ascii() && text.len() > 8)
        })
        .unwrap_or(0);
    let wide_line = (lines / 2..lines)
        .find(|&line| document.line(line).is_some_and(|text| !text.is_ascii()))
        .unwrap_or(0);

    let ascii_offset = index
        .line_range(ascii_line)
        .map_or(TextSize::ZERO, TextRange::end);
    let wide_offset = index
        .line_range(wide_line)
        .map_or(TextSize::ZERO, TextRange::end);

    let mut group = c.benchmark_group("position");

    for (name, offset) in [
        ("ascii-line", ascii_offset),
        ("non-ascii-line", wide_offset),
    ] {
        for encoding in [
            PositionEncoding::Utf8,
            PositionEncoding::Utf16,
            PositionEncoding::Utf32,
        ] {
            group.bench_function(format!("offset_to_line_col/{name}/{encoding}"), |b| {
                b.iter(|| black_box(index.offset_to_line_col(black_box(offset), encoding)));
            });
        }
    }

    let ascii_position = index
        .offset_to_line_col(ascii_offset, PositionEncoding::Utf16)
        .unwrap_or(LineCol::new(0, 0));
    let wide_position = index
        .offset_to_line_col(wide_offset, PositionEncoding::Utf16)
        .unwrap_or(LineCol::new(0, 0));

    for (name, position) in [
        ("ascii-line", ascii_position),
        ("non-ascii-line", wide_position),
    ] {
        for encoding in [
            PositionEncoding::Utf8,
            PositionEncoding::Utf16,
            PositionEncoding::Utf32,
        ] {
            group.bench_function(format!("line_col_to_offset/{name}/{encoding}"), |b| {
                b.iter(|| black_box(index.line_col_to_offset(black_box(position), encoding)));
            });
        }
    }

    group.finish();
}

/// Conversion cost against document size, so that the O(log n) claim in the performance table is
/// **measured** rather than asserted.
///
/// The line lookup is `slice::partition_point`, a binary search over line starts, so the cost should
/// grow with the logarithm of the line count and not with the byte count. Sixteen times the document
/// for four more comparisons is what that looks like.
fn conversion_scaling(c: &mut Criterion) {
    let one_mib = corpus();
    let mut group = c.benchmark_group("scaling");

    for multiple in [1_usize, 4, 16] {
        let source = one_mib.repeat(multiple);
        let document = corpus_text(&source);
        let index = document.line_index();
        // The last line, which is the deepest the binary search ever has to go.
        let last = index.line_count().saturating_sub(1);
        let offset = index
            .line_range(last)
            .map_or(TextSize::ZERO, TextRange::start);

        group.bench_function(format!("offset_to_line_col/{multiple}MiB"), |b| {
            b.iter(|| {
                black_box(index.offset_to_line_col(black_box(offset), PositionEncoding::Utf16))
            });
        });
    }

    group.finish();
}

fn editing(c: &mut Criterion) {
    let source = corpus();
    let document = corpus_text(&source);
    // A character boundary in the middle of the document: the worst case for a rope edit, since both
    // halves have to be rebalanced.
    let middle = document.len().to_u32() / 2;
    let at = (middle..document.len().to_u32())
        .find(|&offset| {
            TextRange::at(TextSize::new(offset), TextSize::new(1))
                .is_ok_and(|range| document.slice(range).is_some())
        })
        .map_or(TextSize::ZERO, TextSize::new);

    let insertion = TextEdits::single(TextEdit::insertion(at, "x"));
    let replacement = TextRange::at(at, TextSize::new(1)).map_or_else(
        |_| TextEdits::empty(),
        |range| TextEdits::single(TextEdit::new(range, "gis")),
    );

    let mut group = c.benchmark_group("edit");

    group.bench_function("apply/insert-one-character/1MiB", |b| {
        b.iter(|| match document.apply(black_box(&insertion)) {
            Ok((after, map)) => black_box((after.len(), map.map(at))),
            Err(_) => (TextSize::ZERO, TextSize::ZERO),
        });
    });

    group.bench_function("apply/replace-one-character/1MiB", |b| {
        b.iter(|| match document.apply(black_box(&replacement)) {
            Ok((after, _)) => black_box(after.len()),
            Err(_) => TextSize::ZERO,
        });
    });

    // The whole point of the rope: a snapshot is a cheap clone, which is what makes the
    // snapshot-over-locks concurrency model affordable.
    group.bench_function("clone/1MiB", |b| {
        b.iter(|| black_box(black_box(&document).clone()));
    });

    group.finish();
}

fn vfs_contents(c: &mut Criterion) {
    let source = corpus();
    let fs = Arc::new(MemoryFileSystem::new());
    let Ok(path) = VfsPath::new("/scores/symphony.ly") else {
        return;
    };
    fs.insert_str(path.clone(), &source);

    let shared: Arc<dyn FileSystem> = fs;
    let mut vfs = Vfs::new(shared, CaseSensitivity::Sensitive);
    let id = vfs.file_id(&path);

    let mut group = c.benchmark_group("vfs");

    group.bench_function("contents/from-memory-filesystem/1MiB", |b| {
        b.iter(|| match vfs.contents(black_box(id)) {
            Ok(text) => black_box(text.len()),
            Err(_) => TextSize::ZERO,
        });
    });

    vfs.set_overlay(id, corpus_text(&source));
    group.bench_function("contents/overlaid/1MiB", |b| {
        b.iter(|| match vfs.contents(black_box(id)) {
            Ok(text) => black_box(text.len()),
            Err(_) => TextSize::ZERO,
        });
    });

    group.finish();
}

fn cancellation(c: &mut Criterion) {
    let root = CancellationToken::new();
    let child = root.child();

    let mut group = c.benchmark_group("cancel");
    group.bench_function("is_cancelled", |b| {
        b.iter(|| black_box(black_box(&child).is_cancelled()));
    });
    group.bench_function("check", |b| {
        b.iter(|| black_box(black_box(&child).check().is_ok()));
    });
    group.finish();
}

fn interning(c: &mut Criterion) {
    // The shape `lilyparse` will have: a few hundred distinct grob and property names, interned over
    // and over as the lexer walks a document.
    let names: Vec<String> = (0..512)
        .map(|index| format!("Grob{index}Property"))
        .collect();

    let mut group = c.benchmark_group("intern");

    group.bench_function("intern/already-present", |b| {
        let mut interner = Interner::with_capacity(names.len());
        for name in &names {
            let _ = interner.intern(name);
        }
        b.iter(|| {
            for name in &names {
                black_box(interner.intern(black_box(name)));
            }
        });
    });

    group.bench_function("intern/new", |b| {
        b.iter_batched(
            Interner::new,
            |mut interner| {
                for name in &names {
                    black_box(interner.intern(name));
                }
            },
            criterion::BatchSize::SmallInput,
        );
    });

    group.finish();
}

criterion_group!(
    benches,
    text_construction,
    position_conversion,
    conversion_scaling,
    editing,
    vfs_contents,
    cancellation,
    interning
);
criterion_main!(benches);
