# Changelog

All notable changes to the LilyForge workspace as a whole are documented in this file. Each crate
additionally keeps its own `CHANGELOG.md`.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Every unit carries
the one product version, and [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md) says what a version may
change.

## [0.9.0-beta.1] - Unreleased

- First public source release.

### Added

- A [compatibility policy](docs/COMPATIBILITY.md), with the stable contracts recorded and compared
  by tests; the [known issues](docs/KNOWN-ISSUES.md); a [support guide](docs/SUPPORT.md) and an
  issue form for each area.

### Changed

- The release workflow takes the notes from `docs/releases/` and refuses a release without them.
