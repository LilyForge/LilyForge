// SPDX-License-Identifier: MIT OR Apache-2.0

//! `AnalysisHost`/`Snapshot` — inputs, memoisation, cancellation, and ADR-0003's "rogue query"
//! discipline demonstration.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::{Arc, Mutex};
use std::time::Instant;

use lilycore::cancel::CancellationToken;
use lilycore::id::FileId;
use lilycore::span::{TextRange, TextSize};
use lilycore::text::{Text, TextEdit, TextEdits};
use lilyparse::ast::{AstNode, MarkupCommandCall};
use lilyparse::builtins::BuiltinDbVersion;
use lilyparse::db::{AnalysisHost, HostError};
use lilyparse::syntax::SyntaxNode;

/// The lone `\bold` [`MarkupCommandCall`] in `root`, or panics — every test below that uses this
/// builds its own source with exactly one, so a missing match is this test's own setup being
/// wrong, not a case worth a graceful `Option`.
fn find_bold_call(root: &SyntaxNode) -> MarkupCommandCall {
    root.descendants()
        .find_map(MarkupCommandCall::cast)
        .filter(|call| call.name().is_some_and(|name| name.text() == "\\bold"))
        .expect("the source under test always has exactly one \\bold call")
}

fn file(raw: u32) -> FileId {
    FileId::from_raw(raw)
}

#[test]
fn a_freshly_set_file_parses_and_round_trips_through_a_snapshot() {
    let mut host = AnalysisHost::new();
    let f = file(0);
    host.set_file_text(
        f,
        Text::from_str("\\version \"2.24.0\"\nmusic = { c4 d4 e4 }\n").unwrap(),
    );

    let snapshot = host.snapshot();
    let token = CancellationToken::new();
    let parse = snapshot
        .parse(f, &token)
        .expect("a known file always parses");

    assert_eq!(
        parse.syntax().text(),
        "\\version \"2.24.0\"\nmusic = { c4 d4 e4 }\n"
    );
}

#[test]
fn an_unknown_file_returns_none_rather_than_panicking() {
    let host = AnalysisHost::new();
    let snapshot = host.snapshot();
    let token = CancellationToken::new();

    assert!(snapshot.parse(file(0), &token).is_none());
    assert!(snapshot.directives(file(0), &token).is_none());
    assert_eq!(snapshot.include_edges(file(0), &token), None);
}

#[test]
fn apply_edit_on_an_unknown_file_reports_host_error() {
    let mut host = AnalysisHost::new();
    let edits = TextEdits::new(vec![TextEdit::new(
        TextRange::new(TextSize::new(0), TextSize::new(0)).unwrap(),
        "x",
    )])
    .unwrap();

    let result = host.apply_edit(file(0), &edits);
    assert!(matches!(result, Err(HostError::UnknownFile { file: f }) if f == file(0)));
}

#[test]
fn apply_edit_out_of_bounds_propagates_the_original_core_error_and_changes_nothing() {
    let mut host = AnalysisHost::new();
    let f = file(0);
    host.set_file_text(f, Text::from_str("c4 d4").unwrap());

    let bogus = TextEdits::new(vec![TextEdit::new(
        TextRange::new(TextSize::new(100), TextSize::new(100)).unwrap(),
        "x",
    )])
    .unwrap();

    let err = host
        .apply_edit(f, &bogus)
        .expect_err("an out-of-bounds edit must be rejected");
    assert!(
        matches!(
            err,
            HostError::Edit(lilycore::error::CoreError::EditOutOfBounds { .. })
        ),
        "the original CoreError detail must survive, not an opaque wrapper: got {err:?}"
    );

    // The rejected edit must leave the host's input untouched.
    let snapshot = host.snapshot();
    let token = CancellationToken::new();
    let parse = snapshot.parse(f, &token).unwrap();
    assert_eq!(parse.syntax().text(), "c4 d4");
}

