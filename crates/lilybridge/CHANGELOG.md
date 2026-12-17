# Changelog

All notable changes to `lilybridge` are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). The version is the
product's; [COMPATIBILITY.md](../../docs/COMPATIBILITY.md) says what a version may change.

## [0.9.0-beta.1] - Unreleased

- First public source release.

### Changed

- `version::diff` follows references, lists, maps and unions, and reports a field that becomes
  required.

### Fixed

- Choosing a LilyPond for one build target always failed.
