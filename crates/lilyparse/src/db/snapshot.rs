// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`Snapshot`]: an immutable, point-in-time view of an
//! [`AnalysisHost`](super::host::AnalysisHost)'s tracked inputs, safe to query while the host
//! continues to accept edits.
//!
//! **Owns**: [`Snapshot`] and its own private memoisation cache.
//!
//! # Concurrency
//!
//! A `Snapshot` never mutates the inputs it was built from —
//! [`AnalysisHost::snapshot`](super::host::AnalysisHost::snapshot) hands it its own copy of every
//! input map, so a later `set_file_text`/`apply_edit`/`set_include_resolution` call on the host
//! cannot change what a `Snapshot` taken before it sees. Its query methods take `&self`, not
//! `&mut self`, so the same `Snapshot` can be queried from more than one thread at once; the
//! private cache that makes repeated queries cheap is behind a [`Mutex`], not a
//! [`RefCell`](std::cell::RefCell), for exactly that reason. This crate has no `async fn` anywhere
//! (the crate rustdoc's *Persistence, concurrency* section), so "no lock held across an await
//! point" (`docs/ARCHITECTURE.md` §8) is satisfied trivially: nothing here ever awaits.

use std::sync::Mutex;

use rustc_hash::{FxHashMap, FxHashSet};

use lilycore::cancel::CancellationToken;
use lilycore::id::FileId;
use lilycore::text::Text;

use crate::directives::Directives;
use crate::index::Index;
use crate::parser::Parse;

use super::queries;

/// This snapshot's own memoised query results, seeded from whatever the issuing
/// [`AnalysisHost`](super::host::AnalysisHost) had already computed and grown lazily from there.
/// Never shared with the host or with any other `Snapshot` — see [`Snapshot`]'s own documentation.
#[derive(Debug, Default)]
struct Cache {
    parse: FxHashMap<FileId, Parse>,
    directives: FxHashMap<FileId, Directives>,
    include_edges: FxHashMap<FileId, Vec<(usize, Option<FileId>)>>,
    /// Keyed by the compilation unit's root [`FileId`] — an [`Index`] is a property of the whole
    /// unit, not of one file, matching [`Snapshot::compilation_unit_closure`]'s own keying.
    index: FxHashMap<FileId, Index>,
}

/// An immutable view of [`AnalysisHost`](super::host::AnalysisHost)'s tracked inputs, plus a
/// private cache that memoises each query the first time this particular snapshot computes it.
///
/// # What "memoised" means for a `Snapshot`
///
/// [`parse`](Self::parse) is seeded from the host's own cache at the moment
/// [`AnalysisHost::snapshot`](super::host::AnalysisHost::snapshot) was called — a "warm" snapshot,
/// in this crate's *Performance* table, is one taken after the host (or an earlier snapshot) has
/// already parsed the files a caller is about to ask about. Whatever is not pre-seeded —
/// `parse` for a file the host never queried, and `directives`/`include_edges` always, since the
/// host does not memoise either itself — is computed on first read and cached here for the rest of
/// this snapshot's lifetime, so a caller that reads the same file's directives twice through one
/// `Snapshot` pays for the scan once, and so [`directives`](Self::directives)'s own call into
/// [`parse`](Self::parse) never repeats work [`parse`](Self::parse) already did for this snapshot.
#[derive(Debug)]
pub struct Snapshot {
    files: FxHashMap<FileId, Text>,
    resolutions: FxHashMap<FileId, FxHashMap<usize, Option<FileId>>>,
    cache: Mutex<Cache>,
    /// The issuing [`AnalysisHost`](super::host::AnalysisHost)'s
    /// [`builtin_db`](super::host::AnalysisHost::set_builtin_db_version), carried forward so a
    /// cache-miss [`parse`](Self::parse) resolves markup-command arity exactly as the host would
    /// have — see that method's own documentation for what this does and does not cover.
    builtin_db: Option<&'static crate::builtins::BuiltinDb>,
}

impl Snapshot {
    /// Builds a snapshot from an [`AnalysisHost`](super::host::AnalysisHost)'s current input maps
    /// and its memoised parse cache — `pub(super)` because the only correct way to obtain a
    /// `Snapshot` is [`AnalysisHost::snapshot`](super::host::AnalysisHost::snapshot), which is what
    /// guarantees these maps are a real, self-consistent point in time rather than an arbitrary
    /// combination a caller assembled by hand.
    pub(super) fn new(
        files: FxHashMap<FileId, Text>,
        resolutions: FxHashMap<FileId, FxHashMap<usize, Option<FileId>>>,
        parse_cache: FxHashMap<FileId, Parse>,
        builtin_db: Option<&'static crate::builtins::BuiltinDb>,
    ) -> Self {
        Self {
            files,
            resolutions,
            cache: Mutex::new(Cache {
                parse: parse_cache,
                ..Cache::default()
            }),
            builtin_db,
        }
    }

