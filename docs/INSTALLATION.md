# Installation

> **Purpose**: how to install LilyForge from a release, verify the download, and open an
> application that is not platform-signed.
> **Audience**: users installing LilyForge.

Every release on <https://github.com/LilyForge/LilyForge/releases> carries the desktop application
for macOS, Windows and Linux, an archive with the command-line tools, `SHA256SUMS`,
`THIRD_PARTY_NOTICES.md` and `sbom.cdx.json`.

LilyForge does not include GNU LilyPond. Install LilyPond 2.24 or later from
<https://lilypond.org/download.html> or your package manager; LilyForge finds it, and works as an
editor and documentation reader without it.

## Verify the download

```bash
shasum -a 256 -c SHA256SUMS --ignore-missing
```

On Windows, compare the output of `Get-FileHash <file>` with the matching line of `SHA256SUMS`.

## Unsigned packages

LilyForge is free software maintained without a budget for Apple or Microsoft code-signing
certificates. The packages are therefore **not platform-signed**, and both systems warn before the
first launch. The checksums above, not a platform signature, are how you confirm a download is the
one that was published.

## macOS (Apple silicon, macOS 14 or later)

1. Open `LilyForge_<version>_aarch64.dmg` and drag LilyForge into Applications.
2. Open LilyForge from Applications. macOS refuses. Depending on the version and on how you opened
   it, it either says that Apple could not verify LilyForge is free of malware, or only that
   “LilyForge.app” can't be opened, with a single **OK** button. Both mean the same thing: the
   application is not notarised by Apple. The file is not damaged.
3. Open System Settings → Privacy & Security, scroll to the message about LilyForge, and choose
   **Open Anyway**. Enter your password and confirm once more.

macOS remembers the choice; later launches and updates open normally.

On macOS 15 Sequoia and later, Control-clicking the application and choosing **Open** no longer
gets past the warning: only **Open Anyway** in Privacy & Security does. If that button does not
appear, remove the mark macOS puts on downloaded files, then open LilyForge again:

```bash
xattr -dr com.apple.quarantine /Applications/LilyForge.app
```

## Windows (x86-64, Windows 10 or later)

1. Run `LilyForge_<version>_x64-setup.exe`.
2. If SmartScreen says it protected your PC, choose **More info**, then **Run anyway**.

The installer installs for your user only and needs no administrator rights. It installs the
Microsoft Edge WebView2 runtime if Windows does not already have it, which needs a network
connection.

## Linux (x86-64)

- **Debian and Ubuntu**: `sudo apt install ./LilyForge_<version>_amd64.deb`
- **Any distribution**: make the AppImage executable with `chmod +x`, then run it.

## Command-line tools

`lilyforge-cli-<version>-<target>.tar.gz` (`.zip` on Windows) holds `lilyforge` and
`lilyls-server`. Copy both onto your `PATH`; nothing else is installed or changed. Editor
configurations for the language server are in [EDITORS.md](EDITORS.md).

## Updates

LilyForge never checks for updates unless you ask: use **Help → Check for Updates…**, or turn on
**Check at startup** under Settings → Updates. Updates are verified against LilyForge's signing
key before they are installed, and you can follow the beta channel from the same settings page.
