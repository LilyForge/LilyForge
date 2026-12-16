// SPDX-License-Identifier: MIT OR Apache-2.0

//! The platform backends and the session that owns one — behind the `native` feature.
//!
//! - [`inventory`] lists audio devices (`cpal`) and MIDI output ports (`midir`). It can block while a
//!   platform service starts (Windows 11's MIDI service on first use), so callers run it off any
//!   thread that serves an interface.
//! - [`PlaybackSession::open`] starts one output for one timeline and returns the handle every
//!   transport request goes through.
//!
//! # Threads
//!
//! Each session owns exactly one thread. For the synthesizer it is the thread that builds the audio
//! stream, keeps it alive and drops it — `cpal`'s stream is not `Send` on every platform, so it
//! never leaves that thread; the device's own callback thread runs the
//! [`Engine`](crate::engine::Engine). For a MIDI port
//! it is the scheduling thread itself. Closing a session signals the thread and waits for it for
//! at most [`SHUTDOWN_DEADLINE`]; a thread that does not finish by then — a driver stuck in the
//! operating system — is detached and logged rather than allowed to hang the application.

mod audio;
mod port;
mod session;

pub use session::{OpenError, OutputRequest, PlaybackSession, SHUTDOWN_DEADLINE};

use crate::output::{Availability, OutputInventory};

/// List the outputs this machine offers.
#[must_use]
pub fn inventory() -> OutputInventory {
    OutputInventory {
        audio: audio::devices(),
        ports: port::devices(),
    }
}

/// The inventory a build without native backends reports.
#[must_use]
pub fn not_built() -> OutputInventory {
    OutputInventory {
        audio: Availability::NotBuilt,
        ports: Availability::NotBuilt,
    }
}
