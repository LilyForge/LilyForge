// SPDX-License-Identifier: MIT OR Apache-2.0

//! A bounded reader for Standard MIDI Files.
//!
//! The format is the MIDI Association's *Standard MIDI Files 1.0* (RP-001). What LilyPond writes is
//! a small, regular subset of it — format 1, 384 ticks per quarter note, a conductor track holding
//! tempo and time signature, one track per staff, running status and note-offs written as
//! zero-velocity note-ons — but the reader accepts any well-formed format 0 or format 1 file with a
//! pulses-per-quarter division, so that a file from another tool opened through the Artifact Manager
//! is read rather than refused.
//!
//! # What is refused, and why
//!
//! - **Format 2** (independent sequences) has no single timeline to follow.
//! - **SMPTE division** counts frames, not beats; nothing LilyPond writes uses it.
//! - **Anything beyond [`Limits`]**. A MIDI artifact is untrusted input as far as memory goes: the
//!   limits bound the bytes read, the tracks and the events kept before any allocation grows.
//!
//! Each refusal is a distinct [`SmfError`], so a caller can tell *unsupported* from *malformed*.
//!
//! # Normalisation
//!
//! A note-on with velocity 0 is returned as [`ChannelKind::NoteOff`] with velocity 64 — the
//! specification defines the two as equivalent, and a scheduler that sees only one form cannot
//! mistake a release for an attack. Unknown chunk types are skipped, as the specification requires.
//! System-exclusive messages and meta events other than those [`EventKind`] names are counted, not
//! kept: playback of a proofreading artifact never needs them.

use std::fmt;

/// Upper bounds applied while reading. Exceeding any of them is [`SmfError::TooLarge`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The largest file accepted, in bytes.
    pub max_bytes: usize,
    /// The most track chunks accepted.
    pub max_tracks: usize,
    /// The most events kept across all tracks.
    pub max_events: usize,
}

impl Limits {
    /// The limits LilyForge applies to a MIDI artifact: 16 MiB, 256 tracks, two million events.
    ///
    /// A 60-minute orchestral score LilyPond writes is well under 2 MiB and 200,000 events; the
    /// margin is there for generous scores, not for arbitrary files.
    pub const DEFAULT: Self = Self {
        max_bytes: 16 * 1024 * 1024,
        max_tracks: 256,
        max_events: 2_000_000,
    };
}

impl Default for Limits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Why a file could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SmfError {
    /// The file does not begin with an `MThd` chunk.
    #[error("not a Standard MIDI File: no `MThd` header")]
    NotMidi,
    /// The file ended inside a structure that said it would continue.
    #[error("the MIDI file is truncated at byte {offset}")]
    Truncated {
        /// The byte offset at which more data was needed.
        offset: usize,
    },
    /// A structure is present but malformed.
    #[error("malformed MIDI data at byte {offset}: {reason}")]
    Malformed {
        /// The byte offset of the malformed structure.
        offset: usize,
        /// What was wrong with it.
        reason: &'static str,
    },
    /// A well-formed file in a form this reader deliberately does not play.
    #[error("unsupported MIDI file: {0}")]
    Unsupported(Unsupported),
    /// The file exceeds one of the [`Limits`].
    #[error("the MIDI file exceeds the {limit} limit of {max}")]
    TooLarge {
        /// Which limit: `bytes`, `tracks` or `events`.
        limit: &'static str,
        /// The limit's value.
        max: usize,
    },
}

/// The forms of Standard MIDI File this reader refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unsupported {
    /// Format 2: independent single-track sequences.
    Format2,
    /// A format number the specification does not define.
    UnknownFormat(u16),
    /// A time division expressed in SMPTE frames rather than ticks per quarter note.
    SmpteDivision,
    /// A division of zero ticks per quarter note.
    ZeroDivision,
}

impl fmt::Display for Unsupported {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Format2 => f.write_str("format 2 (independent sequences)"),
            Self::UnknownFormat(format) => write!(f, "format {format}"),
            Self::SmpteDivision => f.write_str("SMPTE time division"),
            Self::ZeroDivision => f.write_str("a division of zero ticks per quarter note"),
        }
    }
}

/// The two file formats this reader plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum SmfFormat {
    /// One track holding every channel.
    SingleTrack,
    /// Simultaneous tracks sharing one timeline — what LilyPond writes.
    MultiTrack,
}

