// SPDX-License-Identifier: MIT OR Apache-2.0

//! Incremental reparsing: reuse the syntax tree's green-tree interning so that an edit inside one
//! construct does not force re-lexing and re-parsing the whole file around it.
//!
//! **Owns**: [`reparse`].
//!
//! See [`reparse`]'s own documentation for the algorithm, and its module for why it is structured
//! the way it is. The randomised differential-testing harness proving `reparse` agrees with
//! [`crate::parser::parse`] lives in `tests/differential_incremental.rs`, built entirely on this
//! crate's public surface (`parse`, `reparse`, the typed tree) rather than on a crate-internal
//! `diff` module: it is a proof obligation this crate carries, exercised the same way every other
//! property test in `tests/` is, not a capability `crate::db::AnalysisHost` or any other consumer
//! calls.

mod reparse;

pub use reparse::reparse;
