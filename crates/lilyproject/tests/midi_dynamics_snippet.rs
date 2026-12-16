// SPDX-License-Identifier: MIT OR Apache-2.0

//! The `midi-dynamics` builtin snippet, compiled by a real LilyPond: it must build, and it must
//! actually widen the dynamics it promises to — measured on the note velocities of the MIDI file.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::process::Command;

use lilyproject::snippet::{render_body, MIDI_DYNAMICS_BODY};

/// Every note-on velocity in a Standard MIDI File, in file order. Enough of a reader for LilyPond's
/// output: running status, meta and system-exclusive events are followed, nothing else is interpreted.
fn velocities(bytes: &[u8]) -> Vec<u8> {
    let mut found = Vec::new();
    let mut at = 14;
    while at + 8 <= bytes.len() {
        let length = u32::from_be_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        let body = &bytes[at + 8..(at + 8 + length).min(bytes.len())];
        at += 8 + length;
        let (mut i, mut status) = (0, 0u8);
        let vlq = |i: &mut usize| {
            let mut value = 0usize;
            while *i < body.len() {
                let byte = body[*i];
                *i += 1;
                value = (value << 7) | usize::from(byte & 0x7F);
                if byte < 0x80 {
                    break;
                }
            }
            value
        };
        while i < body.len() {
            vlq(&mut i);
            if body[i] == 0xFF {
                i += 2;
                let skip = vlq(&mut i);
                i += skip;
                continue;
            }
            if body[i] == 0xF0 || body[i] == 0xF7 {
                i += 1;
                let skip = vlq(&mut i);
                i += skip;
                continue;
            }
            if body[i] >= 0x80 {
                status = body[i];
                i += 1;
            }
            match status & 0xF0 {
                0xC0 | 0xD0 => i += 1,
                command => {
                    if command == 0x90 && body[i + 1] > 0 {
                        found.push(body[i + 1]);
                    }
                    i += 2;
                }
            }
        }
    }
    found
}

fn compile(midi_block: &str) -> Option<Vec<u8>> {
    let toolchain = lilyfixtures::require_lilypond()?;
    let directory = tempfile::tempdir().unwrap();
    let source = format!(
        "\\version \"2.24.0\"\n\\score {{\n  \\new Staff \\with {{ midiInstrument = \"violin\" }} \\relative c'' {{ c4\\pp c | c\\p c | c\\f c | c\\ff c }}\n  \\layout {{ }}\n  {midi_block}\n}}\n"
    );
    std::fs::write(directory.path().join("dynamics.ly"), source).unwrap();
    let status = lilyfixtures::run_lilypond(
        Command::new(toolchain.binary().as_std_path())
            .current_dir(directory.path())
            .args(["-s", "dynamics.ly"]),
    )
    .unwrap()
    .status;
    assert!(
        status.success(),
        "the score with this \\midi block did not compile"
    );
    // LilyPond's `midi-extension` defaults to `mid` on Windows and `midi` elsewhere.
    Some(
        std::fs::read(directory.path().join("dynamics.midi"))
            .or_else(|_| std::fs::read(directory.path().join("dynamics.mid")))
            .unwrap(),
    )
}

#[test]
fn the_snippet_compiles_and_widens_the_dynamics() {
    let Some(default) = compile("\\midi { }") else {
        return;
    };
    let body = render_body(MIDI_DYNAMICS_BODY, &BTreeMap::new())
        .unwrap()
        .text;
    let widened = compile(&body).expect("LilyPond was found a moment ago");

    let range = |velocities: &[u8]| {
        velocities.iter().max().copied().unwrap() - velocities.iter().min().copied().unwrap()
    };
    let (default, widened) = (velocities(&default), velocities(&widened));
    assert_eq!(default.len(), 8);
    assert_eq!(widened.len(), 8);
    assert!(
        range(&default) < 40,
        "LilyPond's defaults changed: {default:?}"
    );
    assert!(
        range(&widened) >= 70,
        "the snippet did not widen the dynamics: {widened:?}"
    );
    // pp < p < f < ff.
    assert!(
        widened[0] < widened[2] && widened[2] < widened[4] && widened[4] < widened[6],
        "{widened:?}"
    );
}
