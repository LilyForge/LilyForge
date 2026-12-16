// SPDX-License-Identifier: MIT OR Apache-2.0

//! Console output for `xtask`.
//!
//! Every byte `xtask` writes to the terminal goes through this module, so that the format stays
//! uniform and the lint carve-out that permits printing at all stays confined to one file.
//!
//! The format is plain and greppable: one line per event, prefixed by a fixed marker. It is not
//! `tracing` on purpose — `docs/CONVENTIONS.md` §4 makes `tracing` the logging facility for the
//! libraries, and `lilycore` introduces it there. Build tooling that a contributor runs by hand
//! should not need a subscriber configured before it can say what it is doing.

// The workspace policy denies the printing macros so that diagnostics in the libraries go through
// `tracing` (`docs/CONVENTIONS.md` §4). This module is console output by definition; the
// allowance is an inner attribute here rather than anywhere wider.
#![allow(clippy::print_stdout, clippy::print_stderr)]

/// Announce a stage that is starting.
pub(crate) fn step(name: &str, detail: &str) {
    println!("xtask: {name}: {detail}");
}

/// State a fact — a produced path, a count, a measurement.
pub(crate) fn info(message: &str) {
    println!("xtask: {message}");
}

/// Echo a command line that is about to run. Only called when `-v` is given.
pub(crate) fn command(line: &str) {
    println!("xtask: $ {line}");
}

/// Report a failed stage. Goes to stderr so that a redirected stdout still shows the failure.
pub(crate) fn failure(message: &str) {
    eprintln!("xtask: FAILED: {message}");
}
