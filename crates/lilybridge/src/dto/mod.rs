// SPDX-License-Identifier: MIT OR Apache-2.0

//! Every DTO domain this crate canonicalises.
//!
//! Each module is a documented projection of a real domain type in a lower-layer crate, never a
//! place where a decision is made: every DTO is a projection, never a decision. A domain is added
//! the way the `grob`/`geometry` domain (`groblens`) and the `trace` domain (`grobtrace`) were: a
//! new module here, a new dependency line in `Cargo.toml`, a schema regeneration — no change to
//! `envelope`, `dispatch` or `bus`.

// Build outputs as first-class objects, and
// the native actions that act on them.
pub mod artifact;
pub mod build;
// The version-matched builtin database, projected
// from `lilyparse::builtins::catalog`.
pub mod catalog;
// The installed manuals, projected
// from `lilytool::docs`.
pub mod diagnostic;
pub mod docs;
// Generated projects.
pub mod generate;
pub mod geometry;
pub mod grob;
// The structured, lossless manifest editor.
pub mod manifest;
pub mod metadata;
pub mod platform;
pub mod playback;
pub mod pointclick;
pub mod preview;
pub mod project;
pub mod recovery;
pub mod settings;
// Versioned scoped snippets.
pub mod snippet;
// Installed colour themes (`docs/THEMES.md`).
pub mod theme;
// Semantic source transformations.
pub mod transform;
// The build-target model, projected from
// `lilyproject::target`.
pub mod target;
// The Toolchain Manager's own domain, beside
// `build`'s single-installation projection rather than folded into it.
pub mod toolchain;
pub mod trace;
