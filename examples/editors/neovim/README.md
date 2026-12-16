# Neovim

Neovim has a built-in generic LSP client (`vim.lsp`) — no plugin manager or third-party package
required. [`lspconfig.lua`](lspconfig.lua) registers `*.ly`/`*.ily` as filetype `lilypond` and
adds an `lspconfig.configs.lilyls` entry pointing at `lilyls-server`.

## Install

Source `lspconfig.lua` from `init.lua` (requires
[`nvim-lspconfig`](https://github.com/neovim/nvim-lspconfig)), and put `lilyls-server` on `PATH`.

## Testing status: scripted against the real binary

Tested fully headlessly: `nvim --headless -u NONE -c "luafile <script>"`, calling
`vim.lsp.start()` directly against the real release `lilyls-server` binary with a real `.ly` file,
then polling `vim.lsp.get_clients()` for the attached client and inspecting
`client.server_capabilities` for the expected entries (`documentFormattingProvider`,
`hoverProvider`, etc.) before exiting. No GUI, no manual step.
