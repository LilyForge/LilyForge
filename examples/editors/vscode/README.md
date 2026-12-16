# VS Code

VS Code has no built-in generic LSP client (unlike Neovim, Helix, or Emacs's `eglot`) — every
language server needs either a purpose-built extension or a generic-LSP-client extension in the
middle. A dedicated `lilyforge` VS Code extension does not exist, so this reference config targets a
generic-LSP-client extension instead: **Generic LSP Client**, marketplace id
[`zsol.vscode-glspc`](https://marketplace.visualstudio.com/items?itemName=zsol.vscode-glspc).

## Install

1. Install the `zsol.vscode-glspc` extension.
2. Put `lilyls-server` on `PATH`, or change `glspc.server.command` in
   [`settings.json`](settings.json) to an absolute path.
3. Merge `settings.json`'s keys into your workspace's `.vscode/settings.json`.

## Testing status: scripted against the real binary

Tested headlessly via the `code` CLI (`code --disable-workspace-trust -n <folder> <file>`,
avoiding the interactive workspace-trust dialog) against the real release `lilyls-server` binary,
with `zsol.vscode-glspc` v0.2.1. The extension's own trace log
(`~/Library/Application Support/Code/logs/<session>/window1/exthost/zsol.vscode-glspc/Generic LSP
Client.log`) confirms:

- `lilyls-server` was spawned with the configured command and arguments, in the workspace root.
- A real `initialize` request/response round-trip completed in 44ms, and the response's
  `capabilities` object matched `lilyls`'s actual `server_capabilities()` output exactly
  (`documentFormattingProvider`, `hoverProvider`, `codeActionProvider` with all five kinds,
  `renameProvider` with `prepareProvider`, `executeCommandProvider` advertising
  `lilyforge.convertLy`, etc.).
- `textDocument/didOpen` was sent for the opened `.ly` file.

An earlier attempt used the wrong settings keys (`glspc.serverCommand` instead of
`glspc.server.command` — the marketplace README for the upstream `llllvvuu/vscode-glspc` project
describes an older config schema than the `zsol` fork actually installed; the fork's real schema
was confirmed by reading its `package.json` directly). That failure — `"No server command, not
starting glspc"` in the extension's log — is what the correct key names in `settings.json` here
were verified against, not assumed from the first source found.

`files.associations` maps `*.ly`/`*.ily` to a synthetic `lilypond` language id; VS Code accepts an
arbitrary string here even with no grammar contributing that language, which is enough for
`glspc.server.languageId` to match against.
