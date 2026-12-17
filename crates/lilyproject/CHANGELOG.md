# Changelog

All notable changes to `lilyproject` are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). The version is the
product's; [COMPATIBILITY.md](../../docs/COMPATIBILITY.md) says what a version may change.

## [0.9.0-beta.1] - Unreleased

- First public source release.

### Added

- `snippet::read_scope_file`, which shows a scope whose file it must not change.

### Fixed

- A recovery entry written by a newer version was renamed as damaged, or overwritten. It is now left
  for that version.
- So was a snippet file. It is now neither moved nor changed, and writing to it is refused.
