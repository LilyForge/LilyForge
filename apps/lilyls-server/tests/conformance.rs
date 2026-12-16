// SPDX-License-Identifier: GPL-3.0-or-later

//! The end-to-end conformance-and-latency harness.
//!
//! One real `lilyls-server` process per `large/` corpus fixture, driven over its real stdio
//! transport by [`support::Client`] exactly as an editor would. Each fixture runs an editing
//! session's whole scenario — open, edit, diagnose, complete, hover, navigate, format, rename,
//! close — [`ITERATIONS`] times, timing every request/response and every
//! edit-to-`publishDiagnostics` round trip with [`std::time::Instant`], and asserting that every
//! one of them completed (no panic, no error response) across every iteration. p50/p90/p99 are
//! computed from the collected samples and printed; a baseline captured from a real run is recorded
//! in `crates/lilyls/README.md`.
//!
//! # No named variables in `large/`
//!
//! The three `large/` fixtures (`crates/lilyfixtures/src/generate.rs`) are deliberately flat,
//! deterministic note sequences with no `name = { ... }`-style variable definitions anywhere in
//! them — so "navigate" (`textDocument/definition`) and "rename" have nothing to jump to or rename
//! if run against the fixture text unmodified. Rather than measure a permanent "not found" no-op
//! for those two operations (or edit the generator, whose determinism `groblens`'s
//! byte-identical-layout check depends on), this harness prepends two lines defining and
//! referencing a throwaway variable ([`BENCH_TARGET_PREAMBLE`]) before each fixture's own body. The
//! bulk of the document — and so the parse/index/diagnose cost the other six operations measure —
//! is untouched; only navigate and rename get a real symbol to resolve.
//!
//! # Why one process per fixture, not one process for everything
//!
//! Spawning a process is the one part of this harness that is not representative of steady-state
//! editing (a real editor starts `lilyls-server` once per session, not once per file). Reusing a
//! single process across fixtures would make sample zero of each fixture unfairly fast relative to
//! a cold start, so instead each fixture gets its own fresh process and every iteration within it
//! reuses that process — the "cold start" is the same one-time cost every fixture pays, and the
//! samples that are actually reported never include it.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use std::time::{Duration, Instant};

use lilycore::vfs::VfsPath;
use lilyfixtures::corpus::Corpus;
use support::Client;

/// Scenario repetitions per fixture. High enough for a stable p99 (20 samples' worst 1% is still
/// its single slowest run, but the p50/p90 are meaningfully smoothed at this count), low enough
/// that the full harness — three fixtures, each `ITERATIONS` full scenarios, largest fixture over
/// 5,000 lines — stays well under a minute in `cargo test --workspace --all-features`.
const ITERATIONS: usize = 20;

/// See the module doc's "No named variables in `large/`" section.
const BENCH_TARGET_PREAMBLE: &str = "lilyforgeBenchTarget = { c4 }\n\\lilyforgeBenchTarget\n";

/// One operation's collected latency samples across every iteration of one fixture.
#[derive(Default)]
struct Samples(Vec<Duration>);

impl Samples {
    fn push(&mut self, sample: Duration) {
        self.0.push(sample);
    }

    /// The nearest-rank percentile (`pct` out of 100), by sorted position. Integer arithmetic
    /// throughout — a benchmark harness's own percentile computation should not be the thing that
    /// needs a `clippy::cast_precision_loss` allow.
    fn percentile(&self, pct: usize) -> Duration {
        assert!(!self.0.is_empty(), "no samples collected");
        let mut sorted = self.0.clone();
        sorted.sort_unstable();
        let index = (pct * (sorted.len() - 1)) / 100;
        sorted[index]
    }
}

/// Every operation's samples for one fixture's run.
#[derive(Default)]
struct FixtureSamples {
    open_to_diagnose: Samples,
    edit_to_diagnose: Samples,
    completion: Samples,
    hover: Samples,
    navigate: Samples,
    format: Samples,
    rename: Samples,
}

impl FixtureSamples {
    // The printed table *is* this harness's deliverable (the baseline is transcribed from it
    // into `crates/lilyls/README.md` by hand after a real run) — not incidental debug output.
    #[allow(clippy::print_stdout)]
    fn report(&self, fixture_id: &str) {
        println!("\n=== {fixture_id} ({ITERATIONS} iterations) ===");
        println!("{:<24} {:>8} {:>8} {:>8}", "operation", "p50", "p90", "p99");
        for (name, samples) in [
            ("open -> diagnose", &self.open_to_diagnose),
            ("edit -> diagnose", &self.edit_to_diagnose),
            ("completion", &self.completion),
            ("hover", &self.hover),
            ("navigate (definition)", &self.navigate),
            ("format", &self.format),
            ("rename", &self.rename),
        ] {
            println!(
                "{:<24} {:>7?} {:>7?} {:>7?}",
                name,
                samples.percentile(50),
                samples.percentile(90),
                samples.percentile(99),
            );
        }
    }
}

fn timed<T>(f: impl FnOnce() -> T) -> (T, Duration) {
    let start = Instant::now();
    let result = f();
    (result, start.elapsed())
}

