# Uninstall

> **Purpose**: how to remove LilyForge, and exactly which of its data remains afterwards.
> **Audience**: users removing or reinstalling LilyForge.

Uninstalling removes the application. It never touches your projects. LilyForge installs no
service, no background process and no start-up entry, and changes no shell profile, so there is
nothing else to remove.

## Remove the application

| Platform | How |
|---|---|
| macOS | Quit LilyForge, then move **LilyForge** from Applications to the Bin |
| Windows | Settings → Apps → Installed apps → **LilyForge** → Uninstall |
| Linux (`.deb`) | Remove the package with your package manager; `dpkg -l \| grep -i lilyforge` shows its name |
| Linux (AppImage) | Delete the AppImage file |
| Command-line tools | Delete `lilyforge` and `lilyls-server` from wherever you copied them |

The Windows uninstaller offers to delete application data. That option removes only the webview's
data listed below, not LilyForge's own settings and recovery data.

## What remains

Your data stays, so a reinstall picks up where you left off. To remove it too, delete these
folders after uninstalling:

| | macOS | Windows | Linux |
|---|---|---|---|
| Settings and data | `~/Library/Application Support/LilyForge` | `%APPDATA%\LilyForge` | `~/.config/lilyforge`, `~/.local/share/lilyforge` |
| Caches | `~/Library/Caches/LilyForge` | `%LOCALAPPDATA%\LilyForge` | `~/.cache/lilyforge` |
| Webview data | `~/Library/WebKit/io.github.lilyforge.ide`, `~/Library/Caches/io.github.lilyforge.ide` | `%LOCALAPPDATA%\io.github.lilyforge.ide` | `~/.local/share/io.github.lilyforge.ide`, `~/.cache/io.github.lilyforge.ide` |

If you set `LILYFORGE_CONFIG_DIR`, `LILYFORGE_DATA_DIR` or `LILYFORGE_CACHE_DIR`, the data is in
those folders instead.

The settings and data folders hold your settings, recent projects, the list of projects you marked
as trusted, registered LilyPond
installations, installed themes and snippets, and the recovery journal, which can contain unsaved
text from your scores. The caches can always be deleted; LilyForge rebuilds them.

## What never changes

- Your project folders, including the `.lilyforge` folder inside a project, which holds that
  project's shared settings.
- GNU LilyPond, which you installed separately.
