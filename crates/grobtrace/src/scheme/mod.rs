// SPDX-License-Identifier: MIT OR Apache-2.0

//! Scheme evaluation in a dedicated, trust-aware LilyPond process, and breakpoint filtering over an
//! already-collected trace.
//!
//! [`request`] — [`request::SchemeRequest`], the evaluation context and trust/limit inputs.
//! [`process`] — [`process::eval`], the dedicated-process evaluator. [`value`] —
//! [`value::SchemeValue`], the bounded typed result, and its wire conversion. [`breakpoint`] —
//! [`breakpoint::BreakpointSpec`]/[`breakpoint::BreakpointSnapshot`], scoped to what can honestly
//! be delivered (see that module's own documentation).
//!
//! See `docs/SCHEME-DEBUGGER.md` for the full security framing, matching
//! `docs/SECURITY-BUILD.md`'s own discipline: process isolation is the real boundary; the trust
//! policy, working-directory confinement, timeout and memory ceiling are each named for exactly
//! what they stop and what they do not, never described as "sandboxed" without qualification.

pub mod breakpoint;
pub mod process;
pub mod request;
pub mod value;

pub use breakpoint::{evaluate as evaluate_breakpoints, BreakpointSnapshot, BreakpointSpec};
pub use process::{eval, SchemeError, SchemeResult};
pub use request::{EvalContext, SchemeRequest};
pub use value::{parse_result, SchemeValue, ValueParseError};