#[test]
fn apply_edit_incrementally_reaches_the_same_text_as_a_fresh_parse_of_the_edited_source() {
    let mut host = AnalysisHost::new();
    let f = file(0);
    let original = "\\version \"2.24.0\"\nmusic = { c4 d4 e4 }\n";
    host.set_file_text(f, Text::from_str(original).unwrap());

    // Force the host to memoise a baseline parse before the edit, exactly like a real editor
    // session that renders the file once before the user types.
    let token = CancellationToken::new();
    let _ = host.snapshot().parse(f, &token);

    let edits = TextEdits::new(vec![TextEdit::new(
        TextRange::new(TextSize::new(36), TextSize::new(36)).unwrap(),
        " fis4",
    )])
    .unwrap();
    host.apply_edit(f, &edits).expect("a valid edit must apply");

    let expected = "\\version \"2.24.0\"\nmusic = { c4 d4 e4 fis4 }\n";
    let snapshot = host.snapshot();
    let incremental = snapshot.parse(f, &token).unwrap();
    let scratch = lilyparse::parser::parse(&Text::from_str(expected).unwrap());

    assert_eq!(incremental.syntax().text(), expected);
    assert_eq!(
        incremental.syntax().text(),
        scratch.syntax().text(),
        "AnalysisHost::apply_edit must reach the same text as a from-scratch parse"
    );
}

#[test]
fn a_snapshot_never_observes_a_later_edit() {
    let mut host = AnalysisHost::new();
    let f = file(0);
    host.set_file_text(f, Text::from_str("c4 d4 e4").unwrap());

    let before = host.snapshot();
    host.set_file_text(f, Text::from_str("totally different text").unwrap());
    let after = host.snapshot();

    let token = CancellationToken::new();
    assert_eq!(before.parse(f, &token).unwrap().syntax().text(), "c4 d4 e4");
    assert_eq!(
        after.parse(f, &token).unwrap().syntax().text(),
        "totally different text"
    );
}

#[test]
fn set_include_resolution_is_reflected_in_include_edges() {
    let mut host = AnalysisHost::new();
    let a = file(0);
    let b = file(1);
    host.set_file_text(a, Text::from_str("\\include \"b.ly\"\n").unwrap());
    host.set_file_text(b, Text::from_str("\\version \"2.24.0\"\n").unwrap());

    let token = CancellationToken::new();

    // Before resolution: the site exists, but resolves to nothing.
    let snapshot = host.snapshot();
    assert_eq!(snapshot.include_edges(a, &token), Some(vec![(0, None)]));

    host.set_include_resolution(a, 0, Some(b));
    let snapshot = host.snapshot();
    assert_eq!(snapshot.include_edges(a, &token), Some(vec![(0, Some(b))]));
}

#[test]
fn compilation_unit_closure_follows_resolved_includes_and_survives_a_cycle() {
    let mut host = AnalysisHost::new();
    let a = file(0);
    let b = file(1);
    let c = file(2);

    host.set_file_text(a, Text::from_str("\\include \"b.ly\"\n").unwrap());
    host.set_file_text(b, Text::from_str("\\include \"c.ly\"\n").unwrap());
    // `c` includes `a` right back — a cycle the closure must not loop on forever.
    host.set_file_text(c, Text::from_str("\\include \"a.ly\"\n").unwrap());

    host.set_include_resolution(a, 0, Some(b));
    host.set_include_resolution(b, 0, Some(c));
    host.set_include_resolution(c, 0, Some(a));

    let snapshot = host.snapshot();
    let token = CancellationToken::new();
    let mut closure = snapshot
        .compilation_unit_closure(a, &token)
        .expect("an uncancelled walk over a small, cyclic closure must complete");
    closure.sort_by_key(|f| f.as_raw());

    assert_eq!(closure, vec![a, b, c]);
}

#[test]
fn compilation_unit_closure_ignores_unresolved_and_absent_include_sites() {
    let mut host = AnalysisHost::new();
    let a = file(0);
    host.set_file_text(
        a,
        Text::from_str("\\include \"missing.ly\"\nmusic = { c4 }\n").unwrap(),
    );
    // Deliberately never calling `set_include_resolution`: the site stays unresolved.

    let snapshot = host.snapshot();
    let token = CancellationToken::new();
    let closure = snapshot.compilation_unit_closure(a, &token).unwrap();

    assert_eq!(closure, vec![a]);
}

