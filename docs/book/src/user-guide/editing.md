# Editing

LilyForge's editor is Monaco, wired to `lilyls` — the same analysis engine `lilyforge check`,
`lilyforge fmt` and every other headless command use, so what the editor tells you and what the
CLI reports never disagree.

## Opening a project

On launch, LilyForge restores whichever project you had open last time, including which files
were open, in which split, and your unsaved layout — nothing to set up by hand.

To open a different project — a folder, or a single `.ly` file — use **Project: Open Folder** or
**Project: Open File** from the Command Palette (`Ctrl/Cmd+Shift+P`), or the buttons shown in the
editor area when no project is open yet. Opening a single `.ly` file opens the folder it lives in
as the project and opens that file directly; a folder with no `lilyforge.toml` opens too, with a
project name and settings inferred from its contents.

**Project: New from Template** starts a new project from one of the six built-in templates — see
[the new-project wizard](search-and-metadata.md#the-new-project-wizard). **Project: Open Recent**
lists every project you have opened before, most recent first. **Project: Close** releases the
current project without opening another one. Switching to a different project while you have
unsaved changes asks first, exactly like closing a dirty tab — nothing is ever discarded silently.

The **Explorer** on the left lists every file in the current project, decorated with its
version-control status (modified, staged, untracked, conflicted) and marking the project's entry
point.

## Finding your way around

The **nav rail**, along the left edge, is the one place every panel in the workbench can be
reached from — grouped as Project (Explorer, Metadata Explorer, Search), Authoring (Editor,
Preview, Build), Inspection (Grob Inspector, which includes Property Provenance), and Debugging
(Collisions, Spacing, Scheme Console, Explanation). Closing a panel's tab never loses it: click
its nav rail item to reopen it in its default place. The Command Palette's `Focus: …` commands do
the same thing, for keyboard use.

The **Layout** menu in the status bar switches between three presets — Authoring, Inspection,
Debugging — each arranging panel visibility and dock position for that kind of work, without
touching what's open in the editor or which grob is selected. **Restore previous** brings back
whatever arrangement you had before switching presets, and **Reset to default** discards manual
rearranging entirely, both from the same menu.

## While you type

- **Completion** suggests commands, markup functions and context-appropriate music syntax as you
  type. Builtin entries show a concise signature and the LilyPond release the answer describes;
  **Open reference** opens the installed manual or exact catalogue entry. Where the cursor is
  decides what is offered:

  | Where you are typing | What is offered |
  |---|---|
  | after `\` | commands, music functions and markup functions, and your own variables |
  | after `\override`, `\revert` or `\tweak` | context and grob names, then that grob's own properties once you type the dot |
  | after `\new`, `\context` or `\change` | context names |
  | inside `\with { … }` | that context's properties, with the ones its own engravers use listed first, and `\override`, `\consists`, `\remove` |
  | inside `\context { … }` in `\layout` | the same, plus `\accepts`, `\alias`, `\name` and the other definition commands |
  | after `\set` or `\unset` | context names and context properties; properties alone once you have typed `Staff.` |
  | after `\consists` or `\remove` | engraver and performer names, quoted or not, each with what it creates |
  | after `\clef` | clef names, quoted or not |
  | after `\key` and its tonic | the modes, listed ahead of your own scale variables rather than instead of them |
  | after `\repeat` | the repeat types |
  | after `\accidentalStyle` | context names and accidental styles; styles alone once you have typed `Staff.` |
  | after `\omit` or `\hide` | context and grob names |
  | after `\language` | the note-name languages |
  | after `\musicglyph #"` | the glyph names of the music font this release ships |
  | `midiInstrument = #"` | the MIDI instrument names |
  | inside `\header { … }` | the fields this release's own title, header and footer layouts read |
  | inside `\paper { … }` | its variables, each with the default value this release gives it |
  | inside `\layout { … }` or `\midi { … }` | `\context`, `\override`, `\set` and their siblings |
  | after `\include "` | the project's own source files, spelled the way this file must spell them |
  | inside `\markup \override #'(` | the font and text properties markup can set |
  | inside `#( … )` | LilyPond's own `ly:` Scheme procedures, with what each one takes |
  | after a boolean property's `=` | `#t` and `#f` |

  The list is filtered by where you are: a markup command is not offered in music, and a music
  function is not offered inside a `\markup`. Articulations and the structural keywords are
  offered in both, because nothing in LilyPond records which modes they belong to and guessing
  would hide something you can write.

  A property's entry carries its expected type and LilyPond's own description of it. Nothing is
  offered where LilyPond's value space is open-ended — an empty list there means "no answer worth
  guessing", not a failure. A half-typed string is the clearest case: `midiInstrument = #"` has a
  vocabulary and is answered from it, while a title or a filename has none, and gets silence
  rather than the surrounding block's word list.

  One gap is not deliberate but unfinished: `font-name`'s families are the fonts your *system*
  has, which LilyForge has no way to ask for yet, so that value completes to nothing.

  Two gaps are deliberate rather than unfinished. A bare variable name inside `\layout { … }` or
  `\midi { … }` is not completed, because LilyPond defines no list of the variables those blocks
  honour — only prose in the Notation Reference says which `\paper` variables work there, and
  offering all ninety-two would be mostly wrong. And `\header` accepts *any* field name, so what
  is offered is the set LilyPond's own default titling reads, not a limit on what you may write.
- **Hover** over a command, grob, property, interface or context for its concise documentation and
  a link to the full local reference. Press `F1` on a symbol for the same documentation route. On
  a Mac where the top row controls brightness and media, press `fn`+`F1`; the command is also
  available from the Command Palette as **Documentation: Show for Symbol at Cursor**. See
  [Reading the manuals](documentation.md).
- **Diagnostics** — errors and warnings from parsing and, once you build, from LilyPond itself —
  appear as squiggles under the affected text and, aggregated, in the
  [Problems panel](building.md#the-problems-panel). When the diagnostic names a known reference,
  **Open reference** appears beside it.
- **Go to definition** and **find references** jump between a variable's definition and every
  place it is used, including across `\include`d files.
- **Rename** updates every reference to a variable at once, previewed before it is applied.
- **Formatting** runs on save, and on demand for a selection.

- **Code actions** offer the fixes the analysis can apply itself — from the lightbulb in the
  editor, or from the [Problems panel](building.md#the-problems-panel), which applies the same
  edit rather than a second guess at it.
- **Snippets** for a few common idioms (a chord, an ossia staff, cue notes, a hairpin, grace notes)
  appear in completion with tab-through placeholders — see
  [Snippets](search-and-metadata.md#snippets).

Searching and replacing across the whole project is its own panel:
[Search, metadata and project tools](search-and-metadata.md).

## Splits, tabs and saving

Split the editor horizontally or vertically to see two places in the same (or different) file at
once — both panes share the same live buffer, so an edit in one appears in the other immediately.
Closing a tab with unsaved changes asks first, never discards silently.

If another program changes a file you have open, LilyForge asks whether to reload it (discarding
your local changes) or keep your version (overwriting the change on disk) — the one situation this
editor never resolves by picking silently on your behalf.

## Encoding and line endings

The status bar shows the current file's line-ending convention; changing it there converts the
whole buffer immediately, and the next save writes it that way.
