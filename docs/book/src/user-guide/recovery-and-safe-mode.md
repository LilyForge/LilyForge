# Recovery and safe mode

LilyForge protects dirty buffers in a local journal. After an interrupted run, the Recovery Centre
shows each protected file and its relationship to the current disk version.

Restoring opens a dirty editor buffer; it never overwrites the project. You can instead export a
copy, decide later, or explicitly confirm discard. If disk changed, preserve both versions and
compare them before using the ordinary Save command.

If local UI/session state prevents a normal start, launch `lilyforge-desktop --safe-mode`. Safe mode
skips automatic session and layout restoration but retains recovery and basic open/edit/save.

Recovery source remains local and is excluded from ordinary logs and validation reports. See
[`DATA-RECOVERY.md`](../../../DATA-RECOVERY.md) for limits and storage details.