/// A decoded Standard MIDI File.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MidiFile {
    /// Format 0 or format 1.
    pub format: SmfFormat,
    /// Ticks per quarter note.
    pub ppq: u16,
    /// The track chunks, in file order.
    pub tracks: Vec<Track>,
    /// System-exclusive messages and meta events that were read and not kept.
    pub skipped_events: usize,
}

/// One track chunk.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Track {
    /// The first sequence/track name meta event (`FF 03`), if any. LilyPond writes the staff's
    /// context name followed by `:` and, for a staff with more than one voice, a voice number.
    pub name: Option<String>,
    /// The first instrument name meta event (`FF 04`), if any — LilyPond's `midiInstrument`.
    pub instrument: Option<String>,
    /// The kept events, in file order, with absolute ticks.
    pub events: Vec<TrackEvent>,
    /// The tick of the track's end — its end-of-track event, or its last event when it has none.
    pub end_tick: u64,
}

/// An event with its absolute position in ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackEvent {
    /// Ticks since the start of the track.
    pub tick: u64,
    /// What happens.
    pub kind: EventKind,
}

/// The events playback needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    /// A channel voice message.
    Channel(ChannelMessage),
    /// `FF 51`: microseconds per quarter note from this tick on.
    Tempo {
        /// Microseconds per quarter note.
        micros_per_quarter: u32,
    },
    /// `FF 58`: a time signature from this tick on.
    TimeSignature {
        /// The numerator.
        numerator: u8,
        /// The denominator as a power of two: 2 is a quarter note.
        denominator_power: u8,
    },
}

/// A channel voice message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ChannelMessage {
    /// The channel, 0-based (0–15). General MIDI's percussion channel is 9.
    pub channel: u8,
    /// The message.
    pub kind: ChannelKind,
}

/// The body of a [`ChannelMessage`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(tag = "kind", rename_all = "kebab-case"))]
pub enum ChannelKind {
    /// A key released. Also what a zero-velocity note-on is read as.
    NoteOff {
        /// The key, 0–127.
        key: u8,
        /// The release velocity.
        velocity: u8,
    },
    /// A key struck with a non-zero velocity.
    NoteOn {
        /// The key, 0–127.
        key: u8,
        /// The velocity, 1–127.
        velocity: u8,
    },
    /// Polyphonic key pressure.
    KeyPressure {
        /// The key.
        key: u8,
        /// The pressure.
        value: u8,
    },
    /// A controller change.
    Controller {
        /// The controller number.
        controller: u8,
        /// Its value.
        value: u8,
    },
    /// A program change.
    Program {
        /// The program, 0-based.
        program: u8,
    },
    /// Channel pressure.
    ChannelPressure {
        /// The pressure.
        value: u8,
    },
    /// A pitch-bend change; 8192 is the centre.
    PitchBend {
        /// The 14-bit value.
        value: u16,
    },
}

impl ChannelMessage {
    /// The message as the two or three bytes a MIDI port expects, and how many of them are used.
    #[must_use]
    pub fn to_bytes(self) -> ([u8; 3], usize) {
        let channel = self.channel & 0x0F;
        match self.kind {
            ChannelKind::NoteOff { key, velocity } => ([0x80 | channel, key, velocity], 3),
            ChannelKind::NoteOn { key, velocity } => ([0x90 | channel, key, velocity], 3),
            ChannelKind::KeyPressure { key, value } => ([0xA0 | channel, key, value], 3),
            ChannelKind::Controller { controller, value } => {
                ([0xB0 | channel, controller, value], 3)
            }
            ChannelKind::Program { program } => ([0xC0 | channel, program, 0], 2),
            ChannelKind::ChannelPressure { value } => ([0xD0 | channel, value, 0], 2),
            ChannelKind::PitchBend { value } => (
                [
                    0xE0 | channel,
                    (value & 0x7F) as u8,
                    ((value >> 7) & 0x7F) as u8,
                ],
                3,
            ),
        }
    }
}

