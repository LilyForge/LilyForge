# Finding your way around

A score of any size is many files. These are the ways to get from wherever you are to wherever you
meant to be, all of them reachable from the keyboard alone.

## Quick Open

`Ctrl/Cmd+P` opens a picker over every file in the project. Typing matches the file name and the
path at once, and files you have been in recently come first — so with nothing typed at all it is a
list of where you have been working.

Two prefixes switch what you are searching, and `Tab` cycles the three:

| Prefix | Searches |
|---|---|
| *(none)* | Files |
| `@` | Symbols across the workspace |
| `~` | Places you have been this session |

## Go to Symbol

`Ctrl/Cmd+T` searches every top-level definition across the project's entry points and their
includes. Each result names the file it is in, so twenty `melody`s in twenty parts are twenty
distinguishable results.

## The Structure panel

Beside the Project Explorer, with two views of where you are.

**Outline** is the open file's structure: its assignments, `\book`s, `\bookpart`s, `\score`s,
`\header`/`\layout`/`\paper`/`\midi` blocks, `\context` definitions and explicit `\new` contexts,
nested the way the file nests them. Selecting a row jumps to it.

**Includes** is the tree of what your entry point pulls in, one row per `\include` — so a file
included from three places appears three times, once per site, and each row jumps to the
`\include` that reached it. Rows say what they are:

- a plain row is a file inside the project;
- **LilyPond data tree** is an include that resolved into your LilyPond installation;
- **not found** is an include that resolved to nothing, and the panel can tell you where LilyPond
  looked;
- **cycle** is the edge that closes a loop — the file is already one of its own ancestors here;
- **already shown** is a file expanded elsewhere in the tree; two files including a third is
  ordinary and correct.

`lilyforge project includes --tree` prints the same structure.

## Breadcrumbs

Above the editor: the file's path, then the chain of outline entries containing your caret —
`\book` › `\score` › `Staff "upper"`. Pressing the last path segment reveals the file in the Project
Explorer; pressing a symbol jumps to it. A file whose parse establishes no containment shows the
path alone rather than a guess.

## Back and forward

`Alt+Left` and `Alt+Right` walk the places you have been — across files, preview pages and grob
selections, in one history rather than one per panel. Going back does not itself become a place, so
pressing Back twice moves two steps, and Forward returns.

`Go to Recent Location…` lists the same history as a picker.

## The catalog

The **Catalog** panel is the grob, interface, context and property vocabulary of the LilyPond your
project builds with — read from that installation, not from a list built into LilyForge.

Search it, or arrive from where the question came up: a selected grob offers both its own entry and
the list of properties it accepts; each of its interfaces opens its own entry; a property you are
tracing opens its entry with its type and which interfaces bundle it. `Catalog: Look Up the Word at
the Cursor` (`Ctrl/Cmd+Alt+K`) searches for whatever the caret is on — which is how you get there
from a diagnostic, since selecting a problem already puts the caret on the token it is about.

An entry shows what the installation records: the documentation verbatim, the class or type
predicate, the defaults with computed ones marked as computed, and every cross-reference as a link.

The header says which LilyPond release the answer describes, and says it **differently** when that
is not the release you asked for — if no catalog is embedded for your version, you get the nearest
one, labelled, rather than nothing.

Where you type a property name — tracing a property, or generating an override — the same catalog
supplies completion, scoped to what the selected grob actually accepts. A name it does not know is
flagged and the query still runs: your LilyPond may have a property the embedded catalog does not
record.

`lilyforge catalog search|grob|property|interface|context` answers the same questions headlessly.
