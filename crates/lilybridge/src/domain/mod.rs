// SPDX-License-Identifier: MIT OR Apache-2.0

//! The product domains, each registered alongside [`crate::handlers::register_shell_handlers`]
//! rather than inside it.
//!
//! # Why these are not in `handlers.rs`
//!
//! `handlers.rs` is the shell's original handler set and is already long. A second registration
//! function (`register_grob_handlers`) set the precedent against one ever-growing list; this module
//! takes the next step and gives each domain its own file. The shape is identical — every handler
//! is a thin projection over `ShellState`, and every one of them is registered by one
//! `register_*_handlers` call the application makes at start-up.
//!
//! Each module here owns exactly one domain root, matching `crate::dto`'s own one-module-per-domain
//! layout.

pub mod artifact;
pub mod catalog;
pub mod docs;
pub mod generate;
pub mod manifest;
pub mod platform;
pub mod playback;
pub mod snippet;
pub mod target;
pub mod theme;
pub mod toolchain;
pub mod transform;