/// Read `bytes` as a Standard MIDI File under `limits`.
///
/// # Errors
///
/// [`SmfError::NotMidi`] when there is no header, [`SmfError::Truncated`] or
/// [`SmfError::Malformed`] for a damaged file, [`SmfError::Unsupported`] for format 2 or an SMPTE
/// division, and [`SmfError::TooLarge`] when a limit is exceeded.
pub fn read(bytes: &[u8], limits: Limits) -> Result<MidiFile, SmfError> {
    if bytes.len() > limits.max_bytes {
        return Err(SmfError::TooLarge {
            limit: "bytes",
            max: limits.max_bytes,
        });
    }
    let mut cursor = Cursor { bytes, offset: 0 };
    if cursor.peek(4) != Some(b"MThd".as_slice()) {
        return Err(SmfError::NotMidi);
    }
    cursor.offset = 4;
    let header_len = cursor.u32()? as usize;
    if header_len < 6 {
        return Err(SmfError::Malformed {
            offset: 4,
            reason: "header chunk shorter than six bytes",
        });
    }
    let header_start = cursor.offset;
    let format = cursor.u16()?;
    let declared_tracks = cursor.u16()? as usize;
    let division = cursor.u16()?;
    cursor.skip_to(header_start, header_len)?;

    let format = match format {
        0 => SmfFormat::SingleTrack,
        1 => SmfFormat::MultiTrack,
        2 => return Err(SmfError::Unsupported(Unsupported::Format2)),
        other => return Err(SmfError::Unsupported(Unsupported::UnknownFormat(other))),
    };
    if division & 0x8000 != 0 {
        return Err(SmfError::Unsupported(Unsupported::SmpteDivision));
    }
    if division == 0 {
        return Err(SmfError::Unsupported(Unsupported::ZeroDivision));
    }
    if declared_tracks > limits.max_tracks {
        return Err(SmfError::TooLarge {
            limit: "tracks",
            max: limits.max_tracks,
        });
    }

    let mut tracks = Vec::with_capacity(declared_tracks);
    let mut kept = 0usize;
    let mut skipped = 0usize;
    while tracks.len() < declared_tracks {
        let Some(id) = cursor.peek(4) else {
            // Fewer track chunks than the header declared: every track that is present was read in
            // full, so the file is damaged rather than unreadable.
            return Err(SmfError::Truncated {
                offset: cursor.offset,
            });
        };
        let is_track = id == b"MTrk";
        cursor.offset += 4;
        let len = cursor.u32()? as usize;
        let start = cursor.offset;
        let end = start.checked_add(len).ok_or(SmfError::Malformed {
            offset: start,
            reason: "chunk length overflows",
        })?;
        if end > bytes.len() {
            return Err(SmfError::Truncated {
                offset: bytes.len(),
            });
        }
        if !is_track {
            cursor.offset = end;
            continue;
        }
        let track = read_track(&bytes[..end], start, limits, &mut kept, &mut skipped)?;
        tracks.push(track);
        cursor.offset = end;
    }

    Ok(MidiFile {
        format,
        ppq: division,
        tracks,
        skipped_events: skipped,
    })
}

