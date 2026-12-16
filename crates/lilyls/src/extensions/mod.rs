// SPDX-License-Identifier: MIT OR Apache-2.0

//! The `lilyforge/*` custom-request namespace.
//!
//! `docs/ARCHITECTURE.md` §10's degradation contract, stated precisely: every `lilyforge/*` method
//! is a custom LSP request, never a change to a standard method's shape, so a generic client that
//! never sends one sees a conforming language server, never an error — proven by
//! `tests/lilyforge_extensions.rs`'s degradation test, which runs every standard scenario through a
//! client that never touches this module at all.
//!
//! # The versioning convention
//!
//! Every real extension's response carries a `version: u32` field, [`EXTENSIONS_VERSION`], set
//! once here and reused by both — a client that only recognises version `1`'s shape can detect a
//! future, incompatible version rather than silently misinterpreting it. `docs/LSP-EXTENSIONS.md`
//! is the wire reference; this module is the implementation.
//!
//! # Why `lilyls` pushes build state in rather than pulling it
//!
//! `lilybuild::Scheduler` is `tokio`-based (`docs/ARCHITECTURE.md` §8 forbids an async executor
//! inside this crate), so `LanguageServer` cannot own one — exactly the reasoning that already
//! keeps `record_build_outcome` a push, not a pull, from whichever driver (`apps/lilyls-server`)
//! does own a `Scheduler`. [`LanguageServer::record_build_status`] and
//! [`LanguageServer::record_source_map`] extend that same pattern for `lilyforge/buildStatus` and
//! `lilyforge/pointAndClick`, rather than inventing a second one.

pub(crate) mod build_status;
pub(crate) mod grob;
pub(crate) mod point_and_click;

/// The wire version every real `lilyforge/*` response's `version` field carries today.
pub const EXTENSIONS_VERSION: u32 = 1;

pub use build_status::{
    BuildStatusKind, BuildStatusParams, BuildStatusResult, CacheOutcomeKind, LastBuildStatus,
};
pub use grob::{GrobQueryParams, GrobQueryResult};
pub use point_and_click::{PointAndClickParams, PointAndClickResult};