#[test]
fn a_query_given_an_already_cancelled_token_returns_none() {
    let mut host = AnalysisHost::new();
    let f = file(0);
    host.set_file_text(f, Text::from_str("c4 d4 e4").unwrap());

    let snapshot = host.snapshot();
    let cancelled = CancellationToken::new();
    cancelled.cancel();

    assert!(snapshot.parse(f, &cancelled).is_none());
    assert!(snapshot.directives(f, &cancelled).is_none());
    assert_eq!(snapshot.include_edges(f, &cancelled), None);
    assert_eq!(snapshot.compilation_unit_closure(f, &cancelled), None);
}

/// AC-3's explicit demonstration for a multi-file query: a `compilation_unit_closure` walk over a
/// closure large enough that actually completing it takes measurable time, given an
/// already-cancelled token, must return promptly rather than walking the whole thing first. Proved
/// by relative timing (cancelled vs. a real, uncancelled walk of the same closure) rather than an
/// absolute threshold, so this is not sensitive to how fast the machine running it happens to be.
#[test]
fn compilation_unit_closure_with_an_already_cancelled_token_does_not_walk_a_large_closure() {
    const CHAIN_LEN: u32 = 20_000;

    let mut host = AnalysisHost::new();
    for i in 0..CHAIN_LEN {
        let f = file(i);
        let text = if i + 1 < CHAIN_LEN {
            format!("\\include \"{}.ly\"\n", i + 1)
        } else {
            "\\version \"2.24.0\"\n".to_string()
        };
        host.set_file_text(f, Text::from_str(&text).unwrap());
        if i + 1 < CHAIN_LEN {
            host.set_include_resolution(f, 0, Some(file(i + 1)));
        }
    }

    let snapshot = host.snapshot();

    let live = CancellationToken::new();
    let start = Instant::now();
    let full = snapshot
        .compilation_unit_closure(file(0), &live)
        .expect("an uncancelled walk over the whole chain must complete");
    let full_elapsed = start.elapsed();
    assert_eq!(full.len(), CHAIN_LEN as usize);

    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let start = Instant::now();
    let result = snapshot.compilation_unit_closure(file(0), &cancelled);
    let cancelled_elapsed = start.elapsed();

    assert_eq!(result, None);
    assert!(
        cancelled_elapsed < full_elapsed,
        "a cancelled closure walk ({cancelled_elapsed:?}) must not take as long as a full one \
         ({full_elapsed:?}) — it must return before visiting any file"
    );
}

/// The "rogue query" discipline demonstration: a hand-written, **test-only** query that reads a
/// value captured from outside `AnalysisHost`'s tracked inputs, instead of going through
/// `set_file_text` like every real query here does. This is exactly the mistake ADR-0003 warns is
/// silently wrong until the value changes — not shipped as a capability, but written once so a
/// future contributor can see the failure mode instead of taking the module documentation's warning
/// on faith. Contrast this test with
/// `apply_edit_incrementally_reaches_the_same_text_as_a_fresh_parse_of_the_edited_source` and
/// `a_snapshot_never_observes_a_later_edit` above: those go through the tracked-input mechanism and
/// always see the latest value.
#[test]
fn a_rogue_query_reading_outside_tracked_inputs_serves_a_stale_result() {
    // The untracked "external" value a rogue query reads directly — a `thread_local`, a global, a
    // direct filesystem read would all play the same role `outside_the_engine` plays here.
    let outside_the_engine = Arc::new(Mutex::new("first version".to_string()));
    let rogue_cache: Mutex<Option<usize>> = Mutex::new(None);

    // A "query" that memoises correctly but depends on the wrong thing: `outside_the_engine`
    // rather than anything `AnalysisHost` tracks.
    let rogue_query = |source: &Arc<Mutex<String>>| -> usize {
        let mut cache = rogue_cache.lock().unwrap();
        if let Some(len) = *cache {
            return len;
        }
        let len = source.lock().unwrap().len();
        *cache = Some(len);
        len
    };

    let first = rogue_query(&outside_the_engine);

    // Change the value for real, exactly the way a genuine edit would.
    let updated = "a much longer second version, deliberately different in length";
    *outside_the_engine.lock().unwrap() = updated.to_string();

    let second = rogue_query(&outside_the_engine);
    assert_eq!(
        second, first,
        "the rogue query is stale by construction: it never re-reads its untracked source, which \
         is exactly ADR-0003's warned-about failure mode"
    );
    assert_ne!(
        second,
        updated.len(),
        "and the stale value it serves is provably wrong, not merely different"
    );

    // A real query over the same kind of change, going through `AnalysisHost`, does not share the
    // rogue query's mistake.
    let mut host = AnalysisHost::new();
    let f = file(0);
    host.set_file_text(f, Text::from_str("first version").unwrap());
    let token = CancellationToken::new();
    let first_real = host.snapshot().parse(f, &token).unwrap().syntax().text();

    host.set_file_text(f, Text::from_str(updated).unwrap());
    let second_real = host.snapshot().parse(f, &token).unwrap().syntax().text();

    assert_ne!(
        first_real, second_real,
        "a real query always observes the latest tracked input"
    );
    assert_eq!(second_real, updated);
}

