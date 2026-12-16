# Snippets and Quick Insert

LilyForge inserts reusable LilyPond text through Monaco's native snippet engine. Placeholders are
visited in their declared order, and the whole insertion is one undoable edit.

Open **Snippet Manager** to search and filter definitions, inspect where each one comes from,
preview its exact text and placeholder order, or create, edit, duplicate, disable and delete your
own definitions. Builtins are read-only; copy one to an editable scope before adapting it.

The scopes, from lowest to highest priority, are builtin, user, workspace and project. A higher
definition with the same stable id replaces the lower one without deleting it. Disabling that
higher definition still keeps the lower one shadowed, so you can preserve an intentional local
choice.

**Quick Insert** groups the enabled definitions by task: articulations and dynamics, spanners,
clefs/keys/time/tuplets, text scaffolds, contexts/voices, and layout/overrides. Some items offer a
follow-up into the version-aware Catalogue or Override Generator.

Snippet Manager imports and exports schema-versioned JSON. Import is atomic: an id or title
conflict is reported without partly changing the target scope. Invalid stored data is preserved as
a `.broken-*` sibling and only that scope recovers empty. The full portable contract and CLI
commands are in [`SNIPPETS.md`](../../../SNIPPETS.md).
