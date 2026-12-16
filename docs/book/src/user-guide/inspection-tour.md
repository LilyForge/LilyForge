# Inspect a slur

A short project takes you from a rendered slur to the source that sets its thickness, then through
a scoped change, verification and undo. It needs an installed LilyPond and works offline.

## Open the example

From a source checkout, copy `examples/inspection-tour/` to a writable directory and open the copy
with **Project: Open Folder**. The Project Explorer should list `score.ly` and `phrases.ily`, with
`score.ly` as the entry point.

You can also create a folder yourself and copy the two files below from this offline page. Keep
them together. No project manifest is required.

### score.ly

```lilypond
% SPDX-License-Identifier: MIT OR Apache-2.0
\version "2.24.3"
\include "phrases.ily"
\header {
  title = "Inspect a slur"
  subtitle = "Provenance, a scoped override, verification and undo"
  tagline = ##f
}
\paper { indent = 0\mm }
\score {
  \new Staff \tourMusic
  \layout { }
}
```

### phrases.ily

```lilypond
% SPDX-License-Identifier: MIT OR Apache-2.0
% First slur: an explicit thickness override. Second slur: the default, protected comparison.
tourMusic = \relative c' {
  \clef treble
  \key c \major
  \time 4/4
  \slurUp
  \override Slur.thickness = #2
  c4( d e g) |
  \revert Slur.thickness
  a4( g e c) \bar "|."
}
```

## Build and select the first slur

Build `score.ly` and approve execution if LilyForge asks whether you trust this project. The preview
should contain two measures and two upward slurs. The first is visibly thicker.

Choose **Rebuild with inspection** in the Grob Inspector. Wait for the instrumented build to finish
and check that the notation still looks the same. Right-click the first slur in the preview and
choose **Slur** from the candidate menu. The Inspector must identify it as **Slur**. Alternatively,
filter the Inspector by type `Slur`, select a candidate and use its **Jump to source** button to
confirm that it points to the opening parenthesis in the first measure of `phrases.ily`. Deselect
the other candidate so that only the first slur remains selected.

## Find what set thickness

In the Property Viewer, enter `thickness` under **Trace a property by name** and press
**Trace provenance**. Follow **Jump to
source** on the explicit override: it should open `phrases.ily` at
`\override Slur.thickness = #2`. The second slur follows `\revert Slur.thickness`; it is your
comparison object, outside the change you are about to request.

If the chain is partial or unresolved, use **Get trace evidence** and wait for the rebuild. Read
the evidence and its state. Continue only with the first slur selected; a partial chain does not
justify claiming that an unobserved runtime value was measured.

## Propose and verify one change

Choose **Override property**, with property `thickness`, value type **Number**, value `3`, and scope
**Single object**. Read the proposed diff. It should concern the first slur in `phrases.ily`, with
no changes to the second phrase or `score.ly`. The generator chooses the LilyPond mechanism; you
choose the scope.

Press **Verify**. This recompiles temporary edited source and checks both the requested property
and protected objects. **Verified** is the success state. If verification fails, is inconclusive or
cannot run, read the reason and stop the exercise before applying: that is useful diagnostic
information, and is not a completed verified change.

## Apply, rebuild and undo

Apply the verified proposal. The editor should become dirty, and the original override and second
phrase should remain readable. Builds read saved files, so save the edited `phrases.ily` in your
exercise copy before rebuilding the current target. The first slur should become thicker; the
second should retain its previous appearance.

Focus the edited `phrases.ily` tab and press `Cmd+Z` on macOS or `Ctrl+Z` elsewhere once. The entire
proposal should disappear in one undo operation. Save the restored `phrases.ily`, then rebuild
again to compare the original engraving. The exercise copy should now have its original contents.

See [Property Provenance](property-provenance.md) and [Override Generator](override-generator.md)
for the other scopes and the meaning of each evidence and verification state.
