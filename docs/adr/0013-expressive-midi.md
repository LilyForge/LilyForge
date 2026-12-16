# ADR-0013 — Expressive MIDI is produced by LilyPond, as a second score that only sounds

**Status**: Accepted

## Context

Playback (ADR-0012) plays the MIDI a build wrote. That file is a poor reading of the score, and the
gap is not where it is usually assumed to be. Measured on LilyPond 2.24.4 and 2.26.0:

- LilyPond **already performs** single-note articulations: `ly/script-init.ly` gives `staccato`,
  `staccatissimo` and `portato` a `midi-length` and `accent` and `marcato` a `midi-extra-velocity`.
- LilyPond performs **nothing** for slurs and phrasing slurs, trills, trill spanners, pralls,
  mordents, turns, glissandi or fermatas — and a tremolo, written `c4:16` or `\repeat tremolo`,
  sounds as **one held note**.
- LilyPond ships `articulate.ly`, which covers the slur/phrasing-slur distinction, the ornaments,
  tremolo unfolding, appoggiatura and acciaccatura timing, and *rall.*/*a tempo*. It covers neither
  glissando nor fermata, and it is **GPL-3.0-only**.
- `\articulate` rewrites music, so applying it to a `\score` changes what is **printed** as well.
- The parser variables `toplevel-score-handler`, `book-score-handler` and `bookpart-score-handler`
  can be replaced; `ly:score-music`, `ly:score-output-defs`, `ly:make-score` and
  `ly:score-add-output-def!` exist on both releases; an output definition's kind is
  `output-def-kind` in its scope; and a score carrying only `\midi` prints nothing.
- `Music::get_length` caches its result in the `length` property, and a score's music has already
  been measured when a handler receives it. Rewriting durations under a stale cache dilates the
  music by half — notes sound their written length while the compensating skips use the new one.
- Lengthening a fermata desynchronises a voice that does not carry the mark from one that does and
  invalidates every bar check after it. Slowing `tempoWholesPerMinute` for the length of the marked
  event does neither: it is heard by every context and changes no written duration.
- The trace survives the rewrite: notes an ornament or a slide adds are copies, so they carry the
  written note's origin.
- `lilybuild`'s cache copies each build's artifacts into its own entry, keyed on the command line's
  fingerprint among other things.

## Decision

1. **LilyPond interprets; LilyForge does not.** Expressive MIDI is an instrumented build, in the
   mechanism ADR-0006 and ADR-0010 already established, not a transformation in `lilyplay`.
2. **A score that sounds, beside the score that draws.** A settings file loaded through
   `-dinclude-settings` replaces the three score handlers. Every score with a `\midi` becomes two:
   the score as written, carrying every output definition that is not `\midi`, and a `\midi`-only
   clone whose music is interpreted. The clone prints nothing, so engraving is unreachable by
   construction and the count of MIDI files, with it the trace's ordinals, is unchanged.
3. **Order**: glissando, then fermata, then `\articulate`. The `length` cache is invalidated before
   and after. A glissando fills its written note with a run to the next note's pitch and slides
   only into a note; a fermata slows the beat for the length of the marked event.
4. **`articulate.ly` is included by name from the user's LilyPond**, never vendored or
   redistributed. If it is absent the build says so and keeps the two passes LilyForge writes.
5. **An explicit mode.** Interpretation unfolds every repeat, so what is heard stops matching what
   is printed; the interface says so, and nothing is interpreted by default.
6. **Survivability, as for the probe.** Any failure in any pass leaves the score exactly as
   written and the build exactly as it would have been.
7. **The engraving claim is tested, not asserted**: every fixture compiles with and without the
   file and the SVG must be byte-identical, on every supported release.

## Alternatives considered

- **Interpreting in `lilyplay`, over the timeline.** A performer does see the marks, so it is
  feasible, and it would give an instant toggle. But LilyForge would own musical rules LilyPond
  already has, what is heard would stop being an exportable artifact, and unfolding repeats at
  playback time is sequencing ([NON-GOALS.md](../NON-GOALS.md) §4).
- **Writing both MIDI files in one build.** Instant switching with no musical rules in Rust, but it
  doubles score ordinals and changes artifact prediction and what "score" means in the panel, and
  the cache already makes the second switch a hit.
- **Asking the author to write `\articulate`.** It changes what is printed, or demands a second
  `\score` and a second MIDI file, and it edits the user's source.
- **Vendoring `articulate.ly`.** Redistributing GPL-3.0-only text for no gain over including it.

## Consequences

- The interpretation is LilyPond's own, and the result is a real MIDI file: exportable, and the
  same performance `\articulate` gives anyone.
- Engraving is provably untouched, and following keeps working: added notes carry the written
  note's origin.
- **Negative:** repeats are unfolded, so the heard performance is longer than the printed score.
- **Negative:** one written note can sound many times, which `mapping::locate` reports as
  `Ambiguous` until consecutive onsets of one origin count as one occurrence.
- **Negative:** switching modes needs a build — a cache hit after the first.
- **Negative:** the file uses LilyPond's internal Scheme API. Two portability traps are already
  known: 2.24 cannot multiply a duration by a factor, and `tempoWholesPerMinute` takes a moment on
  2.24 and an exact rational on 2.26. Every new release must pass the differential again.
- **Negative:** glissando and fermata are LilyForge's own musical rules, small but ours; a
  glissando between chords, or into a rest, is left as written.
- **Negative:** a glissando sounds continuous only in LilyForge's playback — see the amendment. The
  exported MIDI file keeps the chromatic run.

## Amendment — 2026-09-28: a glissando slides

Heard in use: the chromatic run the glissando pass writes is not a glissando. Between neighbouring
tones it is a single struck semitone; across a wider leap, a fast scale. A continuous slide needs a
held note and a pitch-bend ramp, and nothing LilyPond performs writes a pitch bend of the music's
own, so the interpretation alone cannot produce one.

Decision 1 is narrowed, not reversed. **LilyPond still interprets**: the glissando pass decides
the slide's shape — it lasts its written note's whole length, from the note's onset to the
target's — writes it as a run in equal parts, and marks each step of the run (`lilyforge-slide`,
recorded by the performance trace as a `slide` record).
**Playback renders one thing**: `lilyplay::slide` replaces a marked run with the written note held
to the target's onset and a continuous bend into the target's pitch, setting the bend range with
registered parameter 0 when the leap needs more than the General MIDI default. It adds no musical
rule of its own, and where a bend would move another note of the channel, or the channel already
bends, it keeps LilyPond's run and says so. A semitone, which has no pitch to put in a run, is
written as the note tied to a marked copy of itself: the MIDI file holds the note as written, and
the marked copy tells playback that the note slides.

Alternatives considered: **finer microtonal steps in the `.ly`** keep everything in LilyPond, but
every step is still a new attack — a stutter on a piano, a tremolo on strings; **interpreting the
glissando entirely in `lilyplay`** would move the musical decisions out of the interpretation for no
gain over rendering what it marked.
- **Negative:** `articulate.ly` is GPL-3.0-only, so the combination loaded into Guile is GPLv3 at
  run time. [LICENSING.md](../LICENSING.md) must say so.

## References

- [MIDI-PLAYBACK.md](../MIDI-PLAYBACK.md), [NON-GOALS.md](../NON-GOALS.md) §4,
  [LICENSING.md](../LICENSING.md)
- ADR-0006, ADR-0010, ADR-0012
- LilyPond 2.26 `ly/articulate.ly`, `ly/script-init.ly`, `ly/declarations-init.ly`,
  `scm/lily/lily-library.scm`
- The release process
