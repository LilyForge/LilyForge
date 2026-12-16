# Reference editor configurations

Reference configuration for wiring `lilyls-server` (see
[`apps/lilyls-server`](../../apps/lilyls-server)) into five editors. Each subdirectory has its own
README with install steps and an explicit note on how the config was tested:

| Editor | Config | Tested |
|---|---|---|
| [Neovim](neovim/) | `lspconfig.lua` | Scripted, headless (`nvim --headless`) |
| [Helix](helix/) | `languages.toml` | Scripted, headless (`hx --health`) |
| [Emacs / eglot](emacs/) | `eglot-config.el` | Scripted, `emacs --batch` (with a documented workaround) |
| [Emacs / lsp-mode](emacs/) | `lsp-mode-config.el` | Scripted, `emacs --batch` (with a documented workaround) |
| [VS Code](vscode/) | `settings.json` | Scripted, headless (`code --disable-workspace-trust`) |
| [Kate](kate/) | `lilypond.xml` + `lspclient-settings.json` | **Not** interactively verified — see [`kate/README.md`](kate/README.md) |

All five besides Kate were confirmed against the real, release-built `lilyls-server` binary: a
genuine `initialize` request/response round-trip, with the response's advertised capabilities
checked against what `lilyls::server_capabilities()` actually returns. See
[`docs/EDITORS.md`](../../docs/EDITORS.md) for the full methodology and findings.
