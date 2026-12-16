// SPDX-License-Identifier: MIT OR Apache-2.0

//! Test support: writing tiny Standard MIDI Files by hand, and outputs that record what they hear.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss
)]

use crate::scheduler::Output;
use crate::smf::ChannelMessage;

/// A track under construction: `(delta, raw event bytes)`.
#[derive(Debug, Default)]
pub(crate) struct TrackBytes {
    bytes: Vec<u8>,
    end: bool,
}

pub(crate) fn vlq(mut value: u32) -> Vec<u8> {
    let mut out = vec![(value & 0x7F) as u8];
    value >>= 7;
    while value > 0 {
        out.insert(0, (value & 0x7F) as u8 | 0x80);
        value >>= 7;
    }
    out
}

impl TrackBytes {
    pub(crate) fn raw(mut self, delta: u32, event: &[u8]) -> Self {
        self.bytes.extend(vlq(delta));
        self.bytes.extend_from_slice(event);
        self
    }

    pub(crate) fn note(self, delta: u32, channel: u8, key: u8, velocity: u8) -> Self {
        self.raw(delta, &[0x90 | channel, key, velocity])
    }

    pub(crate) fn off(self, delta: u32, channel: u8, key: u8) -> Self {
        // LilyPond's form: a note-on with velocity zero.
        self.raw(delta, &[0x90 | channel, key, 0])
    }

    pub(crate) fn tempo(self, delta: u32, micros: u32) -> Self {
        let b = micros.to_be_bytes();
        self.raw(delta, &[0xFF, 0x51, 0x03, b[1], b[2], b[3]])
    }

    pub(crate) fn meta_text(self, delta: u32, kind: u8, text: &str) -> Self {
        let mut event = vec![0xFF, kind];
        event.extend(vlq(u32::try_from(text.len()).unwrap()));
        event.extend_from_slice(text.as_bytes());
        self.raw(delta, &event)
    }

    pub(crate) fn end(mut self, delta: u32) -> Self {
        self = self.raw(delta, &[0xFF, 0x2F, 0x00]);
        self.end = true;
        self
    }

    fn chunk(&self) -> Vec<u8> {
        let mut out = b"MTrk".to_vec();
        out.extend(u32::try_from(self.bytes.len()).unwrap().to_be_bytes());
        out.extend(&self.bytes);
        out
    }
}

pub(crate) fn file(format: u16, ppq: u16, tracks: &[TrackBytes]) -> Vec<u8> {
    let mut out = b"MThd".to_vec();
    out.extend(6u32.to_be_bytes());
    out.extend(format.to_be_bytes());
    out.extend(u16::try_from(tracks.len()).unwrap().to_be_bytes());
    out.extend(ppq.to_be_bytes());
    for track in tracks {
        out.extend(track.chunk());
    }
    out
}

/// What an [`Output`] was told, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Heard {
    Message(ChannelMessage),
    ReleaseAll,
    Reset,
}

#[derive(Debug, Default)]
pub(crate) struct Recorder {
    pub(crate) heard: Vec<Heard>,
}

impl Output for Recorder {
    fn message(&mut self, message: ChannelMessage) {
        self.heard.push(Heard::Message(message));
    }
    fn release_all(&mut self) {
        self.heard.push(Heard::ReleaseAll);
    }
    fn reset(&mut self) {
        self.heard.push(Heard::Reset);
    }
}
