# Data recovery

> **Purpose**: explain how LilyForge protects and restores unsaved source.
> **Audience**: users and support engineers.

LilyForge keeps a local recovery snapshot of each dirty editor buffer after a short debounce. The
snapshot is separate from the project: it does not modify the `.ly` file and is not a substitute
for saving.

After an interrupted run, or whenever unresolved snapshots exist, the Recovery Centre opens. Each
entry shows its project, file, capture time and whether the file on disk is unchanged, changed,
missing or inaccessible.

- **Restore as dirty buffer** opens the recovered text in the editor. You must save explicitly.
- **Save recovered copy as…** exports a separate file chosen with the native dialog.
- **Compare with disk** shows the recovered text and the file currently on disk side by side, read
  only, so you can decide before restoring or exporting. It requires the entry's original project
  to be open; loading is on demand, one entry at a time, and closing the comparison discards it.
- **Decide later** retains the snapshot.
- **Discard** requires confirmation and permanently removes that protected snapshot.

If disk changed, LilyForge does not merge or select either version automatically. Export a copy or
restore the buffer, compare it with disk, and then use the ordinary explicit save workflow.

## Safe mode

Start the desktop binary with:

```text
lilyforge-desktop --safe-mode
```

Safe mode skips automatic project and layout restoration and nonessential cached state. Recovery
entries remain available, and basic open, edit and save operations remain enabled.

If LilyForge exits uncleanly three times in a row, the Recovery Centre also offers a **Start in
Safe Mode** button: it starts a second, independent copy of LilyForge with `--safe-mode` already
set, then closes the current window through the ordinary shutdown sequence. You do not need to
find a terminal to break a crash loop. A completed clean shutdown — ordinary or through this
button — resets the count.

The Recovery Centre's **Reset local application state…** action first previews every existing
target with its exact path: user settings, the recent-project list, the list of trusted projects
and application caches. A second
confirmation removes only those listed targets and asks for a restart. Recovery entries and every
user project are outside reset scope.

## Storage and privacy

Recovery data stays in the operating system's LilyForge application-data directory under
`recovery/`. It is not stored inside projects, uploaded, included in structured validation reports
or written to ordinary logs. A snapshot is limited to 8 MiB; the journal is limited to 200 entries
and 128 MiB. Deferred entries are retained for 30 days.

Malformed local state is renamed with `.broken-<timestamp>` where practical, with at most five
diagnostic siblings retained per resource, so it remains available for diagnosis while the affected
resource falls back independently. Text recovered by a newer LilyForge than the one running is not
damaged: it stays where it is, unlisted, until the newer version runs again
([COMPATIBILITY.md](COMPATIBILITY.md) §5). Deleting or resetting local application state must never
include project directories.
