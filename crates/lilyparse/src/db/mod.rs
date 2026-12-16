// SPDX-License-Identifier: MIT OR Apache-2.0

//! The incremental query engine (ADR-0003): a memoised, dependency-tracked database over tracked
//! inputs — file text and `\include` resolution — with [`AnalysisHost`] as the mutable writer and
//! [`Snapshot`] as the immutable, concurrently-readable view.
//!
//! **Owns**: [`AnalysisHost`], [`HostError`], [`Snapshot`], and the derivation functions in
//! `queries` that turn one tracked input into the next.
//!
//! # Why this is not the `salsa` crate
//!
//! ADR-0003 chooses "a memoised, dependency-tracked query database in the style of `salsa`" — a
//! *style*, not a dependency. The query set is four fixed derivations (`parse` → `directives` →
//! `include_edges` → `compilation_unit_closure`) over two input kinds, both known in full; a
//! generic, macro-driven, arbitrary-arity incremental-computation engine is exactly the kind of
//! infrastructure that pays for itself once there are derivations nobody can anticipate, but not
//! before. This module implements salsa's *policy* — inputs set explicitly and read only through
//! tracked accessors, derived results memoised, invalidation following the dependency graph rather
//! than ad hoc rules, immutable snapshots for concurrent readers — at the small, fixed granularity
//! the queries actually need: per-file caches, explicitly invalidated by the one call that can
//! leave a file's memoised parse stale ([`AnalysisHost::set_file_text`]), rather than a generic
//! dependency graph recorded at run time. If future derivations outgrow this — enough queries that
//! hand-written invalidation starts repeating itself the way ADR-0003's *Alternatives considered*
//! warns against for hand-written caching generally — adopting `salsa` itself, or writing this
//! module's generic form, is the natural next step; nothing here forecloses it.
//!
//! # The dependency graph this module actually tracks
//!
//! ```text
//! set_file_text(file)   ──▶  parse(file)  ──▶  directives(file)  ──▶  include_edges(file)
//! apply_edit(file)       ─▶─╱                                               ▲
//! set_include_resolution(file, …) ───────────────────────────────────────────┘
//! ```
//!
//! `parse` is the only query [`AnalysisHost`] memoises itself, because it is the only one
//! `apply_edit` needs warm to make [`crate::incremental::reparse`] worth calling at all.
//! `directives` and `include_edges` are computed lazily, per [`Snapshot`], the first time a caller
//! actually asks — there is no `AnalysisHost::directives`/`AnalysisHost::include_edges` to keep
//! warm between snapshots, so nothing needs invalidating for them beyond the fact that a fresh
//! `Snapshot` (built from the host's then-current inputs) always starts with an empty cache for
//! both. `compilation_unit_closure(root)` is not memoised anywhere: it is a read-only walk of
//! `include_edges` from `root`, and is therefore correct by construction whenever every
//! `include_edges(file)` it visits is — see [`Snapshot::compilation_unit_closure`] for why a fresh
//! traversal over already-warm per-file caches meets its performance target without its own cache.
//!
//! # The discipline this module exists to make concrete
//!
//! ADR-0003's stated risk is a query that reads something *outside* [`AnalysisHost`]'s tracked
//! inputs — a `thread_local`, a global, a direct filesystem read — which is silently wrong only
//! after the untracked value changes and nothing here notices. `tests/db.rs`'s
//! `a_rogue_query_reading_outside_tracked_inputs_serves_a_stale_result` test is a deliberate,
//! test-only violation of that rule: it builds a query around a value this module never tracks,
//! shows it serving a stale answer after that value changes, and exists precisely so the contrast
//! with every real query here — [`Snapshot::parse`], [`Snapshot::directives`],
//! [`Snapshot::include_edges`] — is a demonstrated property, not an aspiration taken on faith.
//!
//! # Examples
//!
//! ```
//! use lilycore::cancel::CancellationToken;
//! use lilycore::id::FileId;
//! use lilycore::text::Text;
//! use lilyparse::db::AnalysisHost;
//!
//! let mut host = AnalysisHost::new();
//! let file = FileId::from_raw(0);
//! host.set_file_text(file, Text::from_str("\\include \"parts.ly\"\n")?);
//!
//! let token = CancellationToken::new();
//! let snapshot = host.snapshot();
//! let directives = snapshot.directives(file, &token).expect("a known file always has directives");
//! assert_eq!(directives.includes.len(), 1);
//!
//! // Unresolved until the caller supplies a resolution — this module never reaches into the
//! // filesystem or `lilyproject` to find one itself.
//! assert_eq!(snapshot.include_edges(file, &token), Some(vec![(0, None)]));
//!
//! host.set_include_resolution(file, 0, Some(FileId::from_raw(1)));
//! let snapshot = host.snapshot();
//! assert_eq!(
//!     snapshot.include_edges(file, &token),
//!     Some(vec![(0, Some(FileId::from_raw(1)))])
//! );
//! # Ok::<_, lilycore::error::CoreError>(())
//! ```

mod host;
mod queries;
mod snapshot;

pub use host::{AnalysisHost, HostError};
pub use snapshot::Snapshot;
