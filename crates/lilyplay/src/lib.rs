// SPDX-License-Identifier: MIT OR Apache-2.0

//! Proofreading playback of the MIDI files LilyPond writes.
//!
//! # Charter
//!
//! **Owns**: reading a MIDI artifact within explicit limits, its exact timeline (tempo, meter,
//! chase state), the backend-neutral transport, the synthesizers and platform outputs that make it
//! audible, and the evidence-based mapping between what sounds and the source that wrote it.
//!
//! **Does not own**: producing the MIDI (that is LilyPond's, through `lilybuild`), deciding which
//! artifact is current or stale (the bridge, which knows builds and buffers), or presenting
//! anything (the IDE). It is a proofreading aid under [`docs/NON-GOALS.md`][non-goals] §4: no
//! recording, editing, sequencing, mixing, effects or plugin hosting.
//!
//! **Depends on**: nothing in the workspace. ADR-0012 places it at the `domain` rank beside
//! `lilybuild`; it is a crate of its own so that nothing that only parses, builds or serves the
//! language links an audio stack.
//!
//! [non-goals]: https://github.com/LilyForge/LilyForge/blob/main/docs/NON-GOALS.md
//!
//! # Module map
//!
//! ```text
//! lilyplay
//! ├── smf        read, MidiFile, Limits, SmfError            (—)
//! ├── tempo      TempoMap, MeterMap, BarBeat                 (—)
//! ├── timeline   MidiTimeline, TimedEvent, ChaseState        (smf, tempo)
//! ├── control    Control, TransportState, TrackMask          (timeline)
//! ├── scheduler  Sequencer, Output, Playhead, PortScheduler  (control, smf, timeline)
//! ├── engine     Engine, Synth                               (scheduler)
//! ├── voice      ProofreadingVoice                           (engine, scheduler, smf)
//! ├── output     OutputInventory, PlaybackSnapshot           (control, timeline)
//! ├── native     inventory, PlaybackSession — `native`      (engine, output, scheduler, voice)
//! ├── soundfont  LoadedSoundFont, SoundFontSynth — `soundfont` (engine, scheduler, smf)
//! ├── performance read, Performance, PERFORMER_SOURCE        (—)
//! ├── expressive  EXPRESSIVE_SOURCE                          (—)
//! ├── slide      render, SlideReport                         (performance, smf)
//! └── mapping    ScoreMapping, Evidence, Interpretation      (performance, smf, timeline)
//! ```
//!
//! # Features
//!
//! | Feature | Adds |
//! |---|---|
//! | `serde` | derives on the public data types |
//! | `soundfont` | the `soundfont` module, through `rustysynth` (pure Rust) |
//! | `native` | the audio-device and MIDI-port backends, through `cpal` and `midir` |
//!
//! # Contracts
//!
//! - **No `unsafe`.** The workspace denies it; ADR-0012 §7.
//! - **Nothing on a real-time path allocates, locks, logs or performs I/O** once a session has
//!   started. `tests/realtime.rs` measures it with a counting allocator.
//! - **Timing is exact and deterministic.** Tick-to-time conversion carries no rounding error, a
//!   playhead carries its fractions, and every scheduler test runs on virtual time.
//! - **Nothing is guessed.** An unsupported file, an absent device and an unmapped note are each a
//!   distinct, reported state.

#![deny(missing_docs)]
#![forbid(unsafe_code)]

pub mod control;
pub mod engine;
pub mod expressive;
pub mod mapping;
#[cfg(feature = "native")]
pub mod native;
pub mod output;
pub mod performance;
pub mod scheduler;
pub mod slide;
pub mod smf;
#[cfg(feature = "soundfont")]
pub mod soundfont;
pub mod tempo;
pub mod timeline;
pub mod voice;

#[cfg(test)]
mod testing;
