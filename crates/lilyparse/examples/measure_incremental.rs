// SPDX-License-Identifier: MIT OR Apache-2.0

//! Ad hoc performance measurement backing `crates/lilyparse/README.md`'s *Performance* section, the
//! incremental half. Not a benchmark harness (see `benches/reparse.rs` for that) — a quick,
//! human-readable summary run once by hand and the numbers copied into the README, exactly like
//! `examples/measure.rs` (the lexer's and parser's).

#![allow(
    missing_docs,
    clippy::print_stdout,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::cast_precision_loss
)]

use std::time::{Duration, Instant};

use lilycore::cancel::CancellationToken;
use lilycore::id::FileId;
use lilycore::span::{TextRange, TextSize};
use lilycore::text::{Text, TextEdit, TextEdits};
use lilyparse::db::AnalysisHost;
use lilyparse::incremental::reparse;
use lilyparse::parser::parse;

const ITERS: u32 = 20;

/// A bare top-level music expression — no `\score` wrapper, no comments. Not wrapped in
/// `\score { … }`: `reparse`'s descent stops at a `\score`/`\book`/… body by design, which would
/// make every edit inside one measure the "worst case" row instead of the "typical" one. No
/// comments: trivia between two flat siblings (`crate::parser::music`'s "flat siblings" design)
/// belongs to the *enclosing* node, never to either neighbour, so an edit landing in a comment
/// legitimately widens to the smallest enclosing node — correct, but not what "near the middle"
/// should measure.
fn synthetic_music_file(lines: usize) -> String {
    let mut source = String::from("\\version \"2.24.0\"\n{\n");
    for _ in 0..lines {
        source.push_str("  c4 d4 e4 f4\n");
    }
    source.push_str("}\n");
    source
}

/// A single-character insertion **inside** the `c4` nearest `text`'s midpoint, rather than at the
/// raw byte midpoint — see [`synthetic_music_file`]'s documentation for why a raw byte offset risks
/// landing in inter-token whitespace and silently measuring another worst case instead.
fn middle_edit(text: &Text) -> TextEdits {
    let source = text.to_string();
    let target = source.len() / 2;
    let (offset, _) = source
        .match_indices("c4")
        .min_by_key(|(pos, _)| pos.abs_diff(target))
        .expect("the synthetic file has at least one `c4`");
    let inside = u32::try_from(offset + 1).expect("well within u32 range");
    let range = TextRange::new(TextSize::new(inside), TextSize::new(inside)).expect("valid range");
    TextEdits::new(vec![TextEdit::new(range, "x")]).expect("a single insertion cannot overlap")
}

/// Deletes the file's own final `}`, forcing full-reparse escalation — exactly
/// `tests/incremental.rs`'s `deleting_a_closing_brace_escalates_correctly` case.
fn worst_case_edit(text: &Text) -> TextEdits {
    let source = text.to_string();
    let last_brace =
        u32::try_from(source.rfind('}').expect("the synthetic file ends in `}`")).unwrap();
    let end = u32::try_from(source.len()).unwrap();
    let range = TextRange::new(TextSize::new(last_brace), TextSize::new(end)).expect("valid range");
    TextEdits::new(vec![TextEdit::new(range, "")]).expect("a single deletion cannot overlap")
}

fn measure_parse_baseline(text: &Text) -> Duration {
    let start = Instant::now();
    for _ in 0..ITERS {
        let _ = parse(text);
    }
    start.elapsed() / ITERS
}

fn measure_reparse(
    old_parse: &lilyparse::parser::Parse,
    old_text: &Text,
    edits: &TextEdits,
) -> Duration {
    let start = Instant::now();
    for _ in 0..ITERS {
        let _ = reparse(old_parse, old_text, edits);
    }
    start.elapsed() / ITERS
}

