# Changelog

All notable changes to `apps/lilyforge` (the desktop IDE — both `src-tauri` and the frontend) are
documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). The version is the
product's; [COMPATIBILITY.md](../../docs/COMPATIBILITY.md) says what a version may change.

## [0.9.0-beta.1] - Unreleased

- First public source release.

### Changed

- The message about a snippet file that cannot be read gives its path and the reason.

### Fixed

- The diagnostic report kept whole paths, with the user's name in them, for every path on Windows,
  and for file addresses, network paths and folders with spaces elsewhere.
- Choosing a LilyPond for one build target always failed.
- Text recovered by a newer version is no longer set aside as damaged.
