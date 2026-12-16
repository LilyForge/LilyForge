// SPDX-License-Identifier: MIT OR Apache-2.0

//! Ad hoc performance measurement backing `crates/lilyparse/README.md`'s *Performance* section for
//! the analysis layer (`Index`, the diagnostic-conversion pass, `fmt`). Not a benchmark harness
//! (see `benches/`) — a quick, human-readable summary run once by hand and the numbers copied into
//! the README.

#![allow(
    missing_docs,
    clippy::print_stdout,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::cast_precision_loss
)]

use std::fmt::Write as _;
use std::time::Instant;

use lilycore::cancel::CancellationToken;
use lilycore::id::FileId;
use lilycore::span::{TextRange, TextSize};
use lilycore::text::{Text, TextEdit, TextEdits};
use lilyfixtures::Corpus;
use lilyparse::builtins::{BuiltinDb, BuiltinDbVersion};
use lilyparse::db::AnalysisHost;
use lilyparse::diagnostics::analyze_file;
use lilyparse::fmt::{format, format_range, idempotence, FormatOptions};
use lilyparse::index::Index;
use lilyparse::parser::parse;

fn main() {
    let corpus = Corpus::load().expect("corpus loads");
    let db = BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).expect("2.26.0 is embedded");

    let mut largest: Option<(String, String)> = None;
    for fixture in corpus.all() {
        if let Ok(text) = fixture.text() {
            if largest.as_ref().map_or(0, |(_, s)| s.len()) < text.len() {
                largest = Some((fixture.id().to_owned(), text));
            }
        }
    }
    let (id, source) = largest.expect("at least one fixture");
    println!("largest fixture: {id} ({} bytes)", source.len());
    let text = Text::from_str(&source).expect("valid text");
    let options = FormatOptions::default();

    // A typical, small fixture — `minimal/bare-note.ly` — for the 50-file compilation-unit
    // measurement below. Fifty *copies of the corpus's single largest, most complex fixture* is
    // not what "a 50-file compilation unit" means in ordinary use (a real multi-file project's
    // included parts are typically short); using it would benchmark an adversarial worst case
    // instead of the realistic one the target was written against.
    let typical = corpus
        .get("minimal/bare-note")
        .expect("this fixture exists")
        .text()
        .expect("readable");
    let typical_text = Text::from_str(&typical).expect("valid text");

    // ---- Index: 50-file compilation unit, cold ----
    // A real compilation unit, not 50 disconnected files: file 0 `\include`s files 1..=49
    // directly, so `Snapshot::compilation_unit_closure` genuinely traverses all 50 rather than
    // stopping at a root with no `\include` of its own.
    let mut host = AnalysisHost::new();
    let root = FileId::from_raw(0);
    let mut root_source = String::new();
    for i in 1..50u32 {
        let _ = writeln!(root_source, "\\include \"file{i}.ly\"");
    }
    host.set_file_text(root, Text::from_str(&root_source).expect("valid text"));
    for i in 1..50u32 {
        let file = FileId::from_raw(i);
        host.set_file_text(file, typical_text.clone());
        host.set_include_resolution(root, usize::try_from(i - 1).unwrap(), Some(file));
    }
    let token = CancellationToken::new();

    let started = Instant::now();
    let snapshot = host.snapshot();
    let index = snapshot
        .index(root, &token)
        .expect("a known compilation unit");
    println!(
        "Index construction, 50-file compilation unit, cold: {:?} ({} definitions, {} references)",
        started.elapsed(),
        index.definitions().len(),
        index.references().len()
    );

    // Warm the *host's own* per-file parse cache for every file — a `Snapshot`'s own cache
    // (populated above) is private and discarded with it (see `db::snapshot`'s own
    // documentation), so a fresh snapshot after a real edit only reuses work already memoised on
    // `AnalysisHost` itself. `apply_edit` with an empty edit list forces exactly that: a from-
    // scratch parse, inserted into `AnalysisHost`'s own cache, with no textual change.
    for i in 0..50u32 {
        host.apply_edit(FileId::from_raw(i), &TextEdits::empty())
            .unwrap();
    }

    // ---- Index update after a single-file edit ----
    // Now the realistic incremental case: every file's parse is already warm on the host, and
    // exactly one small edit invalidates exactly one of them.
    let edit = TextEdits::new(vec![TextEdit::insertion(TextSize::new(0), "% x\n")]).unwrap();
    host.apply_edit(FileId::from_raw(1), &edit).unwrap();
    let started = Instant::now();
    let snapshot = host.snapshot();
    let _ = snapshot
        .index(root, &token)
        .expect("still a known compilation unit");
    println!(
        "Index update after a single-file edit: {:?}",
        started.elapsed()
    );

    // ---- Full diagnostic-conversion pass ----
    let parsed = parse(&text);
    let index = Index::build(&[(FileId::from_raw(0), parsed.syntax())]);
    let started = Instant::now();
    let diagnostics = analyze_file(&text, FileId::from_raw(0), db, db.version(), &index);
    println!(
        "Full diagnostic-conversion pass, largest fixture: {:?} ({} diagnostics)",
        started.elapsed(),
        diagnostics.len()
    );

    // ---- format ----
    let started = Instant::now();
    let _ = format(&parsed, &options);
    println!("format, largest fixture: {:?}", started.elapsed());

    // ---- format_range, typical selection ----
    let mid = source.len() / 2;
    let range = TextRange::at(TextSize::new(u32::try_from(mid).unwrap()), TextSize::new(1))
        .unwrap_or_else(|_| TextRange::empty(TextSize::ZERO));
    let started = Instant::now();
    let _ = format_range(&parsed, range, &options);
    println!("format_range, typical selection: {:?}", started.elapsed());

    // ---- idempotence check overhead ----
    // Compared like-for-like: `is_idempotent` does parse+format+reparse+format from a source
    // string, so the baseline here is one full parse+format cycle from source too, not a bare
    // `format` call over an already-parsed tree (which would exclude parsing from one side only).
    let started = Instant::now();
    let _ = format(&parse(&text), &options);
    let single = started.elapsed();
    let started = Instant::now();
    let _ = idempotence::is_idempotent(&source, &options);
    let double = started.elapsed();
    println!(
        "idempotence check overhead: {double:?} vs a single parse+format {single:?} ({:.2}x)",
        double.as_secs_f64() / single.as_secs_f64().max(f64::EPSILON)
    );
}
