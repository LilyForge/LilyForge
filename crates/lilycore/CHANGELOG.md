# Changelog

All notable changes to `lilycore` are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). The version is the
product's; [COMPATIBILITY.md](../../docs/COMPATIBILITY.md) says what a version may change.

## [0.9.0-beta.1] - Unreleased

- First public source release.

### Added

- `config::join_key` and `config::key_parts`, for dotted keys whose parts hold a dot of their own.

### Fixed

- A setting under a quoted key with a dot in it was reported as unusable.
