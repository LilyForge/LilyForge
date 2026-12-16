# MIDI proofreading playback

> **Purpose**: the contract of LilyForge's playback — what it plays, how the transport behaves, which
> backends exist and what each guarantees, how score following decides what it may highlight, and
> the measurements and licensing analysis behind the architecture.
> **Audience**: anyone implementing, testing or reviewing playback, and whoever packages the project.
>
> **Decision record**: [ADR-0012](adr/0012-midi-proofreading-playback.md). **Crate**:
> [`crates/lilyplay`](../crates/lilyplay). **Bounded by**: [NON-GOALS.md](NON-GOALS.md) §4.

**Status**: implemented — core, backends, following and continuity. Windows and Linux device figures
are recorded by the qualification runs (§8).

---

## 1. What playback is, and what it is not

Playback plays **the MIDI file LilyPond already wrote** for a build target, so that a person can hear
wrong notes, wrong rhythms and wrong entries while looking at the score and the source.

LilyPond can also be **asked to write a performance** rather than the flat reading it writes by
default: a build carrying `lilyplay`'s interpretation produces a MIDI file that plays articulation,
slurs, ornaments, tremolos, glissandi and fermatas. The interpretation is LilyPond's own, it is a
second score that only sounds, and the score LilyPond *draws* is byte-identical either way. That is
a mode a proofreader turns on, never the default; §12 is the whole of it.

It is not a sequencer, a mixer or an instrument host. There is no recording, no editing of MIDI, no
loop composition, no piano roll, no effects and no plugins; mute, solo and speed exist because a
proofreader needs to isolate a line or slow a passage, and they never change the artifact or the
source. Anything beyond synchronised playback of an existing artifact needs an RFC
([NON-GOALS.md](NON-GOALS.md) §4).

## 2. Architecture

```text
MIDI artifact ──> lilyplay::smf ──> timeline (tempo, meter, chase) ──> Sequencer ──> backend
  (lilybuild)       bounded read       exact, immutable, shared         one transport   │
                                                                                        ├─ Engine + synth ─> audio device (cpal)
                                                                                        └─ PortScheduler ──> MIDI port (midir)
```

- **`smf`** reads the file under explicit limits (§3).
- **`timeline`** merges the tracks into one play-ordered list, times every event through the tempo
  map, and keeps a chase checkpoint every 4,096 events.
- **`control`** is the only thing the transport and the real-time side share: atomics for requests
  (state, seek, speed, audible tracks) and for what was observed (state, position, faults).
- **`scheduler::Sequencer`** is the one transport. A backend calls it with *its own* clock: the audio
  callback's frame count for the synthesizer, the monotonic clock for a MIDI port.
- **`engine::Engine`** runs the sequencer inside the audio callback and places each event at its
  frame offset within the block.

`lilyplay` is a `domain`-rank crate with no workspace dependency. Its core has no platform code; the
audio and MIDI-port backends sit behind the non-default `native` feature (ADR-0012 §1).

## 3. The artifact

| Accepted | Refused, with a distinct error |
|---|---|
| Format 0 and format 1 | Format 2; an undefined format number |
| A ticks-per-quarter division | SMPTE division; a zero division |
| Running status; note-on velocity 0 as note-off | A data byte where a status is needed, and the reverse |
| Unknown chunks (skipped) | A truncated chunk or a declared track that is missing |
| Tracks without an end-of-track event | A variable-length quantity over four bytes; a zero tempo |

**Limits** (`smf::Limits::DEFAULT`): **16 MiB**, **256 tracks**, **2,000,000 events**. They are
checked before memory grows. For scale: LilyPond writes 335 bytes for the two-staff fixture in
`crates/lilyplay/tests/fixtures`, and a long orchestral score stays in single megabytes.