// -------------------------------------------------------------------------------------------
// `AnalysisHost::set_builtin_db_version` (`lilyls`'s fix for the gap `crate::db::queries`'s
// own `compute_parse` documentation and `crates/lilyls/src/siginfo.rs`'s module documentation
// both name): without it, a markup command's argument is never attached as a real child of its
// `MarkupCommandCall` — `crate::parser::markup::Parser::markup_arity`'s honest fallback with no
// `BuiltinDb` at all. These tests prove both the "still off by default" claim and the fix, at
// both of `AnalysisHost`'s "no previous parse yet" cold-start paths.
// -------------------------------------------------------------------------------------------

const MARKUP_SOURCE: &str = "\\markup \\bold \"hi\"\n";

#[test]
fn without_set_builtin_db_version_a_markup_commands_argument_is_never_attached() {
    let mut host = AnalysisHost::new();
    let f = file(0);
    host.set_file_text(f, Text::from_str(MARKUP_SOURCE).unwrap());

    let token = CancellationToken::new();
    let parse = host.snapshot().parse(f, &token).unwrap();
    let call = find_bold_call(&parse.syntax());
    assert_eq!(
        call.arguments().count(),
        0,
        "unchanged, honest-fallback behaviour when no version was ever set"
    );
}

#[test]
fn set_builtin_db_version_attaches_a_markup_commands_argument_through_snapshot_parse() {
    let mut host = AnalysisHost::new();
    host.set_builtin_db_version(BuiltinDbVersion::new(2, 26, 0));
    let f = file(0);
    host.set_file_text(f, Text::from_str(MARKUP_SOURCE).unwrap());

    // No `apply_edit` call in between `set_file_text` and this `snapshot().parse(...)` — this
    // specifically exercises `Snapshot::parse`'s own cache-miss path into `compute_parse`, the
    // exact seam this method was added to feed.
    let token = CancellationToken::new();
    let parse = host.snapshot().parse(f, &token).unwrap();
    let call = find_bold_call(&parse.syntax());
    assert_eq!(
        call.arguments().count(),
        1,
        "\"hi\" must be a real child of the \\bold call once a builtin db version is set"
    );
}

