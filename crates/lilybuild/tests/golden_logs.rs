// SPDX-License-Identifier: MIT OR Apache-2.0

//! The golden log corpus, captured (never hand-written) by `cargo xtask capture-logs` from real
//! LilyPond 2.24.4 and 2.26.0 invocations. These tests need **no** LilyPond installation — that is
//! the entire point of the corpus — and run on a bare CI runner.
//!
//! # A limitation, stated rather than hidden
//!
//! The corpus stores only the captured log text and its provenance, not the temporary source tree
//! the capture compiled (which `cargo xtask capture-logs` deletes once it has the log). Every test
//! here therefore parses each log against a compilation unit with **no readable source file**:
//! position conversion falls back to `TextRange::empty(ZERO)` rather than a real converted offset,
//! and the "source-echo cross-check" the testing section asks for — comparing the echoed source
//! line's split point against the parsed column — is instead checked directly against the log's
//! own text below, which needs no source file either. What every test here does verify, on real
//! captured output: the parser never panics, the diagnostic *shape* for each corpus entry is
//! right (an error is found where one is expected, none where none is), and `BuildMeta` reports
//! what the log actually said.
//!
//! `docs/CONVENTIONS.md` §10.2(1): a file under `tests/` is its own crate containing nothing
//! shipped, so the test carve-out is written as a crate-level attribute here.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::path::Path;

use lilybuild::parse::{parse_output, ParseContext};
use lilybuild::process::{LogLine, Stream};
use lilycore::vfs::{CaseSensitivity, OsFileSystem, Vfs, VfsPath};
use lilytool::LilyPondVersion;

const CORPUS_ROOT: &str = env!("CARGO_MANIFEST_DIR");

fn corpus_dir() -> std::path::PathBuf {
    Path::new(CORPUS_ROOT).join("tests/logs")
}

/// Every `(version, shape name, log text)` triple in the corpus.
fn all_logs() -> Vec<(String, String, String)> {
    let mut found = Vec::new();
    let Ok(versions) = std::fs::read_dir(corpus_dir()) else {
        return found;
    };
    for version_entry in versions.flatten() {
        if !version_entry.path().is_dir() {
            continue;
        }
        let version = version_entry.file_name().to_string_lossy().into_owned();
        for entry in std::fs::read_dir(version_entry.path())
            .expect("a captured version directory is readable")
        {
            let entry = entry.expect("a directory entry can be read");
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "log") {
                let name = path
                    .file_stem()
                    .expect("a log file has a stem")
                    .to_string_lossy()
                    .into_owned();
                let text = std::fs::read_to_string(&path).expect("the log is readable UTF-8");
                found.push((version.clone(), name, text));
            }
        }
    }
    found
}

/// Turn a captured log's raw text into `LogLine`s exactly as `crate::process::Builder` would
/// assign sequence numbers to them — in the order they appear, since a captured log has already
/// been serialised in arrival order.
fn lines_of(text: &str) -> Vec<LogLine> {
    // The exact marker lines `cargo xtask capture-logs` inserts to separate the two streams —
    // matched in full, not by a `#` prefix, which a bare `#` (Guile's own echo of a `#(...)`
    // expression's opening) would otherwise also match and silently drop.
    const MARKERS: [&str; 2] = ["# --- stdout ---", "# --- stderr ---"];
    text.lines()
        .filter(|line| !MARKERS.contains(line))
        .enumerate()
        .map(|(seq, line)| LogLine {
            seq: seq as u64,
            stream: Stream::Stderr,
            text: line.to_owned(),
        })
        .collect()
}

fn parse(
    text: &str,
) -> (
    Vec<lilycore::diagnostic::Diagnostic>,
    lilybuild::parse::BuildMeta,
) {
    let lines = lines_of(text);
    let mut vfs = Vfs::new(
        std::sync::Arc::new(OsFileSystem),
        CaseSensitivity::default_for_platform(),
    );
    // No real source tree survives capture (see the module documentation), so `entry` is a
    // placeholder id and `known` is empty: every diagnostic in these logs falls back to the
    // "file not readable" path rather than a real converted offset.
    let entry = vfs.file_id(&VfsPath::new("/corpus/entry.ly").unwrap());
    let mut ctx = ParseContext {
        vfs: &mut vfs,
        entry,
        known: BTreeMap::new(),
        lilypond_version: LilyPondVersion::new(2, 26, 0),
    };
    parse_output(&lines, &mut ctx)
}

