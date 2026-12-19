# New projects from an instrumentation

**Project: New From Template…** in the Command Palette opens the new-project wizard, which starts a
project in one of two ways; **Project: New From Instrumentation…** opens it on the second. The first step, **Starting
point**, offers six small templates, each with a drawing of its staves. **Custom instrumentation** builds a complete score and
parts project from a description of your ensemble, and shows you every file before it writes one.

## Describing the ensemble

Start from a preset — an orchestra, a string quartet, a wind quintet, a choir with piano, a jazz
combo — or from nothing, and add instruments from the catalogue. Each row of **Score order** can be
moved up or down among its neighbours. Tick rows at the same level and choose **Group selected** to
put them under a bracket, a brace, a choir bracket or a square bracket; groups can contain groups.

Choose an instrument to change its details:

- **Players** — two flutes become *Flute 1* and *Flute 2*, each with its own music and part. Two
  players can share one staff, where LilyPond's `\partCombine` prints *a2* and *Solo* for you.
- **Transposition** — the pitch a written `c'` sounds, in LilyPond's default note names: `bes` for a
  clarinet in B♭, `f` for a horn in F. Music is always entered at written pitch.
- **Staff type** — a single staff, a grand staff (two staves, or three with a pedal staff), a
  percussion staff, tablature with an optional notation staff, or a voice with lyrics.
- A **section** can have divisi staves, which stay hidden until you write music in them.

## Targets and layout

Choose which outputs the project builds — the full score, a smaller study score, and a part for
every player — with paper size, orientation and whether a score shows written or sounding pitch.
Choose the note names your source uses, how pitches are entered, the key and the time signature,
whether the music lives in one file per instrument, one shared file, or a single file, and whether
to add a house-style file every score and part includes.

## Review, validate and create

The last step lists every problem with the field it concerns, the files that will be created and
the exact source of any of them. **Validate with LilyPond** compiles the full score and the first
part with your installed LilyPond in a private folder, before anything is written where you chose;
changing anything cancels it.

**Create project** writes every file or none — a folder that already holds something is never
touched — and opens the project. Its build targets, their names, which one is the default and the
LilyPond version it needs are already declared, so you can build the score or any part at once.

The same projects can be generated from the command line with `lilyforge project generate`, from a
preset or from an `instrumentation.toml` you keep with the project. The complete format is described
in [`PROJECT-GENERATION.md`](../../../PROJECT-GENERATION.md).
