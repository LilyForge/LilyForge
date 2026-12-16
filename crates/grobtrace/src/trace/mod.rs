// SPDX-License-Identifier: MIT OR Apache-2.0

//! Trace event collection with filtering: [`TraceHeader`], [`TraceEvent`], filters, the
//! streaming reader, and instrumented-build collection.
//!
//! - [`mod@format`] — the wire-format-independent Rust types.
//! - [`parse`] — the streaming, forward-compatible reader.
//! - [`collect`] — preparing an instrumented [`lilybuild::request::BuildRequest`] to also collect
//!   a trace, layered on top of `groblens::inject`.
//!
//! See `docs/GROBTRACE.md` for the trace format, the empirical hook matrix, and the observational
//! invariant this whole module is written against.

pub mod collect;
pub mod format;
pub mod parse;
// `pub(crate)` rather than private: `crate::scheme::value` reuses this parser for
// the dedicated Scheme evaluator's own result stream, which has the same "one `write`-emitted
// s-expression, forward-compatible" shape as the trace stream this parser was built for. Not a
// public API change — still inaccessible outside this crate.
pub(crate) mod sexpr;

pub use collect::{
    TraceCollectError, TraceCollectionPlan, TRACE_FILTER_PATH_ENV_VAR, TRACE_PATH_ENV_VAR,
};
pub use format::{
    BuildId, CallbackPurity, EvidenceLocation, ObservationPhase, PartialReason, PropertyValue,
    Rational, TraceCompleteness, TraceEvent, TraceEventKind, TraceFilter, TraceHeader, TraceLimits,
    TraceMoment,
};
pub use parse::{TraceError, TraceReader};
