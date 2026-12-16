// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`AnalysisHost`]: the mutable owner of every tracked input.
//!
//! **Owns**: [`AnalysisHost`] and [`HostError`].
//!
//! **Does not own**: reading. Every query lives on [`Snapshot`](super::snapshot::Snapshot),
//! obtained via [`AnalysisHost::snapshot`] — this type only ever *writes* an input or hands out a
//! point-in-time view; see the `db` module documentation for why that split is the entire
//! discipline ADR-0003 asks for.

use rustc_hash::FxHashMap;

use lilycore::id::FileId;
use lilycore::text::{Text, TextEdits};

use crate::builtins::{BuiltinDb, BuiltinDbVersion};
use crate::incremental::reparse;
use crate::parser::Parse;

use super::queries;
use super::snapshot::Snapshot;

/// Everything that can go wrong calling [`AnalysisHost::apply_edit`].
#[derive(Debug, thiserror::Error)]
pub enum HostError {
    /// `apply_edit` named a file [`AnalysisHost`] has never seen — no prior
    /// [`AnalysisHost::set_file_text`] call registered it.
    #[error("no file {file:?} is known to this AnalysisHost; call set_file_text first")]
    UnknownFile {
        /// The file that was named.
        file: FileId,
    },
    /// `lilycore::text` itself rejected the edits against the file's current text — out of
    /// bounds, or off a UTF-8 character boundary. Propagated rather than re-wrapped opaquely, per
    /// this crate's *Error handling* convention: the caller needs the original detail
    /// (`lilycore::error::CoreError::EditOutOfBounds`/`NotOnCharBoundary`) to report a useful
    /// message.
    #[error(transparent)]
    Edit(#[from] lilycore::error::CoreError),
}

/// The mutable owner of every input a [`Snapshot`] query reads: file text and include-resolution
/// facts, set explicitly by the caller and never inferred by reaching outside this type.
///
/// # The one rule this type exists to enforce
///
/// Per ADR-0003: **nothing inside this crate's query engine ever calls into the filesystem,
/// `lilyproject`, or `lilytool` to determine a file's text or its `\include` resolutions.**
/// [`set_file_text`](Self::set_file_text) and
/// [`set_include_resolution`](Self::set_include_resolution) are the only two ways either fact
/// enters the engine. A real editor session wires a `lilyproject::Workspace`'s resolved
/// `IncludeGraph` into these calls — `lilyls`'s job, deliberately not this crate's.
///
/// # Memoisation
///
/// [`parse`](Self::apply_edit) results are kept warm across edits in this host's own cache — the
/// entire point of [`crate::incremental::reparse`]: [`apply_edit`](Self::apply_edit) reuses the
/// previous [`Parse`] it already has rather than re-parsing from scratch. `directives` and
/// `include_edges` are not computed here at all; they are computed lazily, per [`Snapshot`], on
/// first read — this host only tracks *when* a file's memoised parse must be dropped, in
/// `set_file_text`'s own private `invalidate` helper, not their computed contents.
#[derive(Debug, Default)]
pub struct AnalysisHost {
    files: FxHashMap<FileId, Text>,
    resolutions: FxHashMap<FileId, FxHashMap<usize, Option<FileId>>>,
    /// The one memoised *value* this host retains directly, so that repeated `apply_edit` calls on
    /// the same file chain through `crate::incremental::reparse` instead of each starting over
    /// from a whole-file `crate::parser::parse`.
    parse_cache: FxHashMap<FileId, Parse>,
    /// Set by [`set_builtin_db_version`](Self::set_builtin_db_version); `None` (the default) means
    /// every fresh parse this host produces resolves markup-command arity the honest-fallback way
    /// (arity `0`), exactly as before that method existed. See its own documentation for what this
    /// does and does not cover.
    builtin_db: Option<&'static BuiltinDb>,
}

impl AnalysisHost {
    /// An empty host: no files, no resolutions, nothing memoised.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Resolves `version` to a [`BuiltinDb`] and uses it for every parse this host produces from
    /// now on — the seam that lets [`Snapshot::parse`](super::snapshot::Snapshot::parse) resolve
    /// markup-command arity for real, rather than every markup command parsing with zero arguments
    /// attached to its CST node (`crate::parser::markup::Parser::markup_arity`'s own documented
    /// fallback with no database at all).
    ///
    /// # Why this takes one version for the whole host, not a per-file resolution
    ///
    /// The honest per-file answer is "whatever this file's own `\version` directive says" — but
    /// finding that directive needs a parse first (`crate::directives::scan_directives` reads a
    /// [`Parse`]), so resolving it *before* parsing is a chicken-and-egg problem this crate's own
    /// query engine cannot solve by itself without parsing every file twice. A caller that already
    /// knows which version it cares about (`lilyls` resolves one version — its own embedded newest,
    /// `crate::server::builtin_db` — for the whole session) supplies it here instead. A future
    /// caller that wants true per-file resolution can still get it: parse once un-seeded, read
    /// `directives(file).version`, and call this method with the result before the *next* parse of
    /// that file — nothing here forecloses that, it simply is not what this method does on its own.
    ///
    /// # What this does not cover
    ///
    /// Only the two "no previous parse yet" cold-start paths this crate's query engine has —
    /// [`Snapshot::parse`](super::snapshot::Snapshot::parse)'s cache miss, and
    /// [`apply_edit`](Self::apply_edit)'s own baseline-establishing fallback when no parse is
    /// cached yet for the file being edited. [`crate::incremental::reparse`]'s own internal
    /// reentrant and escalation-fallback parsing (used once a baseline parse already exists) stays
    /// exactly as it always has — deliberately, per `crate::parser::reentry::reparse_one`'s own
    /// documentation. Three consequences, each proven by a `tests/db.rs` test written for this
    /// method:
    ///
    /// - An edit whose smallest reentrant candidate is a markup construct (inserting into one, or
    ///   editing inside one) reparses just that construct the same builtin-less way it always has.
    /// - An edit that escalates all the way to a full reparse (`crate::incremental::reparse`'s own
    ///   documented last resort — spanning more than one top-level construct, or landing in trivia
    ///   between them) reverts the **whole** resulting tree to builtin-less, including markup
    ///   commands elsewhere in the file this baseline had correctly attached.
    /// - That reverted state **does not self-heal** on a later edit: `apply_edit`'s own baseline
    ///   fallback only runs when nothing is cached, and the escalated reparse above is what gets
    ///   cached, so every `apply_edit` after it reuses that already-reverted `Parse` as its own
    ///   baseline. Only a fresh [`set_file_text`](Self::set_file_text) — which drops the cache
    ///   entirely, per its own documentation — forces a real cold start again.
    ///
    /// Threading a database through the incremental splice path too is a larger change than this
    /// method makes, and is not attempted here.
    pub fn set_builtin_db_version(&mut self, version: BuiltinDbVersion) {
        self.builtin_db = BuiltinDb::for_version(version);
    }

