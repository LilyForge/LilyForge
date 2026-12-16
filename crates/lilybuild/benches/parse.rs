// SPDX-License-Identifier: MIT OR Apache-2.0

//! `parse_output` over synthetic logs of varying size, and the code-point-to-byte conversion at
//! the heart of it.
//!
//! Deliberately does **not** benchmark spawning or compiling: both are dominated by LilyPond and
//! the operating system, and would measure the machine rather than this crate's code. See
//! `crates/lilybuild/README.md` for the measured overhead figure and the machine it was measured
//! on.

// `docs/CONVENTIONS.md` §10.2(1): a file under `benches/` is its own crate containing nothing
// shipped, so the test carve-out is written as a crate-level attribute here.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::fmt::Write as _;

use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion};
use lilybuild::parse::{parse_output, ParseContext};
use lilybuild::process::{LogLine, Stream};
use lilycore::vfs::{Vfs, VfsPath};
use lilytool::LilyPondVersion;

fn synthetic_log(warnings: usize) -> Vec<LogLine> {
    let mut lines = Vec::with_capacity(warnings + 8);
    let mut seq = 0u64;
    let mut push = |text: String| {
        lines.push(LogLine {
            seq,
            stream: Stream::Stderr,
            text,
        });
        seq += 1;
    };

    push("Processing `/proj/score.ly'".to_owned());
    push("Parsing...".to_owned());
    push("Interpreting music...".to_owned());
    for i in 0..warnings {
        push(format!(
            "/proj/score.ly:{}:5: warning: unused variable `x{i}'",
            i + 4
        ));
        push(format!("x{i} = 1"));
        push("    ".to_owned());
    }
    push("Preprocessing graphical objects...".to_owned());
    push("Drawing systems...".to_owned());
    push("Success: compilation successfully completed".to_owned());
    lines
}

fn bench_parse_output(c: &mut Criterion) {
    let mut group = c.benchmark_group("parse_output");
    for size in [10usize, 1_000, 10_000] {
        let log = synthetic_log(size);

        // Built once, outside the timed closure, and given an overlay — exactly as
        // `crate::process::Builder` sets one up once per build rather than once per diagnostic.
        // Without this, `ParseContext::vfs.contents` falls back to its documented, deliberately
        // uncached disk-read path on every call, turning an O(n) benchmark into an O(n²) one that
        // measures this harness rather than `parse_output`.
        let (mut vfs, _fs) = Vfs::in_memory();
        let path = VfsPath::new("/proj/score.ly").unwrap();
        let mut content = String::new();
        for i in 0..size.max(1) {
            let _ = writeln!(content, "x{i} = 1");
        }
        let entry = vfs.file_id(&path);
        vfs.set_overlay(entry, lilycore::text::Text::from_str(&content).unwrap());
        let mut known = BTreeMap::new();
        known.insert(path, entry);

        group.bench_with_input(BenchmarkId::from_parameter(size), &log, |b, log| {
            b.iter(|| {
                let mut ctx = ParseContext {
                    vfs: &mut vfs,
                    entry,
                    known: known.clone(),
                    lilypond_version: LilyPondVersion::new(2, 26, 0),
                };
                parse_output(log, &mut ctx)
            });
        });
    }
    group.finish();
}

criterion_group!(benches, bench_parse_output);
criterion_main!(benches);
