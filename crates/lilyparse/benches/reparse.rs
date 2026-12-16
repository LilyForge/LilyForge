// SPDX-License-Identifier: MIT OR Apache-2.0

//! Benchmarks for `crates/lilyparse/README.md`'s *Performance* table, the incremental half: a
//! single-character edit near the middle of a large file, the worst case that forces a full reparse
//! via mode-boundary escalation, `AnalysisHost::apply_edit`, and
//! `Snapshot::compilation_unit_closure` over a warm 200-file closure. Recorded, not gated, exactly
//! like `benches/lexer.rs`.

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, BatchSize, Criterion};

use lilycore::cancel::CancellationToken;
use lilycore::id::FileId;
use lilycore::span::{TextRange, TextSize};
use lilycore::text::{Text, TextEdit, TextEdits};
use lilyparse::db::AnalysisHost;
use lilyparse::incremental::reparse;
use lilyparse::parser::parse;

/// A bare top-level music expression — no `\score` wrapper — of `lines` lines, four notes each.
/// Deliberately **not** wrapped in `\score { … }`: `crate::incremental::reparse`'s descent stops at
/// a `\score`/`\book`/… body by design (see that module's documentation), so a file shaped that way
/// would always reparse the whole body wholesale and this benchmark would measure the "worst case"
/// row twice over. A bare top-level `SequentialMusic` is what lets descent reach all the way down
/// to the single note an edit actually touches. No comments: `crate::incremental`'s module
/// documentation notes that trivia between two flat siblings (spanners, postfix events, and — as it
/// happens, comments — are parsed as *separate sibling calls*, per `crate::parser::music`'s "flat
/// siblings" design) belongs to the *enclosing* node, never to either neighbour, so an edit landing
/// in a comment or in inter-token whitespace legitimately widens to the smallest enclosing node
/// rather than to one note — correct, but not what a "typical edit, near the middle" row should
/// measure.
fn synthetic_music_file(lines: usize) -> String {
    let mut source = String::from("\\version \"2.24.0\"\n{\n");
    for _ in 0..lines {
        source.push_str("  c4 d4 e4 f4\n");
    }
    source.push_str("}\n");
    source
}

/// A single-character insertion **inside** one note token nearest the file's midpoint — between
/// the pitch letter and the duration digit of whichever `c4` sits closest to `text.len() / 2` —
/// rather than at the raw byte midpoint. See [`synthetic_music_file`]'s documentation: a byte
/// midpoint has a real chance of landing in inter-token whitespace, which correctly (per
/// `crate::incremental::reparse`'s own design) widens to the enclosing sequence instead of one
/// note, and would silently turn this into another worst-case measurement instead of the typical
/// one this row exists to report.
fn middle_edit(text: &Text) -> Option<TextEdits> {
    let source = text.to_string();
    let target = source.len() / 2;
    let (offset, _) = source
        .match_indices("c4")
        .min_by_key(|(pos, _)| pos.abs_diff(target))?;
    let inside = u32::try_from(offset + 1).ok()?;
    let range = TextRange::new(TextSize::new(inside), TextSize::new(inside)).ok()?;
    TextEdits::new(vec![TextEdit::new(range, "x")]).ok()
}

/// Deletes the file's own final `}`, leaving the top-level music expression permanently unclosed —
/// exactly `tests/incremental.rs`'s `deleting_a_closing_brace_escalates_correctly` case, which
/// forces escalation past every candidate level to a full, from-scratch reparse.
fn worst_case_edit(text: &Text) -> Option<TextEdits> {
    let len = text.len().to_usize();
    let last_brace = u32::try_from(text.to_string().rfind('}')?).ok()?;
    let range = TextRange::new(
        TextSize::new(last_brace),
        TextSize::new(u32::try_from(len).ok()?),
    )
    .ok()?;
    TextEdits::new(vec![TextEdit::new(range, "")]).ok()
}

fn bench_reparse_near_middle(c: &mut Criterion) {
    let source = synthetic_music_file(10_000);
    let Ok(text) = Text::from_str(&source) else {
        return;
    };
    let Some(edits) = middle_edit(&text) else {
        return;
    };
    let old_parse = parse(&text);

    c.bench_function("reparse_10k_lines_near_middle", |b| {
        b.iter_batched(
            || (old_parse.clone(), text.clone(), edits.clone()),
            |(old_parse, old_text, edits)| black_box(reparse(&old_parse, &old_text, &edits)),
            BatchSize::SmallInput,
        );
    });
}

