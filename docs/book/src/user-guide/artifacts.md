# Artifacts

What your builds produced, where it came from, and what you can do with it.

## The Artifact Manager

The **Artifacts** panel lists every file this session's builds produced. It is built from the build
history, not from a scan of the output directory — which is why each row can say things a scan could
not:

| Column | What it answers |
|---|---|
| Artifact | The file name |
| Kind | Score, a numbered page, a cropped image, a log, MIDI, the build manifest, a trace |
| Target | The entry point, profile and output role that produced it |
| LilyPond | The installation that engraved it, by version |
| Built | When |
| Size | How large |
| Problems | How many diagnostics that build reported |
| State | Current, superseded by a later build of the same target, or missing |

Filter by target, and include superseded artifacts when you want to compare a build against its
predecessor.

## What you can do with a row

- **Preview in LilyForge** — show that page in the preview pane.
- **Open with the system application** — hand the file to whatever your desktop uses for it.
- **Reveal in the file manager** — show it in Finder, Explorer or your file manager.
- **Print** — LilyForge hands the file to the system application and you print from there. No
  desktop platform exposes printing headlessly, so this is the honest route rather than a button
  that pretends otherwise.
- **Copy path** — the absolute path, resolved by LilyForge rather than guessed.
- **Export a copy** — copy it somewhere you choose. The original and the build cache are untouched.
- **Compare geometry with…** — pick a second build of the same target and LilyForge opens the
  comparison in the Spacing panel, using the same diff engine the debugger already uses.
- **Show this build's log** — the log of the build that produced *this* file, which is usually not
  the newest one. A banner says which build you are looking at, and one press goes back to
  following the latest.

An action your build of LilyForge was not granted the capability for is **not shown**. You will
never find a control here that does nothing when pressed.

## Cleaning

**Clean…** removes derived output. It always previews first: the confirmation names the directory,
how many files and how many bytes, taken from what LilyForge is actually about to delete. Your
sources are never touched, and everything removed is reproduced by building again.

## From a terminal

`lilyforge artifact list`, `lilyforge artifact export <FILE> <DEST>` and `lilyforge artifact clean`
do the same work headlessly, with one honest difference: a one-shot process has no session, so
`artifact list` lists the *files* in the output directory and says so. `lilyforge build --json` is
where a script gets real provenance.