#[allow(clippy::too_many_lines)] // One arm per event class of the specification; each is short.
fn read_track(
    bytes: &[u8],
    start: usize,
    limits: Limits,
    kept: &mut usize,
    skipped: &mut usize,
) -> Result<Track, SmfError> {
    let mut cursor = Cursor {
        bytes,
        offset: start,
    };
    let mut track = Track::default();
    let mut tick = 0u64;
    let mut running: Option<u8> = None;

    while cursor.offset < bytes.len() {
        tick = tick.saturating_add(u64::from(cursor.vlq()?));
        let status_offset = cursor.offset;
        let first = cursor.u8()?;
        match first {
            0xFF => {
                running = None;
                let kind = cursor.u8()?;
                let len = cursor.vlq()? as usize;
                let data = cursor.take(len)?;
                match kind {
                    0x2F => {
                        track.end_tick = tick;
                        return Ok(track);
                    }
                    0x51 if len == 3 => {
                        let micros =
                            u32::from(data[0]) << 16 | u32::from(data[1]) << 8 | u32::from(data[2]);
                        if micros == 0 {
                            return Err(SmfError::Malformed {
                                offset: status_offset,
                                reason: "tempo of zero microseconds per quarter note",
                            });
                        }
                        push(
                            &mut track,
                            kept,
                            limits,
                            TrackEvent {
                                tick,
                                kind: EventKind::Tempo {
                                    micros_per_quarter: micros,
                                },
                            },
                        )?;
                    }
                    0x58 if len >= 2 => push(
                        &mut track,
                        kept,
                        limits,
                        TrackEvent {
                            tick,
                            kind: EventKind::TimeSignature {
                                numerator: data[0],
                                denominator_power: data[1],
                            },
                        },
                    )?,
                    0x03 if track.name.is_none() => {
                        track.name = Some(String::from_utf8_lossy(data).into_owned());
                    }
                    0x04 if track.instrument.is_none() => {
                        track.instrument = Some(String::from_utf8_lossy(data).into_owned());
                    }
                    _ => *skipped += 1,
                }
            }
            0xF0 | 0xF7 => {
                running = None;
                let len = cursor.vlq()? as usize;
                cursor.take(len)?;
                *skipped += 1;
            }
            0xF1..=0xFE => {
                return Err(SmfError::Malformed {
                    offset: status_offset,
                    reason: "system common or real-time status inside a track",
                });
            }
            _ => {
                let (status, first_data) = if first & 0x80 != 0 {
                    running = Some(first);
                    (first, cursor.data_byte()?)
                } else {
                    let status = running.ok_or(SmfError::Malformed {
                        offset: status_offset,
                        reason: "running status with no preceding status byte",
                    })?;
                    (status, first)
                };
                let channel = status & 0x0F;
                let kind = match status >> 4 {
                    0x8 => ChannelKind::NoteOff {
                        key: first_data,
                        velocity: cursor.data_byte()?,
                    },
                    0x9 => match cursor.data_byte()? {
                        0 => ChannelKind::NoteOff {
                            key: first_data,
                            velocity: 64,
                        },
                        velocity => ChannelKind::NoteOn {
                            key: first_data,
                            velocity,
                        },
                    },
                    0xA => ChannelKind::KeyPressure {
                        key: first_data,
                        value: cursor.data_byte()?,
                    },
                    0xB => ChannelKind::Controller {
                        controller: first_data,
                        value: cursor.data_byte()?,
                    },
                    0xC => ChannelKind::Program {
                        program: first_data,
                    },
                    0xD => ChannelKind::ChannelPressure { value: first_data },
                    _ => ChannelKind::PitchBend {
                        value: u16::from(first_data) | u16::from(cursor.data_byte()?) << 7,
                    },
                };
                push(
                    &mut track,
                    kept,
                    limits,
                    TrackEvent {
                        tick,
                        kind: EventKind::Channel(ChannelMessage { channel, kind }),
                    },
                )?;
            }
        }
    }
    // No end-of-track event: tolerated, as many writers omit it, with the last event's tick as
    // the end.
    track.end_tick = tick;
    Ok(track)
}

fn push(
    track: &mut Track,
    kept: &mut usize,
    limits: Limits,
    event: TrackEvent,
) -> Result<(), SmfError> {
    if *kept >= limits.max_events {
        return Err(SmfError::TooLarge {
            limit: "events",
            max: limits.max_events,
        });
    }
    *kept += 1;
    track.events.push(event);
    Ok(())
}

struct Cursor<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> Cursor<'a> {
    fn peek(&self, len: usize) -> Option<&'a [u8]> {
        self.bytes.get(self.offset..self.offset.checked_add(len)?)
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], SmfError> {
        let slice = self.peek(len).ok_or(SmfError::Truncated {
            offset: self.bytes.len(),
        })?;
        self.offset += len;
        Ok(slice)
    }

    fn skip_to(&mut self, start: usize, len: usize) -> Result<(), SmfError> {
        let end = start.checked_add(len).ok_or(SmfError::Malformed {
            offset: start,
            reason: "chunk length overflows",
        })?;
        if end > self.bytes.len() {
            return Err(SmfError::Truncated {
                offset: self.bytes.len(),
            });
        }
        self.offset = end;
        Ok(())
    }

    fn u8(&mut self) -> Result<u8, SmfError> {
        Ok(self.take(1)?[0])
    }

    fn data_byte(&mut self) -> Result<u8, SmfError> {
        let offset = self.offset;
        let byte = self.u8()?;
        if byte & 0x80 != 0 {
            return Err(SmfError::Malformed {
                offset,
                reason: "status byte where a data byte was expected",
            });
        }
        Ok(byte)
    }

    fn u16(&mut self) -> Result<u16, SmfError> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32, SmfError> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// A variable-length quantity: at most four bytes, 28 bits.
    fn vlq(&mut self) -> Result<u32, SmfError> {
        let offset = self.offset;
        let mut value = 0u32;
        for _ in 0..4 {
            let byte = self.u8()?;
            value = value << 7 | u32::from(byte & 0x7F);
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(SmfError::Malformed {
            offset,
            reason: "variable-length quantity longer than four bytes",
        })
    }
}

#[cfg(test)]
mod tests;
