# Non-goals

> **Purpose**: state what LilyForge will deliberately not do, so that these questions are settled
> once instead of relitigated in every design discussion.
> **Audience**: contributors and users evaluating whether LilyForge fits their needs.

A non-goal is not a confession of weakness. It is a decision about where effort goes. Each entry
states the decision, the reason, and **what would have to change** for it to be revisited — because
a non-goal that cannot be revisited is dogma, and a non-goal with no stated condition is an excuse.

Where a non-goal is qualified by "in the initial scope", the scope in question runs to version
1.0; see [ROADMAP.md](ROADMAP.md).

---

## 1. LilyForge will not fork, patch or reimplement LilyPond

LilyPond is invoked as an **external program**, exactly as the user installed it. LilyForge does
not link against it, does not vendor its source, and does not embed `libguile`.

**Why.** A fork would have to be maintained against upstream forever, and would immediately
fragment the one thing the community shares: a common engraver whose output is reproducible.
Users must be able to compile with *their* LilyPond, including versions we have never tested.
Out-of-process invocation also keeps the licensing relationship clean
([LICENSING.md](LICENSING.md)) and makes multi-version support natural rather than exotic.

**Revisit if**: LilyPond upstream offers a supported embedding or introspection API making
in-process use both possible and maintainable — and even then, only as an *additional* backend
alongside external invocation, never as a replacement.

**See**: [ADR-0009](adr/0009-out-of-process-lilypond.md).

---

## 2. LilyForge will not implement a music engraving engine

We do not lay out music, break lines, or place objects. We observe, explain and control the engine
that does.

**Why.** LilyPond's engraver represents decades of typographic knowledge. Reimplementing it would
consume the entire project and produce something worse. More importantly it would defeat the
purpose: the value of LilyForge is that it explains what *LilyPond* did, and a reimplementation
would only ever explain what our own approximation did.

**Revisit if**: never, within this project's stated purpose. A tool that engraves music
independently is a different project and should be named differently.

---

## 3. LilyForge will not be a mouse-driven score editor

The source text is the source of truth. LilyForge will not offer note entry by clicking on a
staff as its primary input model.

**Why.** LilyPond's value proposition is a text-based, diffable, version-controllable,
scriptable source format. A graphical editor that writes notes by mouse either produces
machine-generated source that humans cannot maintain, or requires round-tripping between two
representations — which is where such projects historically fail.

Note the boundary carefully: **direct manipulation of layout is in scope and is a headline
feature.** Dragging an object in the preview to produce a minimal, correct `\override` in the
source is precisely what the Override Generator does. What is out of scope is *composing* by
mouse. Adjusting how existing music is engraved is a text transformation with a graphical
trigger; entering music is not.

**Revisit if**: a design emerges that generates idiomatic, human-maintainable LilyPond source for
note entry and never needs to round-trip. We are not aware of one.

---

## 4. LilyForge will not implement a MIDI sequencer or DAW features

No multi-track recording, no mixing, no virtual instruments, no piano-roll editing, no audio
plug-ins.

**Why.** These are large, mature problem domains served by good existing software, and they share
almost no infrastructure with score engraving. Adding them would double the project's surface
while improving nothing about engraving.

**Revisit if**: playback of the score *as a proofreading aid* proves necessary in user testing.
That is a bounded feature — play the MIDI LilyPond already produces, follow the score — and is
explicitly **not** what this non-goal excludes. Anything beyond synchronised playback of an
existing MIDI artifact needs an RFC.

**The bounded exception, as built** ([MIDI-PLAYBACK.md](MIDI-PLAYBACK.md),
[ADR-0012](adr/0012-midi-proofreading-playback.md)): LilyForge plays the MIDI file a build wrote and
highlights the source of what sounds when evidence supports it. Mute, solo and a 25–200 % speed
exist so a proofreader can isolate a line or slow a passage; none of them changes the artifact or
the source, and none is mixing. There is still no recording, MIDI editing, loop composition, piano
roll, effects, plugin or instrument hosting, and no bundled sound bank.

Expressive MIDI ([ADR-0013](adr/0013-expressive-midi.md)) extends that exception by exactly one
sentence: a proofreader may ask **LilyPond** for a MIDI file that plays the articulation, slurs,
ornaments, tremolos, glissandi and fermatas the score already says — the interpretation is
LilyPond's own `articulate.ly` plus two passes for the marks nothing performs, run as a second score
that only sounds, and the result is an ordinary exportable artifact. LilyForge itself still
interprets nothing: there is no dynamics shaping, no swing, no humanisation, no rubato beyond the
*rall.* family `articulate.ly` performs, and no per-note editing of a performance. A sequencer in
LilyForge remains excluded.

---

## 5. LilyForge will not implement MusicXML import or export in the initial scope

**Why.** MusicXML conversion is a substantial problem in its own right, and both directions are
already served: LilyPond ships `musicxml2ly`, and export is a large piece of work with a small
overlap with everything else on the path to 1.0. Doing it badly would be worse than not doing it,
because a lossy import produces source the user then has to repair by hand.

**Revisit if**: after 1.0, once the parser and semantic model are mature. The semantic model in
`lilyparse` is in fact most of what an exporter needs, so this becomes considerably cheaper later
than it is now. Requires an RFC.

---

## 6. LilyForge will not bundle LilyPond binaries in the initial scope

The user installs LilyPond themselves. LilyForge discovers it and reports clearly when it is
missing.

**Why.** Bundling means shipping a GPL-3.0-or-later program inside our distribution, taking on
platform-specific packaging of a large dependency across three operating systems, and pinning
users to whichever version we shipped. LilyPond users generally have LilyPond, and often have
strong opinions about which version.

**Revisit if**: first-run friction proves to be a genuine barrier for new users. The likely answer
is then a *guided installer* — detect, explain, offer to fetch from the official source — rather
than bundling. Either way it requires the licensing analysis to be revisited before release
explicitly.

---

## 7. LilyForge will not require an internet connection to function

Every feature — editing, building, inspection, provenance, the documentation — works fully
offline.

**Why.** Users write music on trains and in rehearsal rooms. Beyond that, a network dependency in
a creative tool is a reliability liability and a privacy exposure, and the discipline of working
offline forces good decisions: no CDN-loaded frontend assets, no remote code loading, a local
documentation build, a builtin database extracted from the local installation rather than fetched.

**Revisit if**: never for core functionality. Optional, clearly-labelled online extras — checking
for updates, browsing a community snippet collection — are permitted provided every one of them
degrades to a working offline application.

---

## 8. LilyForge will not collect telemetry by default

No usage analytics, no crash reporting, no phoning home, in the default configuration.

**Why.** Users did not ask to be measured, and a music engraving tool has no legitimate need for
it. Opt-out telemetry is data collection without consent regardless of how the dialog is worded.

**Revisit if**: never for opt-out collection. Any future diagnostic reporting must be **strictly
opt-in**, disabled unless the user actively enables it, must state exactly what is transmitted,
and must be inspectable before sending. Related: absolute filesystem paths are redacted from logs
that may be shared, which is a convention in [CONVENTIONS.md](CONVENTIONS.md), not merely a
courtesy. The full position is in [PRIVACY.md](PRIVACY.md).

---

## Related documents

- [VISION.md](VISION.md) — what LilyForge *does* aim to do.
- [ARCHITECTURE.md](ARCHITECTURE.md) — how the parts fit together.
- [ROADMAP.md](ROADMAP.md) — the order of work and what "initial scope" means.
