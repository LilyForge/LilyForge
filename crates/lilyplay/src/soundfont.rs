// SPDX-License-Identifier: MIT OR Apache-2.0

//! Synthesis from a SoundFont 2 file the user supplies, through `rustysynth`.
//!
//! LilyForge ships no sound bank (ADR-0012 §4): this module plays one the user already has — a
//! General MIDI bank installed with MuseScore, FluidSynth or a Linux distribution's `fluid-soundfont`
//! package, for instance. Loading reads and validates the whole file off the audio thread; a file
//! that fails is reported and playback falls back to [`crate::voice::ProofreadingVoice`], never to
//! silence.
//!
//! Measured on the development machine (docs/MIDI-PLAYBACK.md §8): rendering 512 frames at 48 kHz
//! takes 0.09 ms at p50 and 0.46 ms at worst, and 4,000 blocks with note and program churn made
//! **no** allocation.
//!
//! `.sf3` (Ogg-compressed samples) is not supported by `rustysynth` and is refused by its reader.

use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use rustysynth::{SoundFont, Synthesizer, SynthesizerSettings};

use crate::engine::Synth;
use crate::scheduler::Output;
use crate::smf::ChannelMessage;

/// The largest SoundFont file loaded: 1 GiB. General MIDI banks in common use are 30–150 MiB.
pub const MAX_SOUNDFONT_BYTES: u64 = 1024 * 1024 * 1024;

/// Why a SoundFont could not be used.
#[derive(Debug, thiserror::Error)]
pub enum SoundFontLoadError {
    /// The file could not be opened or read.
    #[error("could not read the SoundFont {path}: {source}")]
    Io {
        /// The file.
        path: String,
        /// The underlying error.
        #[source]
        source: std::io::Error,
    },
    /// The file exceeds [`MAX_SOUNDFONT_BYTES`].
    #[error("the SoundFont {path} is larger than the {max}-byte limit")]
    TooLarge {
        /// The file.
        path: String,
        /// The limit.
        max: u64,
    },
    /// The file is not a SoundFont `rustysynth` can read.
    #[error("{path} is not a usable SoundFont 2 file: {reason}")]
    Invalid {
        /// The file.
        path: String,
        /// The reader's explanation.
        reason: String,
    },
}

/// A decoded SoundFont, shareable between sessions so a bank is read once.
#[derive(Clone)]
pub struct LoadedSoundFont {
    font: Arc<SoundFont>,
    /// The bank's own name, from its `INAM` chunk.
    pub name: String,
}

impl std::fmt::Debug for LoadedSoundFont {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadedSoundFont")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl LoadedSoundFont {
    /// Read and validate `path`.
    ///
    /// # Errors
    ///
    /// [`SoundFontLoadError::Io`] when the file cannot be read, [`SoundFontLoadError::TooLarge`]
    /// beyond [`MAX_SOUNDFONT_BYTES`], [`SoundFontLoadError::Invalid`] when it is not SoundFont 2.
    pub fn load(path: &Path) -> Result<Self, SoundFontLoadError> {
        let display = path.display().to_string();
        let io = |source| SoundFontLoadError::Io {
            path: display.clone(),
            source,
        };
        let file = std::fs::File::open(path).map_err(io)?;
        let size = file.metadata().map_err(io)?.len();
        if size > MAX_SOUNDFONT_BYTES {
            return Err(SoundFontLoadError::TooLarge {
                path: display,
                max: MAX_SOUNDFONT_BYTES,
            });
        }
        let mut reader = std::io::BufReader::new(file.take(MAX_SOUNDFONT_BYTES));
        let font = SoundFont::new(&mut reader).map_err(|error| SoundFontLoadError::Invalid {
            path: display.clone(),
            reason: error.to_string(),
        })?;
        let name = font.get_info().get_bank_name().trim().to_owned();
        Ok(Self {
            font: Arc::new(font),
            name,
        })
    }

    /// A synthesizer for this bank at `sample_rate`.
    ///
    /// # Errors
    ///
    /// [`SoundFontLoadError::Invalid`] when `rustysynth` refuses the sample rate or the bank.
    pub fn synthesizer(&self, sample_rate: u32) -> Result<SoundFontSynth, SoundFontLoadError> {
        let rate = i32::try_from(sample_rate).unwrap_or(i32::MAX);
        let settings = SynthesizerSettings::new(rate);
        let synthesizer = Synthesizer::new(&self.font, &settings).map_err(|error| {
            SoundFontLoadError::Invalid {
                path: self.name.clone(),
                reason: error.to_string(),
            }
        })?;
        Ok(SoundFontSynth { synthesizer })
    }
}

/// A [`Synth`] rendering a [`LoadedSoundFont`].
pub struct SoundFontSynth {
    synthesizer: Synthesizer,
}

impl std::fmt::Debug for SoundFontSynth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SoundFontSynth").finish_non_exhaustive()
    }
}

impl Output for SoundFontSynth {
    fn message(&mut self, message: ChannelMessage) {
        // `rustysynth` takes the status byte's command nibble unshifted (`0x90`) and the two data
        // bytes as they travel on the wire, pitch bend's least significant seven bits first.
        let ([status, data1, data2], _) = message.to_bytes();
        self.synthesizer.process_midi_message(
            i32::from(message.channel & 0x0F),
            i32::from(status & 0xF0),
            i32::from(data1),
            i32::from(data2),
        );
    }

    fn release_all(&mut self) {
        self.synthesizer.note_off_all(false);
    }

    fn reset(&mut self) {
        self.synthesizer.reset();
    }
}

impl Synth for SoundFontSynth {
    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let frames = left.len().min(right.len());
        self.synthesizer
            .render(&mut left[..frames], &mut right[..frames]);
    }
}