#[test]
fn set_builtin_db_version_also_covers_apply_edits_own_baseline_fallback() {
    // A second, unrelated top-level construct after the markup one, edited well inside itself —
    // `crate::incremental::reparse`'s own descent finds this second construct's range contains
    // the edit and the first (markup) construct's does not, so it splices only the second
    // construct and reuses the first's green subtree by identity, completely untouched. This is
    // what isolates *this* test's claim (the baseline parse `apply_edit` establishes when nothing
    // is cached is builtin-db-aware) from `reparse`'s own separate, deliberately un-fixed
    // behaviour when an edit's own reentry/escalation path re-parses a markup construct directly
    // (see `crate::parser::reentry::reparse_one`'s own documentation) — an edit *inside* the
    // markup construct itself would exercise that other, intentionally out-of-scope path instead,
    // and is not what this test is proving.
    let source = format!("{MARKUP_SOURCE}{{ c4 d4 }}\n");
    let mut host = AnalysisHost::new();
    host.set_builtin_db_version(BuiltinDbVersion::new(2, 26, 0));
    let f = file(0);
    host.set_file_text(f, Text::from_str(&source).unwrap());

    // Immediately `apply_edit`, with no intervening `snapshot().parse(...)` — this forces
    // `apply_edit`'s own "no cached parse yet" fallback to establish the baseline `Parse` that
    // `reparse` then splices, rather than going through `Snapshot::parse` at all.
    let insert_at = TextSize::new(u32::try_from(source.find("d4").unwrap()).unwrap());
    let edits = TextEdits::new(vec![TextEdit::new(
        TextRange::new(insert_at, insert_at).unwrap(),
        "e4 ",
    )])
    .unwrap();
    host.apply_edit(f, &edits).expect("a valid edit must apply");

    let token = CancellationToken::new();
    let parse = host.snapshot().parse(f, &token).unwrap();
    assert!(
        parse.syntax().text().contains("e4 d4"),
        "the edit itself must have taken effect: {}",
        parse.syntax().text()
    );
    let call = find_bold_call(&parse.syntax());
    assert_eq!(
        call.arguments().count(),
        1,
        "the baseline parse apply_edit establishes when nothing was cached must also be \
         builtin-db-aware"
    );
}

#[test]
fn once_reverted_by_an_escalated_reparse_a_file_stays_builtin_less_until_set_file_text_again() {
    // Same two-construct source as the test above, but this time the edit is chosen to escalate
    // `reparse` all the way to a full, builtin-less `parse` (landing in the trailing trivia after
    // the last top-level construct, past every construct's own range) — proving the reverted
    // state is not self-healing: a *second*, harmless edit afterwards, well inside a construct
    // this time, still reports the markup argument as unattached, because `apply_edit` reused the
    // now-stale cached `Parse` as its own baseline rather than re-establishing one.
    let source = format!("{MARKUP_SOURCE}{{ c4 d4 }}\n");
    let mut host = AnalysisHost::new();
    host.set_builtin_db_version(BuiltinDbVersion::new(2, 26, 0));
    let f = file(0);
    host.set_file_text(f, Text::from_str(&source).unwrap());

    let trailing = TextSize::new(u32::try_from(source.len()).unwrap());
    let escalating_edit = TextEdits::new(vec![TextEdit::new(
        TextRange::new(trailing, trailing).unwrap(),
        "",
    )])
    .unwrap();
    host.apply_edit(f, &escalating_edit)
        .expect("a valid edit must apply");

    let token = CancellationToken::new();
    let reverted = host.snapshot().parse(f, &token).unwrap();
    assert_eq!(
        find_bold_call(&reverted.syntax()).arguments().count(),
        0,
        "the escalated reparse above must have reverted the whole tree to builtin-less"
    );

    // A second, harmless edit, this time well inside the second construct — the kind of edit
    // that reuses the cached `Parse` as `apply_edit`'s own baseline, exactly as the previous test
    // proved a *first* edit does.
    let source_after_first_edit = reverted.syntax().text();
    let insert_at =
        TextSize::new(u32::try_from(source_after_first_edit.find("d4").unwrap()).unwrap());
    let second_edit = TextEdits::new(vec![TextEdit::new(
        TextRange::new(insert_at, insert_at).unwrap(),
        "e4 ",
    )])
    .unwrap();
    host.apply_edit(f, &second_edit)
        .expect("a valid edit must apply");

    let still_reverted = host.snapshot().parse(f, &token).unwrap();
    assert_eq!(
        find_bold_call(&still_reverted.syntax()).arguments().count(),
        0,
        "the reverted state does not self-heal on a later, unrelated edit"
    );

    // Only a fresh `set_file_text` (a real cold start) re-establishes it.
    host.set_file_text(f, Text::from_str(&source).unwrap());
    let healed = host.snapshot().parse(f, &token).unwrap();
    assert_eq!(
        find_bold_call(&healed.syntax()).arguments().count(),
        1,
        "set_file_text forces a real cold start, which re-attaches the argument"
    );
}
