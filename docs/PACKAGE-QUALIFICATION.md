# Package qualification

> **Purpose**: the manual checks every release package passes on a clean machine before it is
> published, and the record each run leaves.
> **Audience**: the person qualifying a release.

Automated tests cover the code; these checks cover what only a real installation shows. Run them
for each platform on a machine, virtual machine or fresh user account that has never had LilyForge
installed, using the packages from one release build. Record each run with the template at the end.

## Before starting

- [ ] The packages come from one `release build` per platform, and every `build.json` names the
      same commit.
- [ ] `shasum -a 256 -c SHA256SUMS` passes for every file.
- [ ] `build.json` states the signing state, and the release notes say the packages are not
      platform-signed.

## Install

- [ ] **Without LilyPond**: install and open. The first-run guide explains how to install LilyPond
      for this platform, and LilyForge works as an editor and documentation reader.
- [ ] **With LilyPond**: install LilyPond, then use **Rescan** or choose the binary in the Toolchain
      Manager. It is verified and builds start working.
- [ ] macOS: the Privacy & Security **Open Anyway** route described in INSTALLATION.md works, once.
- [ ] Windows: the SmartScreen **More info → Run anyway** route works, and the installer asks for no
      administrator rights.
- [ ] Linux: the `.deb` installs with `apt install ./…`, and the AppImage runs after `chmod +x`.
- [ ] LilyForge starts from the system's application launcher and from its executable directly.

## Use

- [ ] Open a project in a folder whose path contains spaces and non-ASCII characters
      (for example `~/Partiture à 4 voci`).
- [ ] Edit a score, build it, see the preview, click a note to reach its source, inspect a grob.
- [ ] Quit with an unsaved change: LilyForge asks first. Force-quit with an unsaved change, reopen:
      recovery offers the change back.
- [ ] Help → Copy System Information names this version, its commit and this platform.
- [ ] Help → Export Diagnostic Report… shows paths shortened by default, saves where chosen, and the
      saved file matches the preview.
- [ ] The command-line archive: `lilyforge --version` names the same commit as the desktop
      application, and an editor configured from EDITORS.md talks to this `lilyls-server`.

## Update

Needs a previous signed package of the same channel and a staged update.

- [ ] Install the previous version, create settings, a recent project, a snippet and a recovery
      entry.
- [ ] Help → Check for Updates… offers the new version with its notes; Cancel during the download
      leaves the old version working.
- [ ] Install, quit and reopen: the new version runs, and the settings, recent project, snippet and
      recovery entry are all still there.
- [ ] Going back: uninstall, install the previous version again, and open the same project. It
      opens, and nothing in [COMPATIBILITY.md](COMPATIBILITY.md) §5 is contradicted.
- [ ] Linux `.deb`, from a beta to the final version it led to: record what `apt` says about the
      order of the two versions, and that the final version is the one installed afterwards.
- [ ] A manifest whose signature does not match is refused with an error, and the old version keeps
      working.

## Uninstall

- [ ] Uninstall as described in UNINSTALL.md. No LilyForge process, service or start-up entry
      remains.
- [ ] The project folder is untouched.
- [ ] The data folders listed in UNINSTALL.md are the only LilyForge data left; reinstalling picks
      them up.

## Record

Copy this block into the release's qualification notes, one per platform.

```text
Release:        <version> (<commit>)
Platform:       <OS and version, architecture>
Machine:        <physical, virtual machine, or fresh user account>
Date:           <YYYY-MM-DD>
Qualified by:   <name>
Install:        pass | fail — <notes>
Use:            pass | fail — <notes>
Update:         pass | fail | not run — <notes>
Uninstall:      pass | fail — <notes>
```