    /// `file`'s parse tree, or `None` if `token` is already cancelled or `file` is not one this
    /// snapshot knows about.
    ///
    /// Checks `token` once, at entry — this query does no per-file looping of its own, so that is
    /// the query's one natural checkpoint (`lilycore::cancel`'s discipline: "check at loop heads,
    /// not at leaves").
    #[must_use]
    pub fn parse(&self, file: FileId, token: &CancellationToken) -> Option<Parse> {
        token.check().ok()?;
        if let Some(cached) = self.with_cache(|c| c.parse.get(&file).cloned()) {
            return Some(cached);
        }
        let text = self.files.get(&file)?;
        let result = queries::compute_parse(text, self.builtin_db);
        self.with_cache(|c| c.parse.insert(file, result.clone()));
        Some(result)
    }

    /// `file`'s `\version`/`\include` directives, or `None` under the same conditions as
    /// [`parse`](Self::parse) (whose result this is derived from).
    #[must_use]
    pub fn directives(&self, file: FileId, token: &CancellationToken) -> Option<Directives> {
        token.check().ok()?;
        if let Some(cached) = self.with_cache(|c| c.directives.get(&file).cloned()) {
            return Some(cached);
        }
        let parse = self.parse(file, token)?;
        let result = queries::compute_directives(&parse);
        self.with_cache(|c| c.directives.insert(file, result.clone()));
        Some(result)
    }

    /// Every `\include` site in `file`, paired with whatever
    /// [`AnalysisHost::set_include_resolution`](super::host::AnalysisHost::set_include_resolution)
    /// recorded for it (`None` for a site nobody has resolved), or `None` under the same conditions
    /// as [`directives`](Self::directives).
    #[must_use]
    pub fn include_edges(
        &self,
        file: FileId,
        token: &CancellationToken,
    ) -> Option<Vec<(usize, Option<FileId>)>> {
        token.check().ok()?;
        if let Some(cached) = self.with_cache(|c| c.include_edges.get(&file).cloned()) {
            return Some(cached);
        }
        let directives = self.directives(file, token)?;
        let result = queries::compute_include_edges(&directives, self.resolutions.get(&file));
        self.with_cache(|c| c.include_edges.insert(file, result.clone()));
        Some(result)
    }

    /// The transitive closure of files reachable from `root` through
    /// [`include_edges`](Self::include_edges) — a resolved site with no target (`None`) is simply
    /// not followed — in the order they were first reached, `root` included.
    ///
    /// Not itself memoised (see the `db` module documentation for why a fresh traversal over
    /// already-warm per-file caches meets its performance target without one): every file on the
    /// path is checked against `token` once per visit, per this crate's minimum cancellation
    /// granularity for a multi-file query, so a snapshot superseded by a new edit mid-walk unwinds
    /// promptly instead of finishing a closure nobody will read. Per the cancellation discipline's
    /// rule against publishing partial state, the closure being built is local to this call; `None`
    /// is returned instead of whatever had been visited so far, never a truncated `Vec`.
    #[must_use]
    pub fn compilation_unit_closure(
        &self,
        root: FileId,
        token: &CancellationToken,
    ) -> Option<Vec<FileId>> {
        token.check().ok()?;
        let mut visited = FxHashSet::default();
        let mut order = Vec::new();
        let mut pending = vec![root];

        while let Some(file) = pending.pop() {
            token.check().ok()?;
            if !visited.insert(file) {
                continue;
            }
            order.push(file);
            let edges = self.include_edges(file, token)?;
            for (_, target) in edges {
                if let Some(target) = target {
                    if !visited.contains(&target) {
                        pending.push(target);
                    }
                }
            }
        }

        Some(order)
    }

    /// The cross-file definitions/references index for the compilation unit rooted at `root`, or
    /// `None` under the same conditions as
    /// [`compilation_unit_closure`](Self::compilation_unit_closure) (whose result this is built
    /// from).
    ///
    /// Memoised per `root` for the lifetime of this `Snapshot`, exactly like every other query
    /// here: a second call with the same `root` on the same snapshot is a cache hit. Building it
    /// walks [`parse`](Self::parse) for every file in the closure, which is itself memoised — so a
    /// snapshot taken after the host has already parsed every file in the unit builds the index
    /// without reparsing any of them.
    #[must_use]
    pub fn index(&self, root: FileId, token: &CancellationToken) -> Option<Index> {
        token.check().ok()?;
        if let Some(cached) = self.with_cache(|c| c.index.get(&root).cloned()) {
            return Some(cached);
        }
        let closure = self.compilation_unit_closure(root, token)?;
        let mut files = Vec::with_capacity(closure.len());
        for file in closure {
            token.check().ok()?;
            files.push((file, self.parse(file, token)?));
        }
        let result = queries::compute_index(&files);
        self.with_cache(|c| c.index.insert(root, result.clone()));
        Some(result)
    }

    /// Locks [`Snapshot`]'s own cache for the duration of `f`, recovering a poisoned lock rather
    /// than propagating the panic that poisoned it — this crate's blanket "no panics" rule (see the
    /// crate rustdoc) extends to a lock a previous, unrelated query call happened to poison; the
    /// cache it guards holds only cheaply-recomputable memoised values, so continuing with whatever
    /// is already in it is always safe.
    fn with_cache<R>(&self, f: impl FnOnce(&mut Cache) -> R) -> R {
        let mut guard = self
            .cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        f(&mut guard)
    }
}
