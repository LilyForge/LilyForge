# Kate

Kate has no bundled LilyPond syntax-highlighting definition, and its LSP Client plugin selects a
server configuration by matching Kate's *highlighting-mode name*, not by file extension directly
(`highlightingModeRegex` in `lspclient-settings.json`; if omitted, the server's own language id is
matched against the mode name instead — see the plugin's own documentation). So two files are
needed together, not one:

- [`lilypond.xml`](lilypond.xml) — a minimal KSyntaxHighlighting language definition that gives
  `.ly`/`.ily` files a highlighting mode named `LilyPond` for Kate to key off. It carries no real
  syntax rules (LilyPond's grammar isn't a fit for KSyntaxHighlighting's context/rule model
  attempted briefly here) — it exists solely so a highlighting mode exists to match against.
- [`lspclient-settings.json`](lspclient-settings.json) — the LSP Client plugin's "User Server
  Settings", pointing that highlighting mode at `lilyls-server`.

## Install

1. Enable the LSP Client plugin: Settings > Configure Kate > Plugins > "LSP Client".
2. Install the syntax definition. KSyntaxHighlighting looks under
   `org.kde.syntax-highlighting/syntax/` inside a Qt `GenericDataLocation`; on Linux/BSD that's
   `~/.local/share/org.kde.syntax-highlighting/syntax/lilypond.xml`. This environment only has a
   macOS Kate build available, where KDE apps are less consistent about which `~/Library/...`
   directory they read — if the Linux-style path doesn't pick it up, use Kate's own
   Settings > Configure Kate > Open Data Folder button to find the actual directory it's watching
   and drop the file there instead.
3. Settings > Configure Kate > LSP Client > User Server Settings: paste in the contents of
   `lspclient-settings.json`.
4. Put `lilyls-server` on `PATH`, or change `"command"` in the JSON to an absolute path.

## Testing status: not interactively verified

Every other editor in this directory was tested against the real `lilyls-server` binary —
scripted headlessly (Neovim, Helix) or driven through a batch-mode/programmatic script (Emacs
eglot and lsp-mode). Kate could not be tested the same way in this environment:

- Kate has no headless or batch mode (confirmed via `kate --help` — no flag exists to drive it
  without a display, unlike `hx --health` or `emacs --batch`).
- Interactive GUI verification has not been done.

The config above is written directly from KDE's published LSP Client plugin schema (verified key
names: `command`, `highlightingModeRegex`, `url`, plus the minimal required
`<language>`/`<highlighting>`/`<contexts>`/`<itemDatas>` skeleton for a KSyntaxHighlighting
definition), not from memory of unrelated formats — but unlike the other four editors, this one
has not been confirmed end-to-end against the real binary. Treat it as a documented starting
point, not a proven-working config, until someone verifies it interactively and this note is
updated.