/// Runs the full open→edit→diagnose→complete→hover→navigate→format→rename→close scenario against
/// one fixture's text, `ITERATIONS` times over one real `lilyls-server` process.
fn run_scenario(fixture_id: &str, body: &str) -> FixtureSamples {
    let text = format!("{BENCH_TARGET_PREAMBLE}{body}");
    // An empty temporary directory, not the filesystem root. `did_open` on a file with no
    // enclosing project makes the server adopt the file's *parent* as a manifest-less project and
    // scan it (`lilyls::analysis::ensure_project_for`), so a URI of `file:///name.ly` asked it to
    // index the whole machine — which is what this harness actually did at first, and is
    // why it once sat in `opendir` for twelve minutes. A real editor opens files inside
    // directories; so does this now, and the directory it scans has one file in it.
    let dir = tempfile::tempdir().expect("tempdir");
    // Built through `VfsPath::to_uri`, never by interpolating a path into `file://` by hand. On
    // Windows a temporary directory is `C:\Users\...`, and pasting that after `file://` gives
    // `file://C:\Users\...`, where `C:` lands in the URI's *authority* — not a file URI at all.
    // The server then has nothing to open, publishes no diagnostics, and this test's
    // `expect_notification` waits for a message that is never coming: it sat there for the best
    // part of an hour on Windows before this was found. `to_uri` is the same conversion
    // the product uses, and `crates/lilycore`'s own property tests cover the Windows and UNC
    // shapes it produces.
    let file = dir
        .path()
        .join(format!("{}.ly", fixture_id.replace('/', "-")));
    let uri = VfsPath::new(camino::Utf8Path::from_path(&file).expect("utf8 tmp path"))
        .expect("an absolute temporary path")
        .to_uri();

    let mut client = Client::spawn();
    client.initialize();

    let mut samples = FixtureSamples::default();

    for _ in 0..ITERATIONS {
        let ((), open_latency) = timed(|| {
            client.did_open(&uri, &text);
            let diagnostics = client.expect_notification("textDocument/publishDiagnostics");
            assert!(diagnostics["uri"].is_string());
        });
        samples.open_to_diagnose.push(open_latency);

        let ((), edit_latency) = timed(|| {
            // A small, harmless edit well inside the fixture's own body (past the two-line
            // preamble), matching the edit `crates/lilyls/benches/lilyls.rs` times in-process.
            client.did_change_range(&uri, 2, (12, 0), (12, 0), "% edited\n");
            let diagnostics = client.expect_notification("textDocument/publishDiagnostics");
            assert!(diagnostics["uri"].is_string());
        });
        samples.edit_to_diagnose.push(edit_latency);

        let ((), completion_latency) = timed(|| {
            // No assertion on the result's shape beyond `Client::request` already panicking on an
            // error response — completion legitimately returns an empty list at many positions,
            // and this harness measures latency, not completion quality.
            client.request(
                "textDocument/completion",
                serde_json::json!({
                    "textDocument": {"uri": &uri},
                    "position": {"line": 12, "character": 1},
                }),
            );
        });
        samples.completion.push(completion_latency);

        let (_hover, hover_latency) = timed(|| {
            client.request(
                "textDocument/hover",
                serde_json::json!({
                    "textDocument": {"uri": &uri},
                    "position": {"line": 12, "character": 1},
                }),
            )
        });
        samples.hover.push(hover_latency);

        // Line 1 (0-indexed) is `\lilyforgeBenchTarget`, a real reference to line 0's definition.
        let (definition, navigate_latency) = timed(|| {
            client.request(
                "textDocument/definition",
                serde_json::json!({
                    "textDocument": {"uri": &uri},
                    "position": {"line": 1, "character": 5},
                }),
            )
        });
        assert!(
            !definition.is_null(),
            "definition resolves the bench-target reference"
        );
        samples.navigate.push(navigate_latency);

        let (formatted, format_latency) = timed(|| {
            client.request(
                "textDocument/formatting",
                serde_json::json!({
                    "textDocument": {"uri": &uri},
                    "options": {"tabSize": 2, "insertSpaces": true},
                }),
            )
        });
        assert!(formatted.is_array(), "formatting returns an edit array");
        samples.format.push(format_latency);

        let (renamed, rename_latency) = timed(|| {
            client.request(
                "textDocument/rename",
                serde_json::json!({
                    "textDocument": {"uri": &uri},
                    "position": {"line": 1, "character": 5},
                    "newName": "lilyforgeBenchRenamed",
                }),
            )
        });
        assert!(
            !renamed.is_null(),
            "rename resolves the bench-target reference"
        );
        samples.rename.push(rename_latency);

        client.did_close(&uri);
    }

    client.shutdown_and_wait();
    samples
}

#[test]
fn conformance_and_latency_over_the_large_corpus() {
    let corpus = Corpus::load().expect("the corpus fixtures are generated by `xtask gen-fixtures`");

    for fixture_id in [
        "large/long-file",
        "large/multi-movement",
        "large/dense-orchestral-page",
    ] {
        let fixture = corpus
            .get(fixture_id)
            .unwrap_or_else(|| panic!("{fixture_id} is one of the corpus's three large/ fixtures"));
        let body = fixture.text().expect("a large/ fixture's text is readable");

        let samples = run_scenario(fixture_id, &body);
        samples.report(fixture_id);
    }
}
