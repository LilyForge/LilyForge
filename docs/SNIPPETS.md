# Snippets

> **Purpose**: define the versioned snippet format, scope precedence, persistence, recovery and
> insertion contracts. **Audience**: users exchanging snippet files and contributors changing the
> snippet subsystem.

## 1. Model and precedence

A snippet is inert text in Monaco's snippet syntax. LilyForge parses placeholders to validate and
preview them; it never evaluates the body as LilyPond or Scheme. Each definition has a stable
`id`, title, description, tags, body, one or more applicability modes, an enabled state, optional
LilyPond version constraint, optional Quick Insert groups and an optional authoring follow-up.

Definitions layer by stable id, from lowest to highest precedence:

1. `builtin` — shipped by LilyForge and read-only;
2. `user` — shared by one user across projects;
3. `workspace` — shared by projects under one workspace root;
4. `project` — owned by one project.

The highest definition wins. A disabled winner still shadows lower definitions; disabling a
project override therefore does not delete or expose the user or builtin source underneath it.
The Snippet Manager can include shadowed definitions so this provenance remains inspectable.

The applicability modes are `music`, `markup`, `lyrics`, `chordmode`, `scheme` and `top-level`.
Version constraints accept the same exact, minimum and `newest` spellings as LilyForge's
toolchain requirements.

## 2. Portable format

The portable JSON document is schema-versioned. The authoritative machine-readable contract is
[`snippet-format.schema.json`](snippet-format.schema.json).

```json
{
  "schema-version": 1,
  "snippets": [
    {
      "id": "ensemble.divisi",
      "title": "Divisi voices",
      "description": "Two simultaneous voices in one staff",
      "tags": ["voices", "polyphony"],
      "body": "<< { ${1:c4} } \\\\ { ${2:e4} } >>$0",
      "modes": ["music"],
      "enabled": true,
      "quick-insert": ["contexts-voices"]
    }
  ]
}
```

Unknown fields, duplicate ids, duplicate titles, empty titles or descriptions, invalid
placeholders and bodies larger than 64 KiB are rejected. One file may hold at most 10,000
definitions. Import is atomic: a conflict changes nothing. Replacing the same id requires an
explicit replace operation; a title collision with another id always fails.

## 3. Storage and recovery

Editable scopes use these files:

| Scope | Location |
|---|---|
| user | the LilyForge configuration directory's `snippets.json` |
| workspace | `<workspace>/.lilyforge/workspace-snippets.json` |
| project | `<project>/.lilyforge/snippets.json` |

Writes are atomic. If a stored file is malformed or invalid, LilyForge preserves it as a bounded
timestamped `.broken-*` sibling, recovers only that scope as empty and reports the preserved path
and exact reason. Five broken siblings per scope are retained.

A file written by a newer LilyForge is not damaged. That scope is shown as empty, with the reason,
and the file is neither moved nor changed: creating, editing or importing a snippet in that scope is
refused until LilyForge is updated.

## 4. Desktop surfaces

**Snippet Manager** searches and filters the Rust-owned registry, shows scope and shadowing,
creates, edits, duplicates, disables and deletes editable definitions, previews exact insertion
text and tab order, copies between scopes, and imports or exports portable files. Builtins must be
copied to an editable scope before they can be changed.

**Quick Insert** is built from the definitions' own `quick-insert` data. Its six groups cover
articulations and dynamics, spanners, clefs/keys/time/tuplets, text scaffolds, contexts/voices and
layout/overrides. Catalogue and Override Generator hand-offs are declared by snippet data rather
than hard-coded into the dialog.

**At scale.** A scope file holds at most 10,000 snippets. Each surface renders at most the first 200
results (`SNIPPET_DISPLAY_LIMIT`) and says how many there are, so a search that matches thousands
costs a refinement rather than thousands of rows of layout. Through the bridge, with a user scope of
10,000 snippets — reading and validating the file, resolving the scopes, searching and serialising —
`snippets/list` answered in about 30 ms unfiltered and 21 ms for a text search (release build, macOS
development machine, 2026-09-16), against a 100 ms budget
(`lilybridge::domain::snippet::tests::ten_thousand_snippets_open_and_search_inside_the_prompts_budget`).

Quick Insert hands the body to Monaco's own snippet controller (`snippetController2`), and editor
completion offers it as a snippet completion item. Placeholder traversal and the single undo
operation are therefore Monaco's own behaviour, not a parallel cursor implementation. (Quick Insert
first triggered `editor.action.insertSnippet`, a command only VS Code's workbench registers: in the
standalone editor it did nothing, which a test of a fake editor could not see and the real-desktop
suite did — `e2e/specs/authoring/snippets.spec.ts`.)

## 5. Headless interface

```text
lilyforge snippet list [--text TEXT] [--tag TAG] [--mode MODE] [--scope SCOPE]
                         [--lilypond-version VERSION] [--include-disabled]
                         [--all-definitions] [--workspace PATH] [--project PATH]
lilyforge snippet render ID [--value INDEX=TEXT]... [--workspace PATH] [--project PATH]
lilyforge snippet validate FILE
lilyforge snippet import FILE --scope user|workspace|project [--replace]
                         [--workspace PATH] [--project PATH]
lilyforge snippet export FILE --scope user|workspace|project [--id ID]...
                         [--workspace PATH] [--project PATH]
```

`validate` never writes. `render` substitutes supplied values and defaults, and returns the exact
text plus placeholder order. Import and export use the same parser, validator and persistence
implementation as the desktop bridge.

## 6. Ownership

`lilyproject::snippet` owns the model, builtins, validation, precedence, preview rendering,
persistence and recovery. `lilybridge` only projects that model through `snippets/list`,
`snippets/render`, `snippets/validate` and `snippets/mutate`. The frontend stores the returned DTOs
and does not reimplement domain decisions.
