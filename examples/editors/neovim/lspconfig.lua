-- SPDX-License-Identifier: MIT OR Apache-2.0
--
-- Reference `nvim-lspconfig` entry for `lilyls-server`. LilyPond has no filetype detection built
-- into Neovim, so this also registers `*.ly`/`*.ily` as filetype `lilypond`.
--
-- Requires https://github.com/neovim/nvim-lspconfig (any recent version — this uses the plain
-- `configs.<name>` registration shape, not a version-specific API).
--
-- Usage: adjust `cmd` to wherever `lilyls-server` is actually installed, then `require("lilyls").setup()`
-- from your `init.lua`, after `nvim-lspconfig` is loaded.

vim.filetype.add({
	extension = {
		ly = "lilypond",
		ily = "lilypond",
	},
})

local configs = require("lspconfig.configs")

if not configs.lilyls then
	configs.lilyls = {
		default_config = {
			cmd = { "lilyls-server", "--log-file", vim.fn.stdpath("log") .. "/lilyls-server.log" },
			filetypes = { "lilypond" },
			root_dir = function(fname)
				return require("lspconfig.util").find_git_ancestor(fname) or vim.fn.getcwd()
			end,
			settings = {},
		},
	}
end

require("lspconfig").lilyls.setup({})