/// `AnalysisHost::apply_edit` overhead beyond `reparse` itself, on a *warm* host — one throwaway
/// `apply_edit` first populates `host`'s own `parse_cache`, outside the timed loop.
/// `set_file_text` never populates it, and `Snapshot::parse` (even reached through
/// `host.snapshot()`) writes only into that snapshot's own private cache, never back into the
/// host, by design (see `db::snapshot`'s module documentation) — skipping the warm-up would
/// measure one extra whole-file `parse` on top of everything `apply_edit` itself does.
fn measure_apply_edit(text: &Text) -> Duration {
    let file = FileId::from_raw(0);
    let token = CancellationToken::new();
    let mut host = AnalysisHost::new();
    host.set_file_text(file, text.clone());
    host.apply_edit(file, &middle_edit(text))
        .expect("the warm-up edit must apply");
    let warmed_text = host
        .snapshot()
        .parse(file, &token)
        .map(|p| p.syntax().text())
        .and_then(|s| Text::from_str(&s).ok())
        .expect("the warmed file reparses to valid text");
    let timed_edits = middle_edit(&warmed_text);

    let start = Instant::now();
    for _ in 0..ITERS {
        let _ = host.apply_edit(file, &timed_edits);
    }
    start.elapsed() / ITERS
}

/// `Snapshot::compilation_unit_closure` over a warm `size`-file closure: `file[i]` `\include`s
/// `file[i + 1]`, every resolution already recorded.
fn measure_compilation_unit_closure(size: u32) -> Duration {
    let mut host = AnalysisHost::new();
    for i in 0..size {
        let f = FileId::from_raw(i);
        let t = if i + 1 < size {
            format!("\\include \"{}.ly\"\n", i + 1)
        } else {
            "\\version \"2.24.0\"\n".to_string()
        };
        host.set_file_text(f, Text::from_str(&t).expect("valid synthetic text"));
        if i + 1 < size {
            host.set_include_resolution(f, 0, Some(FileId::from_raw(i + 1)));
        }
    }
    let snapshot = host.snapshot();
    let token = CancellationToken::new();
    let _ = snapshot.compilation_unit_closure(FileId::from_raw(0), &token);

    let start = Instant::now();
    for _ in 0..ITERS {
        let _ = snapshot.compilation_unit_closure(FileId::from_raw(0), &token);
    }
    start.elapsed() / ITERS
}

/// Escalation rate over a realistic randomised edit sequence: repeatedly edits the corpus's
/// largest real fixture at pseudo-random positions and tracks, via green-node pointer identity
/// (`crate::syntax::GreenNode`'s `PartialEq` is identity, not structural equality — see ADR-0001),
/// how often a small local edit ends up rebuilding the *entire* tree rather than reusing an
/// untouched top-level sibling. Returns `(escalations, trials)`.
fn measure_escalation_rate(trials: u32) -> (u32, u32) {
    let corpus = lilyfixtures::Corpus::load().expect("corpus loads");
    let fixture = corpus
        .all()
        .iter()
        .max_by_key(|f| f.text().map(|s| s.len()).unwrap_or(0))
        .expect("at least one fixture");
    let mut current_text =
        Text::from_str(&fixture.text().expect("fixture text")).expect("valid text");
    let mut current_parse = parse(&current_text);
    let mut escalations = 0u32;
    // A tiny, dependency-free xorshift PRNG: this example measures `reparse`, not randomness
    // quality, and pulling in a `rand` dev-dependency for one throwaway generator is not worth the
    // extra Cargo.lock churn.
    let mut state = 0x2545_f491_4f6c_dd1d_u64;

    for _ in 0..trials {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let len = current_text.len().to_usize();
        if len == 0 {
            break;
        }
        let position = usize::try_from(state).unwrap_or(usize::MAX) % len;
        let Ok(offset) = u32::try_from(position) else {
            continue;
        };
        let Ok(range) = TextRange::new(TextSize::new(offset), TextSize::new(offset)) else {
            continue;
        };
        let Ok(edits) = TextEdits::new(vec![TextEdit::new(range, "c")]) else {
            continue;
        };
        let Ok((next_text, _map)) = current_text.apply(&edits) else {
            continue;
        };

        let before: Vec<_> = current_parse
            .syntax()
            .children()
            .map(|n| n.green().clone())
            .collect();
        let after_parse = reparse(&current_parse, &current_text, &edits);
        let after: Vec<_> = after_parse
            .syntax()
            .children()
            .map(|n| n.green().clone())
            .collect();
        // Escalated to a full reparse if not one single untouched sibling's allocation survived.
        let any_reused = before.iter().zip(after.iter()).any(|(a, b)| a == b);
        if !before.is_empty() && !any_reused {
            escalations += 1;
        }
        current_text = next_text;
        current_parse = after_parse;
    }

    (escalations, trials)
}