fn bench_reparse_worst_case(c: &mut Criterion) {
    let source = synthetic_music_file(10_000);
    let Ok(text) = Text::from_str(&source) else {
        return;
    };
    let Some(edits) = worst_case_edit(&text) else {
        return;
    };
    let old_parse = parse(&text);

    c.bench_function("reparse_10k_lines_worst_case_full_reparse", |b| {
        b.iter_batched(
            || (old_parse.clone(), text.clone(), edits.clone()),
            |(old_parse, old_text, edits)| black_box(reparse(&old_parse, &old_text, &edits)),
            BatchSize::SmallInput,
        );
    });
}

fn bench_apply_edit(c: &mut Criterion) {
    let source = synthetic_music_file(10_000);
    let Ok(text) = Text::from_str(&source) else {
        return;
    };
    let Some(edits) = middle_edit(&text) else {
        return;
    };
    let file = FileId::from_raw(0);

    c.bench_function("analysis_host_apply_edit_10k_lines_near_middle", |b| {
        b.iter_batched(
            || {
                let mut host = AnalysisHost::new();
                host.set_file_text(file, text.clone());
                // Warm `host`'s own `parse_cache` via one throwaway `apply_edit`, exactly like a
                // real editor session's first keystroke warms it for every keystroke after —
                // `Snapshot::parse` (even reached through `host.snapshot()`) writes only into that
                // snapshot's own private cache, never back into the host, by design (see
                // `db::snapshot`'s module documentation), so it cannot be used to warm `host`
                // itself. Skipping this step would measure one extra whole-file `parse` on top of
                // everything `apply_edit` itself does.
                let _ = host.apply_edit(file, &edits);
                let warmed_text = host
                    .snapshot()
                    .parse(file, &CancellationToken::new())
                    .map(|parse| parse.syntax().text());
                let Some(warmed_text) = warmed_text.and_then(|s| Text::from_str(&s).ok()) else {
                    return (host, edits.clone());
                };
                let timed_edits = middle_edit(&warmed_text).unwrap_or_else(|| edits.clone());
                (host, timed_edits)
            },
            |(mut host, edits)| black_box(host.apply_edit(file, &edits)),
            BatchSize::SmallInput,
        );
    });
}

/// Builds a chain of `count` tiny files, `file[i]` `\include`-ing `file[i + 1]`, with every
/// resolution already recorded — the shape `Snapshot::compilation_unit_closure`'s own performance
/// target describes ("a 200-file closure, warm").
fn chained_include_host(count: u32) -> Option<AnalysisHost> {
    let mut host = AnalysisHost::new();
    for i in 0..count {
        let file = FileId::from_raw(i);
        let text = if i + 1 < count {
            format!("\\include \"{}.ly\"\n", i + 1)
        } else {
            "\\version \"2.24.0\"\n".to_string()
        };
        host.set_file_text(file, Text::from_str(&text).ok()?);
        if i + 1 < count {
            host.set_include_resolution(file, 0, Some(FileId::from_raw(i + 1)));
        }
    }
    Some(host)
}

fn bench_compilation_unit_closure_warm(c: &mut Criterion) {
    let Some(host) = chained_include_host(200) else {
        return;
    };
    let snapshot = host.snapshot();
    let token = CancellationToken::new();
    // Warm every per-file cache entry in this snapshot before measuring, per "warm" in the
    // performance target's own wording.
    let _ = snapshot.compilation_unit_closure(FileId::from_raw(0), &token);

    c.bench_function("compilation_unit_closure_200_files_warm", |b| {
        b.iter(|| black_box(snapshot.compilation_unit_closure(FileId::from_raw(0), &token)));
    });
}

/// Not one of the performance table's timed rows: parsing the 10 000-line synthetic file from
/// scratch, included so `cargo bench`'s report gives the near-middle and worst-case reparse rows a
/// baseline to compare against directly, without cross-referencing `benches/lexer.rs`'s `parse`
/// group (which never sees this synthetic fixture).
fn bench_parse_from_scratch_baseline(c: &mut Criterion) {
    let source = synthetic_music_file(10_000);
    let Ok(text) = Text::from_str(&source) else {
        return;
    };

    c.bench_function("parse_10k_lines_from_scratch", |b| {
        b.iter(|| black_box(parse(&text)));
    });
}

criterion_group!(
    benches,
    bench_parse_from_scratch_baseline,
    bench_reparse_near_middle,
    bench_reparse_worst_case,
    bench_apply_edit,
    bench_compilation_unit_closure_warm,
);
criterion_main!(benches);
