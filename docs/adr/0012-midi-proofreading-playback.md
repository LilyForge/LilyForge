# ADR-0012 — MIDI proofreading plays through a Rust timeline into an in-process synthesizer, and follows the score only from traced evidence

**Status**: Accepted

## Context

The authoring tools asks for synchronised playback of the MIDI file LilyPond already wrote, bounded
by [NON-GOALS.md](../NON-GOALS.md) §4, with a backend that genuinely works on macOS, Windows and
Linux and no bundled sound assets. The measurements behind every claim below are recorded in
[MIDI-PLAYBACK.md](../MIDI-PLAYBACK.md) §8.

- **The webview cannot carry it.** Web MIDI is absent from Safari/WebKit (caniuse `midi`,
  2026-09), so from WKWebView and WebKitGTK.
- **Platform MIDI ports are not a default.** On the macOS development machine `midir` enumerates
  **zero** output ports: CoreMIDI exposes no built-in synthesizer. A stock Linux ALSA sequencer
  has only *Midi Through*, which is silent. Only Windows ships an endpoint (Microsoft GS
  Wavetable Synth), and Windows 11's lazily started `MidiSrv` can stall the first enumeration.
- **An audio device is the one universal output.** `cpal` on CoreAudio delivered 512-frame
  callbacks every 10.666 ms (p99 10.715, max 10.740) with a reported output latency of 10.7 ms;
  a command stored in an atomic was observed by the next callback within 10.7 ms.
- **SMF parsing.** `midly` 0.5.3 is `Unlicense`, outside `deny.toml`'s allow-list, and unreleased
  since 2023-01-01. What LilyPond writes (format 1, 384 PPQ, running status) is small.
- **Dependency policy.** `cpal` 0.18.2 requires `windows` 0.62 and duplicates Tauri's 0.61,
  which `multiple-versions = "deny"` refuses. `cpal` 0.17.3 and `midir` 0.11.0 accept 0.61;
  pinned to `windows` 0.61.3 the graph passes bans, licences, sources and advisories, and
  the crate checks for `x86_64-pc-windows-msvc`.
- **Mapping evidence exists.** A Scheme performer loaded through `-dinclude-settings` receives
  every `note-event` with its exact moment (grace part included), pitch, context ids and source
  origin, on LilyPond 2.24.4 and 2.26.0, and the MIDI file stays byte-identical. The MIDI itself
  carries no source positions, and LilyPond moves grace notes into the previous note's ticks.

## Decision

1. **A new crate, `lilyplay`, at the `domain` rank.** Its core (SMF parser, tempo map, timeline,
   scheduler, mapping) depends on `lilycore` alone and has no platform code. Native output lives
   behind a non-default `native` feature. It is not placed in `lilybuild`, because `lilyls`,
   `lilyls-server` and the CLI's build paths would then link CoreAudio/WASAPI/ALSA and own a
   real-time thread; nor in `lilybridge`, which ADR-0008 keeps free of domain logic.
2. **Own bounded SMF reader.** Formats 0 and 1 with PPQ division; SMPTE division, format 2 and
   oversized files are `Unsupported`, never guessed.
3. **One backend-neutral scheduler over an abstract clock.** The timeline converts ticks to
   microseconds exactly through the tempo map. Seek chases programs, controllers and pitch bend.
   Speed scales the clock, never the timeline. Tests drive it with a virtual clock.
4. **Default backend on every platform: an in-process synthesizer on `cpal` 0.17.3.** The audio
   callback is the clock: events are rendered at their frame offset, transport commands arrive
   through atomics, and the callback neither locks nor allocates. The voice is either
   LilyForge's asset-free proofreading voice or, if the user points at one, their own SoundFont
   through `rustysynth` 1.3.6. No sound bank is committed or bundled.
5. **Additional backend: platform MIDI ports through `midir` 0.11.0** (CoreMIDI, WinMM, ALSA
   sequencer), driven by a dedicated thread that sleeps to within 1 ms of each deadline. It is
   offered when ports exist, never assumed.
6. **Following comes only from evidence.** A committed performer, loaded through
   `-dinclude-settings` beside or instead of the probe, writes a versioned `{stem}.performance` sidecar. `lilyplay`
   matches it to MIDI note-ons per track and reports `Exact`, `Partial`, `Ambiguous` or
   `Unavailable`. An uninstrumented build is `Unavailable`. A differential test proves the MIDI
   unchanged on every supported LilyPond version. The performer is GPL-3.0-or-later, by
   ADR-0010's rule.
7. **Lifecycle is explicit.** One session at a time. A newer build or source revision makes the
   session `Stale` and pauses it. Device loss stops it with a reason, and nothing resumes on its
   own. Shutdown stops the stream and joins the thread against a deadline. No `unsafe` in
   LilyForge code.

## Alternatives considered

- **Web Audio/Web MIDI in the webview.** No Web MIDI on two of three webviews, and timing would
  sit beside rendering, against ADR-0004.
- **Platform MIDI ports as the only backend.** Silent by default on macOS and Linux, so not a
  usable backend on each platform.
- **The macOS DLS synth through AudioToolbox.** `unsafe` FFI for one platform.
- **FluidSynth (`oxisynth`, `fluidlite`).** LGPL-2.1, outside the licence allow-list, and it
  still needs a sound bank we may not bundle.
- **Deriving following from MIDI ticks and the static AST alone.** It cannot see unfolded repeats,
  Scheme-generated music or grace displacement, so it would guess.
- **An external player.** No seek, position or following; it remains an Artifact Manager action.

## Consequences

- Playback works wherever an audio output device exists, with no assets and no network.
- Transport response is bounded by one callback plus output latency, not UI frames.
- Following is honest by construction: no evidence, no highlight.
- **Negative:** the asset-free voice is a proofreading tone, not an orchestra. Timbre is only as
  good as a SoundFont the user supplies.
- **Negative:** Linux builds now need `libasound2-dev`., on CI and on every contributor machine.
- **Negative:** `cpal` is held one minor version back, and `windows` pinned, until Tauri moves to
  0.62.
- **Negative:** following needs a build that carries the trace, and the performer uses LilyPond's
  internal Scheme API, so every new release must pass the differential test again.
- **Negative:** Windows and Linux timing comes from qualification runs, and headless CI machines
  may have no audio device, a state the tests must accept.

## References

- [MIDI-PLAYBACK.md](../MIDI-PLAYBACK.md), [NON-GOALS.md](../NON-GOALS.md) §4,
  [LICENSING.md](../LICENSING.md), [DEPENDENCIES.md](../DEPENDENCIES.md)
- ADR-0004, ADR-0006, ADR-0008, ADR-0010
- MIDI Association, *Standard MIDI Files 1.0* (RP-001)
- caniuse data `features-json/midi.json`, `audio-api.json` (Fyrd/caniuse, retrieved 2026-09-14)
- microsoft/MIDI issue #1076, *MidiSrv's lazy-loading causes music applications to hang on first use*
- crates.io metadata for `cpal`, `midir`, `rustysynth`, `midly`, `oxisynth`, `fluidlite` (2026-09-14)
- LilyPond 2.26 `scm/lily/lily-library.scm`, `make-performer`
- The authoring tools
