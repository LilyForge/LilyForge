# lilyplay

Proofreading playback of the MIDI files LilyPond writes.

`lilyplay` reads a MIDI artifact within explicit limits, builds its exact timeline, and plays it
through a backend-neutral transport — an in-process synthesizer on the platform audio device, or a
platform MIDI port — with evidence-based score following. It is a proofreading aid: it never records,
edits, sequences, mixes or hosts plugins ([`docs/NON-GOALS.md`](../../docs/NON-GOALS.md) §4).

The architecture is recorded in [ADR-0012](../../docs/adr/0012-midi-proofreading-playback.md); the
user-facing contract, limits and measurements in [`docs/MIDI-PLAYBACK.md`](../../docs/MIDI-PLAYBACK.md).

| Feature | Adds |
|---|---|
| *(none)* | the SMF reader, tempo and meter maps, timeline, transport, scheduler and the asset-free proofreading voice |
| `serde` | derives on the public data types |
| `soundfont` | synthesis from a user-supplied SoundFont 2 file (`rustysynth`) |
| `native` | the audio-device (`cpal`) and MIDI-port (`midir`) backends; on Linux needs `libasound2-dev` |

Licensed `MIT OR Apache-2.0`.
