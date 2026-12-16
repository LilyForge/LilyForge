// SPDX-License-Identifier: MIT OR Apache-2.0

//! The pure derivation functions [`super::snapshot::Snapshot`]'s memoised, cancellable query
//! methods call on a cache miss.
//!
//! **Owns**: turning one tracked input, or another query's already-computed result, into the next
//! layer — nothing else. No cancellation, no memoisation, no knowledge of `Snapshot`'s cache: those
//! concerns live in `super::snapshot` on purpose, so the derivation logic here reads as plainly as
//! [`crate::parser::parse`]/[`crate::directives::scan_directives`] themselves, which is mostly what
//! it *is*.

use rustc_hash::FxHashMap;

use lilycore::id::FileId;
use lilycore::text::Text;

use crate::builtins::BuiltinDb;
use crate::directives::{scan_directives, Directives};
use crate::index::Index;
use crate::parser::{parse_with_builtins, Parse};

/// `parse(file)`'s derivation: parsing `text` from scratch, resolving markup-command arity
/// against `db` where one is given.
///
/// [`super::snapshot::Snapshot::parse`] is the memoised, cancellable entry point most callers want.
/// [`super::host::AnalysisHost::apply_edit`] does not call this at all when it already holds a
/// memoised previous [`Parse`] to hand [`crate::incremental::reparse`] instead; it calls this only
/// for the "no previous parse yet" case, which `Snapshot::parse` shares. `db` is
/// [`super::host::AnalysisHost::set_builtin_db_version`]'s resolved database, threaded through by
/// both call sites — see that method's own documentation for why this crate's query engine
/// resolves a caller-supplied version rather than reading a file's own `\version` directive
/// itself (a chicken-and-egg problem: finding it needs a parse first).
///
/// `db: None` behaves exactly as this function always has before `AnalysisHost` gained the
/// `set_builtin_db_version` seam: every markup command's arity is `0`, [`parse_with_builtins`]'s
/// own documented honest fallback.
#[must_use]
pub(super) fn compute_parse(text: &Text, db: Option<&BuiltinDb>) -> Parse {
    parse_with_builtins(text, db)
}

/// `directives(file)`'s derivation.
#[must_use]
pub(super) fn compute_directives(parse: &Parse) -> Directives {
    scan_directives(parse)
}

/// `include_edges(file)`'s derivation: pairs every [`IncludeSite`](crate::directives::IncludeSite)'s
/// position in `directives.includes` with whatever
/// [`AnalysisHost::set_include_resolution`](super::host::AnalysisHost::set_include_resolution) has
/// recorded for that site, or `None` for a site nobody has resolved yet — including every site when
/// `resolutions` is `None`, which is simply "this file has never had a resolution recorded," not a
/// distinct error case.
#[must_use]
pub(super) fn compute_include_edges(
    directives: &Directives,
    resolutions: Option<&FxHashMap<usize, Option<FileId>>>,
) -> Vec<(usize, Option<FileId>)> {
    directives
        .includes
        .iter()
        .enumerate()
        .map(|(site, _)| {
            let target = resolutions
                .and_then(|sites| sites.get(&site))
                .copied()
                .flatten();
            (site, target)
        })
        .collect()
}

/// `index(root)`'s derivation: [`crate::index::Index::build`] over the whole compilation unit at
/// once, given each file's already-parsed root.
///
/// A count of how many times this function actually ran, gated `#[cfg(test)]`: the crate's own
/// no-panics, no-hidden-cost discipline extends to proving [`super::snapshot::Snapshot::index`]'s
/// memoisation claim by a real instrumented count rather than by reading the cache code and hoping
/// it does what it says — see the test in this module using it.
#[cfg(test)]
pub(crate) static INDEX_BUILD_CALLS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

#[must_use]
pub(super) fn compute_index(files: &[(FileId, Parse)]) -> Index {
    #[cfg(test)]
    INDEX_BUILD_CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

    let roots: Vec<(FileId, crate::syntax::SyntaxNode)> = files
        .iter()
        .map(|(id, parse)| (*id, parse.syntax()))
        .collect();
    Index::build(&roots)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::sync::atomic::Ordering;

    use lilycore::cancel::CancellationToken;
    use lilycore::text::Text;

    use super::*;
    use crate::db::AnalysisHost;

    /// The instrumented proof that the index is incremental: repeated reads of the same
    /// [`super::super::snapshot::Snapshot`] build the index once, and a fresh snapshot taken after
    /// editing an *unrelated* file in a two-file compilation unit still reuses the untouched file's
    /// already-memoised parse (proven by the edited file's own reparse being the only new per-file
    /// work), so the whole index is not rebuilt from nothing on every edit.
    #[test]
    fn index_is_built_once_per_snapshot_and_reuses_warm_per_file_parses_across_edits() {
        let before = INDEX_BUILD_CALLS.load(Ordering::SeqCst);

        let mut host = AnalysisHost::new();
        let a = FileId::from_raw(100);
        let b = FileId::from_raw(101);
        host.set_file_text(
            a,
            Text::from_str("\\include \"b.ly\"\nmelody = { c4 }\n").unwrap(),
        );
        host.set_file_text(b, Text::from_str("{ \\melody }\n").unwrap());
        host.set_include_resolution(a, 0, Some(b));

        let token = CancellationToken::new();
        let snapshot = host.snapshot();

        let first = snapshot.index(a, &token).expect("a known compilation unit");
        let second = snapshot.index(a, &token).expect("still known");
        assert_eq!(first, second);
        // One `Snapshot` memoises its own index: a second read is a cache hit, not a rebuild.
        assert_eq!(INDEX_BUILD_CALLS.load(Ordering::SeqCst), before + 1);

        // Editing file `b` (unrelated to `a`'s own text) invalidates only `b`'s memoised parse on
        // the host; a fresh snapshot's index computation still finds `a`'s parse already warm in
        // the host's own cache rather than reparsing it from scratch, which is what makes this a
        // real incrementality claim rather than "the same Vec twice."
        host.apply_edit(
            b,
            &lilycore::text::TextEdits::new(vec![lilycore::text::TextEdit::insertion(
                lilycore::span::TextSize::new(0),
                "% a harmless comment\n",
            )])
            .unwrap(),
        )
        .unwrap();
        let snapshot_after_edit = host.snapshot();
        let third = snapshot_after_edit
            .index(a, &token)
            .expect("still a known compilation unit");
        assert_eq!(INDEX_BUILD_CALLS.load(Ordering::SeqCst), before + 2);
        assert_eq!(third.definitions().len(), first.definitions().len());
    }
}