    /// Replaces `file`'s text wholesale.
    ///
    /// The input for opening a file for the first time, or for a change too large or too
    /// unstructured to describe as an edit list (a buffer reload from disk, for instance). Every
    /// memoised value that depended on `file`'s previous text is dropped; the next
    /// [`Snapshot::parse`](super::snapshot::Snapshot::parse) (or the next
    /// [`apply_edit`](Self::apply_edit)) recomputes it from `text`.
    ///
    /// For a small, localised change to a file already known to this host, prefer
    /// [`apply_edit`](Self::apply_edit): it reuses the previous parse's green subtrees instead of
    /// discarding them.
    pub fn set_file_text(&mut self, file: FileId, text: Text) {
        self.files.insert(file, text);
        self.invalidate(file);
    }

    /// Applies `edits` to `file`'s current text incrementally, via
    /// [`crate::incremental::reparse`].
    ///
    /// This is the path incremental reparsing exists for: the previous [`Parse`] this host has
    /// memoised for `file` (parsing it from scratch first, if this is the first edit since
    /// [`set_file_text`](Self::set_file_text) registered it) is reused as `reparse`'s baseline, so
    /// only the smallest subtree the edits actually touch is rebuilt.
    ///
    /// # Errors
    ///
    /// [`HostError::UnknownFile`] if `file` was never registered via
    /// [`set_file_text`](Self::set_file_text). [`HostError::Edit`] if `edits` do not apply to
    /// `file`'s current text (out of bounds, or off a UTF-8 boundary) — checked, and reported,
    /// *before* this host's state changes at all, so a rejected edit leaves every input and every
    /// memoised value exactly as it was.
    pub fn apply_edit(&mut self, file: FileId, edits: &TextEdits) -> Result<(), HostError> {
        let old_text = self
            .files
            .get(&file)
            .ok_or(HostError::UnknownFile { file })?
            .clone();
        let (new_text, _offset_map) = old_text.apply(edits)?;

        let old_parse = self
            .parse_cache
            .remove(&file)
            .unwrap_or_else(|| queries::compute_parse(&old_text, self.builtin_db));
        let new_parse = reparse(&old_parse, &old_text, edits);

        self.files.insert(file, new_text);
        self.parse_cache.insert(file, new_parse);
        Ok(())
    }

    /// Records which [`FileId`] (if any) the `\include` at `site` — an index into
    /// `directives(file).includes`, matching [`super::snapshot::Snapshot::directives`]'s own
    /// numbering — resolves to.
    ///
    /// This is the other half of *the one rule this type exists to enforce*: resolution is a fact
    /// supplied by the caller, never looked up by this host. Nothing needs invalidating here:
    /// `directives` and `include_edges` are not memoised on `AnalysisHost` itself (see
    /// *Memoisation* above), only on each [`Snapshot`] taken after this call, so they are computed
    /// fresh, from this updated resolution, the first time a `Snapshot` reads them.
    pub fn set_include_resolution(&mut self, file: FileId, site: usize, target: Option<FileId>) {
        self.resolutions
            .entry(file)
            .or_default()
            .insert(site, target);
    }

    /// An immutable, point-in-time view of every input and every value this host has memoised so
    /// far.
    ///
    /// Cheap relative to a cold [`Snapshot`]: `Text` (a rope) and [`Parse`] (an
    /// [`Arc`](std::sync::Arc)-backed green tree, ADR-0001) both clone in roughly constant time, so
    /// a "warm" snapshot — one taken after this host, or an earlier snapshot, has already computed
    /// a file's `parse`/`directives`/`include_edges` — carries that work forward rather than
    /// repeating it. A snapshot taken from this host never observes a later `set_file_text`,
    /// `apply_edit`, or `set_include_resolution` call: it owns its own copy of every map from this
    /// moment on.
    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        Snapshot::new(
            self.files.clone(),
            self.resolutions.clone(),
            self.parse_cache.clone(),
            self.builtin_db,
        )
    }

    /// Drops the one value this host itself memoises for `file` — its cached [`Parse`] — because
    /// its text changed in a way [`apply_edit`](Self::apply_edit)'s incremental path does not
    /// apply to: a wholesale replacement has no "previous parse" left worth reusing as a `reparse`
    /// baseline.
    fn invalidate(&mut self, file: FileId) {
        self.parse_cache.remove(&file);
    }
}
