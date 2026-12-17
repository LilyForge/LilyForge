# Changelog

All notable changes to `lilyforge-cli` are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). The version is the
product's; [COMPATIBILITY.md](../../docs/COMPATIBILITY.md) says what a version may change.

## [0.9.0-beta.1] - Unreleased

- First public source release.

### Fixed

- `toolchain use --target` and `toolchain unset --target` always failed for a real target.
- A snippet file written by a newer version is reported and left as it is.
