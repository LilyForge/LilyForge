# Search, metadata and project tools

Three smaller capabilities that do not belong to any one panel: finding and changing text across a
whole project, reading a score's structure, and starting a new project from a template.

## Workspace search and replace

The **Search** panel searches every file in the open project — plain text or **regex**, optionally
**case-sensitive**. An invalid regular expression is reported as invalid, with the engine's own
message, at the moment you type it.

Results are virtualised, so a query matching thousands of lines stays responsive; above a thousand
matches the panel says it is showing the first thousand and asks you to narrow the query, rather
than silently truncating.

**Replace** applies across every matching file as **one atomic operation**, and **Undo replace**
reverses the whole thing in a single action — not file by file, and not by relying on each editor
tab's own undo stack. This is the same guarantee cross-file rename gives, for the same reason: a
multi-file edit that can only be half-undone is a trap.

The searching happens in the backend over the project's own indexed content. The interface never
reads your files to search them, which is why the same query is available headlessly as
`lilyforge search`.

## The Metadata Explorer

Everything a score declares about itself, for the current file, read-only:

- **Header / book / score structure** — every `\header` at every level, and the
  `\book`/`\bookpart`/`\score` structure containing them.
- **Context hierarchy** — the `\new`/`\context` constructs the file creates.
- **Artifacts** — what the most recent build actually produced.

Every section states plainly when it is empty and *why*: no `\header`, `\book` or `\score` in this
file; no explicit contexts; nothing built yet. One case is worth recognising — *no context tree:
this file's own `\version` names no LilyPond line this app has builtin data for.* That is not a
parse failure; it means your `\version` statement points at a release LilyForge has no builtin
database for, and the honest answer is that it cannot say what the contexts are.

## The new-project wizard

**Project: New from Template** asks for a template, a parent directory, a project folder name, and
the template's own variables — **Title**, **Composer**, and **Instrument** where the template uses
it. The six templates are the same ones the CLI offers: solo instrument, piano, string quartet,
SATB choir, lead sheet and orchestral score.

The form's fields are exactly the variables the project engine supports — no more, no fewer — so
the wizard cannot offer you a variable that would be quietly ignored.

## Snippets

The editor's completion uses the same versioned, scoped registry as **Snippet Manager** and
**Quick Insert**. Definitions can apply to music, markup, lyrics, chord mode, Scheme or top-level
source, and all insertion paths use Monaco's own placeholder and undo behaviour. See
[Snippets and Quick Insert](snippets.md).
