# Inspect a slur

> **Purpose**: provide a small, real project for the complete inspection workflow.
> **Audience**: LilyForge users trying grob selection, provenance and the Override Generator.

Copy this directory to a writable location and open the copy as a project. `score.ly` is the only
entry point; `phrases.ily` is an include. No manifest is needed. LilyPond 2.24 or later is required.

The [inspection tour](../../docs/book/src/user-guide/inspection-tour.md) gives every step and the
expected results. It is also available offline in LilyForge's manual, from **Help: Inspect a Slur**
or the **Inspect a slur** button in Getting Started.

The first slur receives `Slur.thickness = 2` in the include. The second follows a `\revert` and
provides a comparison that a single-object edit must preserve. The tour asks for thickness `3`,
verifies the proposal before application, and uses one editor undo to return to the starting text.
Ordinary and instrumented engraving must remain identical before any deliberate source edit.