What is kept: channel messages, tempo, time signatures, and each track's first name and instrument
meta event (LilyPond writes the staff's context name, e.g. `fl:`, and its `midiInstrument`).
System-exclusive messages and other meta events are counted and dropped.

## 4. The transport

| Request | Behaviour |
|---|---|
| **Play** | From the paused position, from a requested seek, or — after the end — from the start. Starting always *chases* (below). |
| **Pause** | Releases every note; the position holds. A paused transport can be repositioned silently. |
| **Stop** | Silences at once and returns to the start. A seek while stopped is ignored: position first by pausing. |
| **Seek** | Silences, restores each channel's program, controllers, pitch bend and pressure as they stand at the target, and strikes again every note held across it. Only the latest request is applied per block, and until it is, the published position *is* the requested one — so a dragged slider is never pulled back. |
| **Speed** | 25–200 %. Scales the clock the scheduler advances by; the timeline, tempo map and artifact are untouched. |
| **Mute / solo** | Per track. Soloed tracks sound if any are soloed, otherwise every unmuted track; mute beats solo. A track falling silent releases its sounding notes at once. |
| **End** | The transport holds at the duration as `Ended`. |

**Exactness.** Tick-to-time conversion keeps each tempo segment's start as an exact integer product
and floors once per query, so ten thousand tempo changes add no rounding. A playhead carries the
fraction of every advance, so a million 512-frame blocks at 44.1 kHz land exactly where one advance
by the total would. Both are property-tested.

**Real-time safety.** After a session starts, nothing on the render or port path allocates, locks,
logs or performs I/O. `crates/lilyplay/tests/realtime.rs` measures it with a counting allocator over
6,000 audio blocks and 200,000 port wake-ups of seeks, speed changes, mute, solo, pause and stop:
**zero allocations**.

**Dragging the position.** A slider asks for a seek per pointer move. The IDE keeps one seek in
flight and replaces any still waiting with the newest (`playbackStore.ts`), and redraws following
only when the sounding notes change, not on every 50 ms state; `tests/native.rs` sends 20,000 seeks
to a playing session on the real device and still sees a pause within one block.

## 5. Backends

### 5.1 The synthesizer on the audio device — the default on every platform

The audio callback is the clock. Two voices can render:

- **The proofreading voice** (`voice::ProofreadingVoice`): asset-free, always available. Sixty-four
  voices of band-limited wavetables, one timbre family per eight General MIDI programs, a pitched
  noise burst on channel 10, velocity, volume (CC 7), expression (CC 11), pan (CC 10), pitch bend
  (±2 semitones) and the sustain pedal (CC 64). It is a proofreading tone, not an orchestra.
- **A SoundFont 2 bank the user supplies** (`soundfont`, through `rustysynth`): up to 1 GiB, read and
  validated off the audio thread. A file that fails to load is reported and the proofreading voice
  plays instead. `.sf3` is not supported.

**Level.** Both voices render conservatively: a solo violin measured −32 dBFS RMS with peaks near
−20 dBFS with the proofreading voice and with MuseScore General alike, so that a tutti summed on one
bus does not clip. `engine::Engine` therefore raises every block by `REFERENCE_GAIN_DB` (+12 dB) and
the requested volume (−30 to +12 dB, `Control::request_volume_db`), and a peak limiter — instant
attack, 150 ms release, no look-ahead — holds every sample under −1 dBFS. A volume change is ramped
across one block. The limiter allocates nothing and is inside the real-time allocation test.

### 5.2 Platform MIDI ports — additional

CoreMIDI, WinMM and the ALSA sequencer, through `midir`. Offered only when ports exist. A dedicated
thread sleeps until at most 5 ms ahead and plays everything due; timing is the monotonic clock's.

### 5.3 Neither

A machine with no audio device and no MIDI port has no playback, and says so. Headless CI machines are
such machines; the tests that need a device accept its absence as the reported state.

## 6. Score and source following

Following highlights only what evidence supports.

### 6.1 The evidence: the performance trace

`crates/lilyplay/performer/lilyforge-performance.ly` (GPL-3.0-or-later, like the probe) is a Scheme
performer in every `Voice` of a MIDI translation. Loaded through `-dinclude-settings`, it writes one
line per performed `note-event` — score ordinal, exact moment and grace part, sounding key after
`\transposition`, staff and voice ids, origin line, character and file — to `{stem}.performance`
beside the MIDI file, versioned by its header. Format 2 adds one record, `slide`, which marks the
note before it as a step of a glissando's run (§12.2); the reader still reads format 1, which a
build cached before it may hold. A build loads it when `build/run` asks for
`performance-trace`, and **every** build of a target a session is proofreading loads it, so a
rebuild stays followable. A build that also loads `groblens`'s probe loads both through one
settings file. `lilybuild` confirms the trace as a `performance` artifact by the same freshness rule
as everything else.

Facts the format rests on, observed on LilyPond 2.24.4 and 2.26.0 and held by
`crates/lilyplay/tests/performance.rs`:

- the MIDI written with the performer is **byte-identical** to the MIDI written without it;
- chord members arrive separately, each with the origin of its own pitch;
- MIDI ticks are `⌊moment · 4 · ppq⌋` — a quintuplet sixteenth at 384 PPQ, 76.8 ticks, is written 76;
- LilyPond moves a grace note into the ticks of the note before it (`c4 \grace d8 c4`: the grace sounds
  at tick 340 of 384), so its tick cannot be derived from its moment;
- a tied continuation is performed as an event with no note-on of its own;
- a note written by `#(make-music …)` carries the origin of the `#(`, and a note inside
  `\unfoldRepeats` carries the same origin at each of its moments;
- a score without `\midi` performs nothing, so ordinals count exactly the MIDI files, named
  `stem.midi`, `stem-1.midi`, …;
- origins name files absolutely when the entry is given absolutely, as `lilybuild` gives it;
- a missing or unwritable trace path leaves the build exactly as it would have been.

### 6.2 The mapping

`lilyplay::mapping::ScoreMapping` pairs each note-on with trace notes of the same key at the tick
their moment implies, restricted to the note-on's staff when its MIDI track is named after one
(`fl:` for `\new Staff = "fl"`). A note-on with no ordinary match is paired with the nearest grace
note of the same key whose main moment follows within a whole note.

| Evidence of one pairing | When |
|---|---|
| `exact` | Key, tick and a single origin agree. |
| `partial` — `grace` | A grace note: its timing is LilyPond's derivation, not its moment. |
| `partial` — `no-origin` | LilyPond reported no origin for the event. |
| `partial` — `scheme` | The origin's first character is `#` or `$`: a Scheme expression made the note. Decided by the bridge, which reads the source. |
| `ambiguous` | Candidates name more than one origin — a unison between unnamed staves. Every note-on of the unison stays ambiguous. |

| State at a position, or for a location | Meaning |
|---|---|
| `exact` | Everything sounding (in a rest: the latest onset) maps exactly; a location sounds once. |
| `partial` | Something sounding is partial or unmapped; a location's only match is partial. |
| `ambiguous` | Something sounding is ambiguous; a location sounds more than once. |
| `unavailable` | No trace, nothing mapped here, or a location no note was written at. |

Nothing unmapped is ever given a neighbour's origin, and the editor draws nothing for `unavailable`.

### 6.3 In the IDE

The editor decorates every sounding origin in every open document — solid for exact, dashed
otherwise — and, while playing, keeps the active editor's sounding note in view without opening
files. The preview highlights the same origins' regions through the point-and-click map of the
build being played, while the session is current. **Playback: Play from Cursor** asks
`playback/locate` for the note at the caret and starts there, choosing, of several occurrences, the
first at or after the playhead. The Playback panel says which state following is in and why.

## 7. Stale artifacts and rebuild continuity

A session belongs to one MIDI file of one build of one target.

- **Stale.** When a newer build of that target records a MIDI file (`stale: newer-build`), or the
  editor changes a file the trace names (`stale: source-edited`), the session pauses once and every
  state it publishes carries the reason. The panel shows it above the transport in words. A
  proofreader may press Play again — the warning stays — but nothing continues silently as though
  the artifact were the source.
- **Anchor.** While the session is current, the editor keeps a decoration on the first sounding
  origin; when it goes stale the decoration stops following playback and Monaco carries it through
  the edits.
- **Resume.** `playback/resume` opens the newer build with the same output, speed, mute and solo
  (tracks matched by name), closes the stale session, and positions the new one paused:

  | `remap` | Chosen when |
  |---|---|
  | `anchor` | The anchor's note sounds exactly once in the new artifact. |
  | `anchor-nearest` | It sounds several times: the occurrence nearest the old position. |
  | `nearest-verified` | It does not map: the latest onset at or before the old position whose notes all map exactly. |
  | `start` | Nothing verified precedes the old position. |

`crates/lilybridge/src/domain/playback/tests.rs` runs this loop end to end against a real LilyPond
and the default audio device: build with a trace, open, locate, seek, edit, rebuild without asking
for a trace, go stale, resume at the note one bar later.

## 8. Measurements

Taken on 2026-09-14 on the macOS development machine (Apple M3 Max, macOS 14.6, built-in speakers at
48 kHz, release build) with the prototype in the ADR's working notes, before `lilyplay` existed.
Windows and Linux figures come from the qualification runs and are
recorded there, not assumed here.

| Measurement | Result |
|---|---|
| `cpal` 0.17.3 host / default device | CoreAudio / built-in speakers, 2 ch, 48 kHz, `f32`, buffer 15–4,096 frames |
| Audio callback interval, 512 frames (n = 412) | p50 10.666 ms, p95 10.707, p99 10.715, max 10.740 |
| Reported callback-to-playback latency | 10.667 ms |
| A request stored in an atomic, observed by the callback (n = 199) | p50 4.5 ms, p99 10.66, max 10.66 |
| ⇒ play/pause, request to audible | ≤ 21.4 ms (one block + output latency), target < 50 ms |
| Stream build / first callback | 26.7 ms / 36.9 ms |
| `midir` 0.11.0 initialise and enumerate | 14.5 ms, **0 output ports** |
| Thread `sleep` lateness, 1,500 deadlines 2 ms apart | p50 0.70 ms, p99 1.01, max 1.18 |
| `sleep` to within 1 ms, then spin | p50 0.000 ms, p99 0.019, max 4.03 |
| `rustysynth` 1.3.6, 512 frames at 48 kHz, 4,000 blocks | p50 0.088 ms, p99 0.196, max 0.462 (budget 10.667) |
| `rustysynth` allocations over those blocks, with note and program churn | **0** |
| `cpal` 0.18.2 in the workspace graph | refused: `windows` 0.62 duplicates Tauri's 0.61 |
| `cpal` 0.17.3 + `midir` 0.11.0, `windows` pinned 0.61.3 | `cargo deny` bans, licences, sources, advisories: ok; checks for `x86_64-pc-windows-msvc` |

The instrumentation trace (§6) was prototyped the same day against a two-staff score with a grace
note, a tuplet, a volta repeat, two voices and a tempo change, and against `\unfoldRepeats` and a
Scheme-built note.

### 8.1 Position drift and highlight latency

The drift between the audible position and the one the IDE shows is bounded and documented, and a
highlight appears within 100 ms of the mapped position.

- **Timing never waits for the interface.** The scheduler advances by the audio callback's clock
  (§4); the bridge reads the session's atomics every 50 ms and publishes `playback/state` only when
  something changed. Nothing the webview does, or fails to do, reaches the render path.
- **Drift is bounded and does not accumulate.** The IDE shows the latest sample, not an
  extrapolation, so while playing the position shown is at most one publication interval (50 ms)
  plus event delivery behind what is heard, and each sample replaces the last rather than adding to
  it. A requested seek is shown at once (§4).
- **Highlight latency** is that interval plus two costs measured on the macOS development machine
  on 2026-09-16:

  | Step | Measured | Test |
  |---|---:|---|
  | what sounds now — worst case, a pedal held under 200,000 notes (release) | ≤ 0.17 ms | `lilyplay::mapping::tests::following_a_pedal_under_two_hundred_thousand_notes_is_inside_the_highlight_budget` |
  | redrawing a 64-note tutti across 20 open 1,200-line parts (real Monaco models, Vitest; slowest of 50) | ≤ 1.3 ms | `apps/lilyforge/src/playback/usePlaybackFollowing.budget.test.tsx` |

  so a source highlight follows the mapped position by at most about 52 ms plus delivery. The
  preview's highlight additionally resolves up to twelve origins through the point-and-click map,
  one resolution at a time; its wall-clock latency in a running webview has not been measured.

## 9. Licensing analysis

| Component | Licence | Relationship | Redistribution note for packaging |
|---|---|---|---|
| `cpal` 0.17.3 | Apache-2.0 | linked | Apache-2.0 notice. On Linux links the system `libasound` (LGPL-2.1) dynamically. |
| `midir` 0.11.0 | MIT | linked | MIT notice. On Linux links `libasound` dynamically. |
| `rustysynth` 1.3.6 | MIT | linked | MIT notice. |
| `coremidi`, `alsa`, `alsa-sys` (transitive) | MIT; Apache-2.0/MIT; MIT | linked | Notices. |
| `allocation-counter` 0.8.1 | MIT/Apache-2.0 | test binary only | Never shipped. |
| The proofreading voice | MIT OR Apache-2.0 | LilyForge's own code | No assets: every waveform is computed. |
| A user's SoundFont | the user's | read at run time from the user's path | **Nothing is bundled.** LilyForge never copies, caches or redistributes it. |
| The performer (§6) | GPL-3.0-or-later | loaded into LilyPond's Guile | Same rule and location as the probe: ADR-0010. |
| The interpretation (§12) | GPL-3.0-or-later | loaded into LilyPond's Guile | Same rule and location again: ADR-0010, ADR-0013. |
| LilyPond's `ly/articulate.ly` (§12) | **GPL-3.0-only** | `\include`d by name from the user's own installation | **Never copied into this repository and never redistributed.** The combination loaded into Guile is GPLv3 at run time; no LilyForge binary is affected, because nothing here is linked. [LICENSING.md](LICENSING.md) §5. |

No LGPL or GPL code is linked into a LilyForge binary: `oxisynth` and `fluidlite` (LGPL-2.1) were
rejected for that reason (ADR-0012), and `libasound` is the operating system's own shared library.

## 10. Platform notes and build prerequisites

- **Linux** builds of anything with `lilyplay/native` need `libasound2-dev` and `pkg-config`; the CI
  workspace action installs them. At run time ALSA's default device is used, which on desktop
  distributions routes through PipeWire or PulseAudio.
- **Windows**: device enumeration may stall while Windows 11's MIDI service starts on first use
  (microsoft/MIDI #1076), so enumeration never runs on a thread that serves the interface.
- **macOS**: no permission is required to play audio or to enumerate MIDI destinations.

## 11. Limitations

- The proofreading voice approximates instrument families; balance and timbre are only as good as a
  supplied SoundFont.
- Bars and beats are counted from the file's time signatures as if each change fell on a bar line; a
  mid-bar change makes the display disagree with the printed score. It is a display, never used for
  following.
- A seek re-strikes held notes at the target but does not reconstruct a note's attack phase or a
  sustain pedal's held releases.
- Speed is limited to 25–200 %.
- Volume applies to the synthesizer only; an external synthesizer on a MIDI port keeps its own level.
- Instruments reach a SoundFont through General MIDI program numbers and, for drum kits, bank 128;
  LilyPond writes no other bank select. A bank not laid out in General MIDI plays the wrong presets,
  and a missing program falls back to bank 0, then to the bank's first preset, without a warning.
- LilyPond's default MIDI dynamics are narrow (`\p` to `\ff` spans about 25 velocity steps on a
  violin); the `midi-dynamics` builtin snippet widens them in the score.
- Following needs a build that carried the performance trace. The first build of a target opened for
  proofreading may not have; the panel offers **Rebuild with following**.
- A build that loads the performer is treated like any `include-settings` build by `lilybuild`: its
  artifacts are confirmed by freshness even when LilyPond exits non-zero (the probe's survivability
  rule, `lilybuild::process`). Its status still reports the failure.
- The resume anchor exists only in a file open in the editor while the session was current; without
  it, resume falls back to the nearest verified onset.
- Mute and solo address MIDI tracks, which LilyPond writes per staff: two voices on one staff mute
  together.
- The interpreted mode's own limits are in §12.4.

## 12. The two readings of a score

[ADR-0013](adr/0013-expressive-midi.md). **LilyPond interprets; LilyForge does not.**

What LilyPond writes for a `\midi` block by default is a poor reading of the score, and the gap is
not where it is usually assumed to be. Measured on 2.24.4 and 2.26.0, by compiling a score carrying
one of each mark and reading the bytes:

- LilyPond **already performs** single-note articulations. `ly/script-init.ly` gives `staccato`
  (half length, `+4` velocity), `staccatissimo` (an eighth of a second, `+6`) and `portato` (three
  quarters) a `midi-length`, and `accent` and `marcato` a `midi-extra-velocity`. A `c4-.` at
  quarter = 90 sounds 192 ticks of 384, unaided.
- LilyPond performs **nothing** for slurs and phrasing slurs, for `\trill`, `\startTrillSpan`,
  `\prall`, `\mordent` and `\turn`, for `\glissando`, or for any fermata.
- A tremolo — `c4:16` or `\repeat tremolo 8 { c32 g32 }` — sounds as **one held note**.

### 12.1 The mode

A session plays one of two readings, and says which:

| Mode | What it plays |
|---|---|
| **as written** (the default) | The MIDI LilyPond writes unaided. |
| **interpreted** | The MIDI LilyPond writes with `lilyplay`'s interpretation loaded. |

Nothing is interpreted unless the proofreader asks. Switching requests a build in the other mode and
reopens the session on its MIDI at the same position, with speed, mute and solo preserved. The two
modes occupy **distinct cache entries** — `lilybuild`'s cache key hashes the command line's
fingerprint, and the settings file's name states the mode — so after the first build of each, the
switch runs no LilyPond at all. A build in the other mode is never presented as a *stale* artifact:
it is a deliberate change of mode, and nothing about the score changed.

The mode is a **session** property. It is never written into the user's source, never into the
manifest, and never remembered across projects. Headlessly it is `lilyforge build --expressive`
([CLI.md](CLI.md) §4.2), which produces the same artifact for export without the IDE.

### 12.2 How it works

`crates/lilyplay/performer/lilyforge-expressive.ly` (GPL-3.0-or-later, embedded as
`lilyplay::expressive::EXPRESSIVE_SOURCE`) is loaded through `-dinclude-settings`, beside the
performer and `groblens`'s probe, in the mechanism ADR-0006 and ADR-0010 already established.

It replaces LilyPond's three score handlers — `toplevel-score-handler`, `book-score-handler` and
`bookpart-score-handler`, so a score inside `\book` or `\bookpart` cannot escape it. **Every score
carrying a `\midi` becomes two**: the score as written, with its `\header` and every output
definition that is not `\midi`, and a `\midi`-only clone whose music is interpreted. A `\midi`-only
score is interpreted in place; a score without one is untouched.

A `\midi`-only score prints nothing, so **engraving is unreachable by construction** — and the count
of MIDI files, with it the ordinals the performance trace counts, is unchanged.

Three passes run on the clone, in this order:

1. **Glissando**, LilyForge's own, because nothing performs one. **A glissando lasts its written
   note's whole length**: the note and a run of copies share it in equal parts, the written pitch
   first, landing exactly on the next note's onset and pitch. The run is chromatic up to `lf:glissando-maximum`
   notes (default 24) and strides evenly beyond it. Each copy carries the music property
   `lilyforge-slide`, which reaches the performer through `\articulate` and becomes the trace's
   `slide` record; playback sounds the marked run as one bend (§12.3). A semitone has no pitch
   between its notes, so its run is a single copy of the written note **tied** to it: the MIDI file
   holds the note as written, and the trace still records the marked copy, which tells playback the
   note slides.
2. **Fermata**, LilyForge's own, because nothing performs one and `articulate.ly`'s own header lists
   it as a TODO. The beat slows — `tempoWholesPerMinute` in `Score`, by 3/2, 2, 3 or 4 depending on
   the kind — for exactly the length of the marked event, and is restored after it. **No written
   duration changes**, so bar checks still hold and a voice without the mark stays in step with one
   that has it.
3. **`\articulate`**, LilyPond's own `ly/articulate.ly`, `\include`d **by name** from the installed
   LilyPond and resolved with `ly:find-file`. It contributes the slur and phrasing-slur distinction,
   the ornaments, tremolo unfolding, grace timing and the *rall.* family.

Every pass runs inside a `catch`. A raising pass warns once, naming the score, and **that score is
performed exactly as written**; an unwritable settings file means a build without the mode, with a
`tracing::warn!`; a LilyPond with no `articulate.ly` warns once, keeps the two passes LilyForge
writes, and the panel repeats what was unavailable. No failure of the interpretation may fail a
build that would otherwise have succeeded.

An expressive build is an `include-settings` build like any other, so `lilybuild` already covers it:
`artifact.rs`'s prediction of the MIDI file and the performance trace keys on `include-settings`
being present, and `process.rs`'s survivability relaxation — confirm artifacts by freshness even on
a non-zero exit, so a failing Scheme include cannot hide a score LilyPond really wrote — keys on the
same thing. Neither needed changing. The cache key did (§12.3): it named the settings file only by
its path, so an entry built with an older copy of the interpretation stayed a hit.

The seven facts the file is written around — the replaceable handlers, the printless `\midi` score,
the `length` cache that dilates music by half if left stale, why a fermata must not be lengthened,
2.24's refusal to multiply a duration, `tempoWholesPerMinute`'s two types, and the trace surviving
the rewrite — are recorded in `crates/lilyplay/src/expressive.rs`'s module documentation, because
they are the reasons the file is written the way it is.

### 12.3 What it changes about hearing versus reading

**Repeats are unfolded.** `\articulate` unfolds every repeat so that its time stealing can work, so
the interpreted performance is **longer than the printed score**: a volta repeat is heard twice and
printed once. The panel says so in a sentence, not a tooltip, because a proofreader counting bars by
ear needs to know before they start.

Following keeps working. Notes an ornament or a slide adds are copies of the written note, so they
carry its origin, and the trace's note count still equals the MIDI's note-ons. §6.2's mapping is
amended in one place: **consecutive onsets of one origin, with no other origin between them on the
same track, count as one occurrence**. A trill, a tremolo, a glissando and its slide are each one
place in the source, so **Play from Cursor** on one is `Exact` rather than `Ambiguous`. The two
passes of an unfolded repeat stay two — they are separated by other origins, and they are genuinely
two moments.

**A glissando slides.** The MIDI file keeps the chromatic run, because nothing LilyPond performs
writes a pitch bend of the music's own, and a run of struck semitones is not what a glissando
sounds like — between two neighbouring tones it is one struck semitone and nothing else. When an
interpreted session opens, `lilyplay::slide::render` replaces each run the trace marks with what it
stands for: the written note, held until the target's onset, bending in a straight line from its
own onset to the target's pitch — **a glissando lasts its written note's whole length**, and the
run is the same line in semitone steps — with 32 bend events per semitone, at most one per tick,
and the bend restored before the target sounds. A leap wider than two semitones sets registered parameter 0,
the bend range, before the written note and restores the General MIDI default after the target's
onset; `ProofreadingVoice` and `rustysynth` both honour it, and a seek restores it as a whole
parameter write rather than replaying its controllers in numeric order, which would enter the range
before selecting the parameter. This is **the one rewrite playback makes** (ADR-0013, amended): the
interpretation still decides where the slide starts and where it lands.

A bend moves every note of a channel, and LilyPond gives a staff one channel, so a run keeps its
chromatic steps when another note of the channel sounds between the written note's onset and the
target's, when the channel already bends there (a microtonal note), or when the leap is wider than
two octaves — and the panel's caveat says how many did. Without a trace nothing is marked, and every
glissando keeps its run; the caveat says that too. `lilybuild`'s cache key hashes the settings file
and every file it includes, so a build made with an older copy of the interpretation or the
performer is rebuilt rather than served.

### 12.4 Limits

- A glissando **between chords** is left exactly as written, and so is one into a rest, a skip, a
  multi-measure rest or the end of the music, or onto the note's own pitch.
- The beat a fermata slows is tracked from the music in **written order**, starting at LilyPond's own
  quarter = 60. A tempo change written after a fermata but sounding before it — a layout no engraver
  produces — is not seen.
- `\articulate` is LilyPond's, and its own behaviour is inherited whole: an unslurred note is
  shortened to 7/8, the *rall.* family is driven by text, and a non-integer tremolo warns.
- Everything in §11 still applies.

### 12.5 Measured costs

Measured on 2026-09-19 on the macOS development machine (Apple M3 Max), LilyPond 2.26.0, comparing a
build with the interpretation against the same build without it:

| Fixture | As written | Interpreted | Change |
|---|---|---|---|
| `fixtures/generated/dense-orchestral-page.ly` with a `\midi` | 0.61 s | 0.69 s | **+13 %** |
| `fixtures/generated/multi-movement.ly` | 1.25 s | 1.43 s | **+14 %** |

Both are inside the 25 % budget. The largest interpreted artifact the corpus produces is
`large/dense-orchestral-page`'s: 1,110 events and 5,227 bytes, 0.1 % of `smf::Limits::DEFAULT`'s
two-million-event bound. `crates/lilyplay/tests/expressive.rs` re-measures that on every run and
prints it.

Nothing on the real-time path changed: `lilyplay`'s scheduler, engine and voices are untouched, and
an interpreted timeline is an ordinary timeline with more events in it.
