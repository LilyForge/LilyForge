# Known issues

> **Purpose**: what is known not to work, or not to have been checked, in the version this file
> accompanies.
> **Audience**: anyone about to install LilyForge, and anyone about to report a problem.

An issue leaves this list when a release fixes it. What LilyForge does not intend to do is in
[NON-GOALS.md](NON-GOALS.md).

## Installing and updating

- **The packages are not signed with an Apple or Microsoft certificate**, so macOS and Windows warn
  before the first launch. [INSTALLATION.md](INSTALLATION.md) explains how to verify a download and
  open it. Updates are signed with LilyForge's own key and checked before they are installed.
- **On macOS the first launch may only say that “LilyForge.app” can't be opened**, with no reason
  given. The application is not notarised, and on macOS 15 Sequoia Control-click → Open no longer
  gets past that. [INSTALLATION.md](INSTALLATION.md#macos-apple-silicon-macos-14-or-later) gives
  the steps that do.
- **macOS needs Apple silicon.** There is no package for Intel Macs.
- **On Debian and Ubuntu a final release can look older than its beta.** Debian reads the `-` in
  `0.9.0-beta.1` as the start of a package revision, and therefore sorts it after `0.9.0`. If `apt`
  announces a downgrade when you go from a beta to the release it led to, that is why, and accepting
  is correct. The AppImage is not affected.
- **No update from one published version to the next has been made yet**, because none has been
  published. Until one has, keep the package you installed from, so that you can return to it.

## Platforms

- **Linux: playback and score following have not been checked.** The machine the tests ran on has no
  audio output. Native menus, native dialogs and quitting with relaunch were not checked there
  either.
- **Linux: the desktop suite ran on Ubuntu 22.04.** Other distributions have not been tried.
- **Windows: LilyPond 2.26.0 can crash, or stop for good, without a message.** In 200 builds of one
  dense page with the files LilyForge adds for playback, LilyPond crashed twice, at different
  points; in 200 builds of the bare score it did not. A crash is reported as a failed build, and a
  build that stops can be cancelled. Building again is worth trying.

[DESKTOP-SUPPORT.md](DESKTOP-SUPPORT.md) has the details of what was checked and when.

## Accessibility

- **No screen reader has been tried yet**: neither VoiceOver, NVDA, JAWS nor Orca. Names, roles,
  contrast and keyboard use are checked automatically; how they are spoken is not.
  [ACCESSIBILITY.md](ACCESSIBILITY.md) has a procedure anyone with a screen reader can follow, and a
  report of the result is welcome.

## Building and inspecting

- **A trusted project can do whatever you can do on your computer**: a score is a program.
  [SECURITY-BUILD.md](SECURITY-BUILD.md) says what is contained and what is not.
- **The structure of a score that LilyPond's own Scheme code generates is not always visible** to
  the editor, which reads the source without running it. The places where the two disagree are
  measured in [CONFORMANCE.md](CONFORMANCE.md).

## Playback

[MIDI-PLAYBACK.md](MIDI-PLAYBACK.md) §11 and §12.4 list the limits of proofreading playback. The
ones met most often: the built-in voice only approximates instrument families, unless you supply a
SoundFont; and bars are counted as if every time signature changed on a bar line.

## Dependencies

- **`glib` 0.18 on Linux** has a published advisory, GHSA-wrw7-89jp-8q8g: an iterator over a
  `Variant` that can crash the program. LilyForge does not use that iterator, and the fixed version
  needs a release of the interface toolkit that does not exist yet.
