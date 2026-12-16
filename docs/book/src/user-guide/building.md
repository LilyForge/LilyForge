# Building and preview

Compiling a score, watching it compile, fixing what it finds, and reading the result — all without
leaving the editor. Every build here is the same build `lilyforge build` runs from a terminal:
one scheduler, one cache, one set of diagnostics.

## Starting a build

Open the **Build** panel and press **Start Build** (or run the `Build: Start` command — see
[Command Palette](#the-command-palette-and-keybindings) below), choosing a profile first if
`default` is not the one you want: `default`, `print`, `preview`, `check`, or any custom profile
your project's `lilyforge.toml` defines. This mirrors `lilyforge build` exactly — nothing is
possible here that is not possible from the command line.

Building a score runs the code inside it, which can read and change your files and use the network.
The first time you build a project, LilyForge therefore asks whether you trust it. The answer is
remembered with your own application data, for the folder you opened: a project you move, rename
or copy is asked about again. Opening a single file opens its whole folder, so keep scores you
downloaded in a folder of their own.

The **queue** shows every build currently waiting or running, with live progress (parsing,
interpreting, drawing, converting, …) as LilyPond reports it, and a cancel button per entry.
Requesting the same build again while one is already queued joins the existing one rather than
starting a second, redundant compile — ten panels asking for the same build share one answer.

**Auto-build on save** (a checkbox in the Build panel) recompiles automatically, at a lower
priority than a build you started by hand, whenever you save a file the project depends on. It
does nothing until you have trusted the project.

The **history** list keeps every past build this session, filterable to just the failures,
expandable to see its diagnostics and artifact count. A build that only produced warnings is never
shown as a failure — LilyPond's own exit code makes that distinction, and this history respects it.

## The Output panel

The Output panel shows the log of whichever build is currently running, or the most recent
finished one — searchable, filterable by stream (stdout/stderr) and, heuristically, by whether a
line looks like an error or a warning. A line naming a `file:line:column` is clickable and opens
that exact location in the editor.

## The Problems panel

Every diagnostic your project currently has — from live analysis as you type, and from the last
build — appears here in one merged list, grouped by file or by severity, filterable by severity
and by which component reported it. Selecting a problem jumps to it in the editor; where a fix is
available, an inline button applies it — the same edit the editor's own lightbulb would apply, not
a second guess at what the fix should be.

## While a build runs

The status bar shows a moving bar, the step LilyPond last announced and the time elapsed since the
build was asked for; pressing it brings the Build Manager forward, where the build can be
cancelled. LilyPond does not report how much of the work is left, and on a long score it can stay
on one step for a minute or more: the clock is what tells a long step from a stopped one.

An inspected build, asked for from the Grob Inspector or one of the debugging panels, is shown in
those panels too, with a cancel button and, once the session has a finished build of that target to
compare with, how long it took. Inspection makes a build several times slower.

## The score preview

The **Preview** panel renders the SVG pages your build produced — the real artifacts, unmodified,
not a re-rendering of your source by something else. Pages are virtualised, so a two-hundred-page
score does not mount two hundred full-resolution pages: a page you have not scrolled to yet holds a
placeholder at its true aspect ratio, which keeps the scrollbar honest without fetching everything.

The toolbar carries the controls that matter, as glyphs named on hover, with the ones that are on
drawn filled:

- **Zoom** — **Fit width**, **Fit page**, or free zoom in and out. Trackpad pinch-to-zoom is
  handled natively by the webview, so the gesture stays smooth instead of stepping.
- **Layout** — **Continuous** scrolling through the whole score, or **Single page** at a time. In
  single-page layout the toolbar shows which page you are on, with buttons to the previous and next
  one. With the keyboard on the page, **Page Up**, **Page Down** and the left and right arrows turn
  it once there is nothing left to scroll that way, and **Home** and **End** go to the first and
  last page.
- **Sync with editor** — whether moving the text cursor scrolls the preview, described below.
- **Geometry overlay** — which layers are drawn over the page, and whether resting the pointer on
  an object shows its quick information.

After a rebuild, the preview updates in place: your zoom level and your position in the score are
preserved rather than being reset to the first page.

## Point and click, both ways

**Click a note in the score, and the editor jumps to the source that produced it** — the right
file, the right line, the right column, opening the file if it was not already open. This works
through `\include`: a click on music defined in an included file opens that file, not the entry
point that happened to include it.

**Move the cursor in the editor, and the score highlights what that source produces.** When one
source position corresponds to several rendered pieces — the notes of a chord, or the two halves of
a slur broken across a system — *all* of them are highlighted, never an arbitrary first one. The
preview only scrolls to follow your cursor when **Sync with editor** is on; with it off, the
highlight still appears, but the page you are reading stays where you put it.

Both directions are answered by the build's own source map, produced by LilyPond itself. Nothing in
the interface parses your score or reconstructs a coordinate to make this work, which is why it
stays correct in cases — transposed music, included files, broken spanners — where a heuristic
would not.

## Right-click: from the score to a grob

A left click asks "where does this come from?". A right click asks "what *is* this?" — the menu it
opens lists every object the engraver drew under the pointer, nearest first, and choosing one
opens it in the [Grob Inspector](grob-inspector.md). The same menu carries **Go to source**, so
both questions are one gesture apart.

Which objects are there is answered by the build's own instrumented data, not by the interface
guessing from the picture: on a score built without inspection the menu says so, and offers to
open the Grob Inspector, where **Rebuild with Inspection** is.

## The Command Palette and keybindings

Every command LilyForge exposes — starting a build, refreshing the toolchain, opening Settings —
is one press of **Ctrl/Cmd+Shift+P** away: type to fuzzy-search, see each command's current
keybinding, and press Enter to run the top match. Every command reachable this way has a
documented `lilyforge` command-line equivalent — there is nothing in the palette the CLI cannot
also do.

Keybindings are remappable from **Settings → Keyboard shortcuts**: click a command's current binding,
press the new combination, and confirm — if it is already used by something else, LilyForge asks
before overwriting rather than silently reassigning it.

## Settings

**Settings** (`Ctrl/Cmd+,`, or the `Settings: Open` command) lists every setting you can put in a
configuration file, by category down the side — Appearance, Editor, Build, LilyPond, Playback,
Documentation, Keyboard shortcuts and Advanced — with a search across all of them.

- **Every change is saved as you make it.** A switch, a choice or a step writes at once; a path or
  a name is written when you press Enter or leave the field. There is no Save button.
- **Where it is written** is the choice at the top: *This computer* (every project) or *This
  project*, when a project is open. A setting changed at that scope says **Modified** and has a
  reset button; one set at the other scope says so instead.
- **When it takes effect** is shown only when it is not immediate: at the next build, after
  reopening the project, or after restarting LilyForge.
- **An invalid value is refused at its row**, with the reason, and never silently coerced.

**The editor font** is chosen from the fonts installed on your computer: the list shows the
monospaced ones, each written in its own face, with **All fonts** for the rest and **Refresh** after
installing one. The preview beside it uses your font size and the **Ligatures** switch, and the
dialog warns when the chosen font is not installed (the editor then uses its default) or is not
monospaced (indentation will not line up). No font is downloaded or bundled.

A setting that a newer LilyForge adds before this dialog has a place for it appears under **Other**,
with its configuration-file name.

## Notifications

A finished build, a warning, or a failure shows briefly as a toast in the corner — never a dialog
that blocks you from continuing to work. Every notification stays available afterwards in the
history (the bell icon in the status bar), and a genuine failure's entry includes a **Copy
details** button with the complete error text, ready to paste into a bug report.