#[test]
fn the_corpus_exists_and_covers_both_captured_versions() {
    let logs = all_logs();
    assert!(
        !logs.is_empty(),
        "no golden logs found under {}; run `cargo xtask capture-logs` first",
        corpus_dir().display()
    );
    let versions: std::collections::BTreeSet<&str> = logs
        .iter()
        .map(|(version, _, _)| version.as_str())
        .collect();
    assert!(
        versions.len() >= 2,
        "expected at least two captured versions, found {versions:?}"
    );
}

#[test]
fn every_captured_log_parses_without_panicking() {
    for (version, name, text) in all_logs() {
        let (_diagnostics, _meta) = parse(&text);
        let _ = (version, name); // identifies which case, if this test ever needs to fail loudly
    }
}

#[test]
fn a_clean_log_yields_no_diagnostics_in_every_captured_version() {
    for (version, _, text) in all_logs()
        .into_iter()
        .filter(|(_, name, _)| name == "clean")
    {
        let (diagnostics, meta) = parse(&text);
        assert!(diagnostics.is_empty(), "{version}: {diagnostics:#?}");
        assert!(meta.locale_understood, "{version}");
    }
}

#[test]
fn a_syntax_error_log_yields_an_error_and_a_failed_files_summary() {
    for (version, _, text) in all_logs()
        .into_iter()
        .filter(|(_, name, _)| name == "syntax-error")
    {
        let (diagnostics, meta) = parse(&text);
        assert!(
            diagnostics
                .iter()
                .any(|d| d.severity == lilycore::diagnostic::Severity::Error),
            "{version}: {diagnostics:#?}"
        );
        assert!(!meta.failed_files.is_empty(), "{version}");
    }
}

#[test]
fn a_guile_error_log_carries_its_in_procedure_trailer() {
    for (version, _, text) in all_logs()
        .into_iter()
        .filter(|(_, name, _)| name == "guile-error")
    {
        let (diagnostics, _meta) = parse(&text);
        assert!(
            diagnostics
                .iter()
                .any(|d| d.message.contains("In procedure")),
            "{version}: {diagnostics:#?}"
        );
    }
}

#[test]
fn an_unresolved_include_log_carries_its_search_path() {
    for (version, _, text) in all_logs()
        .into_iter()
        .filter(|(_, name, _)| name == "unresolved-include")
    {
        let (diagnostics, _meta) = parse(&text);
        assert!(
            diagnostics
                .iter()
                .any(|d| d.message.contains("search path:")),
            "{version}: {diagnostics:#?}"
        );
    }
}

#[test]
fn an_included_file_diagnostic_names_the_included_file_not_the_entry() {
    for (version, _, text) in all_logs()
        .into_iter()
        .filter(|(_, name, _)| name == "included-file-diagnostic")
    {
        assert!(
            text.contains("part.ily"),
            "{version}: expected the included file's own name in its diagnostic"
        );
        assert!(
            !text
                .lines()
                .any(|line| line.contains("main.ly:") && line.contains("error:")),
            "{version}: the entry point itself must not carry the error"
        );
    }
}

#[test]
fn every_located_diagnostic_s_split_source_echo_agrees_with_its_own_column() {
    // The cross-check the testing section asks for, performed directly against the log's own
    // text: for a `path:line:col: severity: message` line immediately followed by two echo
    // lines, the byte length of the first echo line must equal `col - 1` **when the line is pure
    // ASCII** — which every located diagnostic in this corpus's non-Unicode shapes is. The
    // Unicode-column shapes (`astral-plane`) are checked in `crate::parse`'s own unit tests
    // against a real `Text`, where code-point counting can be verified exactly; comparing byte
    // lengths against a code-point column would fail there by construction, which is the whole
    // point of §6.1.
    for (version, name, text) in all_logs() {
        if name == "astral-plane" {
            continue;
        }
        let lines: Vec<&str> = text.lines().collect();
        for (index, line) in lines.iter().enumerate() {
            let Some((location, _rest)) = line
                .split_once(": error: ")
                .or_else(|| line.split_once(": warning: "))
            else {
                continue;
            };
            let mut parts = location.rsplitn(3, ':');
            let Some(col) = parts.next().and_then(|c| c.parse::<usize>().ok()) else {
                continue;
            };
            // An unresolved include inserts its parenthesised search path between the
            // diagnostic and its split source echo; skip it to reach the real echo line.
            let echo_at = if lines
                .get(index + 1)
                .is_some_and(|line| line.starts_with("(search path:"))
            {
                index + 2
            } else {
                index + 1
            };
            let Some(echo) = lines.get(echo_at) else {
                continue;
            };
            if !echo.is_ascii() {
                continue;
            }
            assert_eq!(
                echo.len(),
                col - 1,
                "{version}/{name}: echo {echo:?} does not split at column {col}"
            );
        }
    }
}