/// ADR-0003's declared cost: measure (not gate) how much an `AnalysisHost` retains after a
/// realistic editing session. Drives `edits` random single-character insertions through
/// `AnalysisHost::apply_edit` on one file (the corpus's largest fixture) and reports the final
/// memoised `Parse`'s own tree size — token count and interned-text bytes, the same shape
/// `examples/measure.rs`'s *Memory* section already reports for a single from-scratch parse, so the
/// two numbers in the README read as directly comparable.
fn measure_memory_after_editing_session(edits: u32) -> (usize, usize, usize) {
    let corpus = lilyfixtures::Corpus::load().expect("corpus loads");
    let fixture = corpus
        .all()
        .iter()
        .max_by_key(|f| f.text().map(|s| s.len()).unwrap_or(0))
        .expect("at least one fixture");
    let file = FileId::from_raw(0);
    let mut host = AnalysisHost::new();
    host.set_file_text(
        file,
        Text::from_str(&fixture.text().expect("fixture text")).expect("valid text"),
    );

    let mut state = 0xd1b5_4a32_d192_ed03_u64;
    let mut applied = 0u32;
    while applied < edits {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let token = CancellationToken::new();
        let Some(current) = host.snapshot().parse(file, &token) else {
            break;
        };
        let len = current.syntax().text().len();
        if len == 0 {
            break;
        }
        let position = usize::try_from(state).unwrap_or(usize::MAX) % len;
        let Ok(offset) = u32::try_from(position) else {
            continue;
        };
        let Ok(range) = TextRange::new(TextSize::new(offset), TextSize::new(offset)) else {
            continue;
        };
        let Ok(edits) = TextEdits::new(vec![TextEdit::new(range, "c")]) else {
            continue;
        };
        if host.apply_edit(file, &edits).is_ok() {
            applied += 1;
        }
    }

    let token = CancellationToken::new();
    let final_parse = host
        .snapshot()
        .parse(file, &token)
        .expect("the file is still known");
    let green = final_parse.syntax().green().clone();
    let mut token_count = 0usize;
    let mut text_bytes = 0usize;
    walk(&green, &mut token_count, &mut text_bytes);
    (
        usize::try_from(applied).unwrap_or(usize::MAX),
        token_count,
        text_bytes,
    )
}

fn walk(node: &lilyparse::syntax::GreenNode, tokens: &mut usize, bytes: &mut usize) {
    for child in node.children() {
        match child {
            lilyparse::syntax::GreenChild::Node(n) => walk(n, tokens, bytes),
            lilyparse::syntax::GreenChild::Token(t) => {
                *tokens += 1;
                *bytes += t.text().len();
            }
        }
    }
}

fn main() {
    let lines = 10_000;
    let source = synthetic_music_file(lines);
    let text = Text::from_str(&source).expect("valid text");
    println!("synthetic file: {lines} lines, {} bytes", source.len());

    println!(
        "parse (10k-line synthetic file): {:?} per pass",
        measure_parse_baseline(&text)
    );

    let old_parse = parse(&text);
    let reparse_near_middle = measure_reparse(&old_parse, &text, &middle_edit(&text));
    println!("reparse (single-char insertion near the middle): {reparse_near_middle:?} per pass");

    let reparse_worst_case = measure_reparse(&old_parse, &text, &worst_case_edit(&text));
    println!(
        "reparse (worst case: deleting the file's closing brace forces a full reparse): \
         {reparse_worst_case:?} per pass"
    );

    let apply_edit_elapsed = measure_apply_edit(&text);
    println!(
        "AnalysisHost::apply_edit (warm host, repeated single-char insertion near the middle): \
         {apply_edit_elapsed:?} per pass"
    );
    println!(
        "  -> overhead beyond reparse alone: {:?}",
        apply_edit_elapsed.saturating_sub(reparse_near_middle)
    );

    let closure_elapsed = measure_compilation_unit_closure(200);
    println!(
        "Snapshot::compilation_unit_closure (200-file closure, warm): {closure_elapsed:?} per pass"
    );

    let (escalations, trials) = measure_escalation_rate(300);
    println!(
        "escalation rate over {trials} randomised single-character edits on the largest fixture: \
         {escalations}/{trials} ({:.1}%)",
        f64::from(escalations) / f64::from(trials) * 100.0
    );

    let (applied, token_count, text_bytes) = measure_memory_after_editing_session(300);
    println!(
        "AnalysisHost memory after a {applied}-edit session on the largest fixture: \
         {token_count} tokens, {text_bytes} bytes of interned token text"
    );
}
