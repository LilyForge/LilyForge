# Proofreading by ear

LilyForge can play the MIDI file LilyPond writes for a score, and show you in the source and in the
preview which notes are sounding. It is a proofreading aid — for hearing a wrong note, a wrong rhythm
or a missed entry — not a sequencer: nothing you do in the transport changes the MIDI file or your
source.

## Something to play

LilyPond writes a MIDI file for every `\score` that contains a `\midi` block:

```lilypond
\score {
  \new Staff = "flute" \relative c'' { c4 d e f | g1 }
  \layout { }
  \midi { }
}
```

Build the target as usual. The **Playback** panel (Authoring, in the bottom dock) offers the newest
build of the Preview's target that wrote a MIDI file; choose **Open** to load it. The Artifact
Manager's **Play** does the same for any MIDI file in its list.

## The transport

**Play**, **Pause** and **Stop** do what they say; the slider moves the playhead, and the time, bar,
beat, time signature and tempo follow it. **Speed** slows a passage down to a quarter of its tempo
or speeds it up to double, without touching the file. The **volume** slider beside it sets the
level from −30 to +12 dB for this session; **Settings › Playback › Volume** sets the level every
session starts at. However loud you set it, a full orchestra is held just below distortion rather
than clipped. Each staff has **M** (mute) and **S** (solo): soloing a staff silences every other;
muting it silences just that one.

From the Command Palette: **Playback: Play/Pause** (<kbd>⌘</kbd>/<kbd>Ctrl</kbd>+<kbd>⌥</kbd>/<kbd>Alt</kbd>+<kbd>M</kbd>),
**Playback: Stop**, **Playback: Play from Cursor** — start from the note under the caret — and
**Playback: Close Session**.

## What you hear

With no further setup LilyForge plays through your computer's default audio output with its own
**proofreading voice**: a clear, simple sound with a different colour for each family of
instruments. It needs no downloads and works offline. For realistic instruments, point
**Settings › Playback › SoundFont** at a SoundFont 2 (`.sf2`) file you already have — a General
MIDI bank installed with MuseScore or FluidSynth, for example. LilyForge ships no sound bank of its
own. **Backend** can instead send the notes to a MIDI port, to play them on a hardware or software
synthesizer.

Changing **Backend**, **Device**, **SoundFont** or **Volume** in Settings applies to the session
that is playing at once: LilyForge reopens it on the new output at the same place, playing or paused
as it was. The line under the transport names the output and the voice in use — *SoundFont
MuseScore_General*, say — and if the new output cannot be opened, the panel says why and the
session goes on with the one it had.

**Which instrument plays each staff** is the `midiInstrument` you set in the score, as a General MIDI
program: `\set Staff.midiInstrument = "violin"`. A SoundFont is used through the same General MIDI
numbering, so a General MIDI bank — FluidR3_GM, GeneralUser GS, MuseScore General — plays the right
instruments with no setup, and a bank laid out differently plays the wrong ones. A staff without
`midiInstrument`, or with a name LilyPond does not know, plays piano.

If no audio device is available, the panel says so rather than playing silence.

## Dynamics

LilyPond turns `\p`, `\f` and the rest into how hard each note is struck, but by default over a
narrow range, and a note with no dynamic at all is already played between *mf* and *f*: adding `\f`
to a passage changes almost nothing you can hear. To hear dynamics clearly, replace the `\midi { }`
block of your `\score` with the **MIDI: wider dynamics** snippet (Quick Insert, or the Snippet
Manager), and give each part a starting dynamic. It changes only the MIDI file LilyPond writes, never
the engraved score; rebuild and choose **Resume in the new build** to hear it.

## Following the score

When a build carries a *performance trace*, LilyForge highlights the notes that are sounding: in
every open editor, and in the preview. Choose **Rebuild with following** if the panel says following
is unavailable. From then on, every build of that target carries the trace while you proofread.

The panel always tells you how far to trust the highlight:

- **Exact** — every sounding note is tied to the place in the source that wrote it.
- **Partial** — something is tied with a limitation: a grace note, whose timing LilyPond derives
  from its neighbours, a note made by Scheme code, or a note LilyForge could not tie to anything.
  Uncertain highlights are drawn with a dashed outline.
- **Ambiguous** — a note could have come from more than one place, such as two unnamed staves in
  unison. Giving each staff a name (`\new Staff = "oboe"`) removes the ambiguity. In the other
  direction, **Play from Cursor** on a note inside an unfolded repeat starts from its next
  occurrence.
- **Unavailable** — nothing is highlighted. LilyForge never guesses.

## When you find a mistake

Pause, fix the source and rebuild. As soon as you edit a file the MIDI came from, or a newer build
finishes, the panel warns that what you hear is no longer the current source, and pauses. Choose
**Resume in the new build**: LilyForge reopens the new MIDI file with the same output, speed, mute
and solo, and places the playhead on the note you were hearing — even if your edit moved it. If that
note can no longer be found, it resumes from the nearest earlier moment it can tie to the source
exactly, or from the start, and tells you which.

## From the command line

`lilyforge playback devices` lists what your computer can play through, and
`lilyforge playback play build/score.midi --from 30 --until 45 --speed 75 --volume -6` plays a
passage.
`lilyforge midi inspect FILE` shows what a MIDI file contains. See
[the command line](command-line.md).
