# Reading the manuals

The **Documentation** panel reads two bodies of documentation without leaving the IDE and without a
network connection: the LilyPond manuals installed on this machine, and this manual, which is built
into LilyForge and is always there.

## Where the LilyPond manuals come from

LilyForge looks for the manuals beside the LilyPond it builds with. Most LilyPond installations do
not include them — the Homebrew package and the official binary archive ship none — so an empty
panel usually says exactly that, with what to do: download the documentation archive for your
release from lilypond.org, unpack it anywhere, and point the `documentation.root` setting at the
directory it unpacked into. The panel follows the setting immediately.

The toolbar shows which release the manuals describe. When that is not the release of your
LilyPond, the chip says so in amber rather than quietly answering from another version's manuals.
If LilyForge finds more than one set — the ones you configured and the ones beside your LilyPond,
say — a selector next to it chooses which one is open.

## Finding something

- **Search** looks through index terms the manuals' authors wrote, section titles and text, and
  shows why each result matched. With no manual chosen it searches LilyPond's manuals and this one
  together, LilyPond's first; the **Manual** selector narrows it to one.
- **`F1`** on a LilyPond command opens the section the manuals index it under. With a selection on
  one line, `F1` looks up the selection instead. When the manuals index a command in several places,
  the panel lists them and lets you choose rather than guessing which one you meant.
- **Contents** opens the chosen manual — or the one you are reading — at its own table of contents.
- **Find in this page** lists the sections of the page you are reading that match, and jumps to one.

## Using what a section shows

Below the page, the panel shows what the section offers:

- **Examples** — every example the manual prints with its source, exactly as printed. **Copy** puts
  it on the clipboard; **Insert at cursor** replaces the selection in the active editor with it, as
  one edit that a single undo removes. Nothing about the example is changed on the way in.
- **Internals Reference** — the grobs, interfaces and contexts the section links to. Each one the
  catalogue holds opens its [catalogue entry](grob-inspector.md) for the same release; one it does
  not hold, such as an engraver, opens its Internals Reference page instead.

**Documentation: Open Grob/Property/Context Reference** opens the catalogue directly, and
**Documentation: Open LilyForge Manual** opens this manual at its contents.

## What to expect

- **Back** and **Forward** move between the places the panel opened — a result, a contents page, a
  reference — not between links you follow inside a page, which the panel cannot see.
- **Find in this page** works section by section, not word by word.
- A link in this manual that leads to a website shows its address instead of opening it inside the
  IDE.
- Only the English pages of the LilyPond manuals are searched. A translated manual still opens, but
  a search in another language finds nothing.

The same searches work from a terminal: `lilyforge docs search`, `docs show`, `docs section`, and
`--manual lilyforge` for this manual — see [the command line](command-line.md).
