# Emacs

Two reference configs are provided for Emacs's two mainstream LSP clients; use one, not both, in
a real setup (both stub the same minimal `lilypond-mode` guarded with
`(unless (fboundp 'lilypond-mode) ...)` so they don't conflict if loaded together while comparing
them):

- [`eglot-config.el`](eglot-config.el) — `eglot`, built into Emacs 29+.
- [`lsp-mode-config.el`](lsp-mode-config.el) — [`lsp-mode`](https://emacs-lsp.github.io/lsp-mode/),
  install via `package-install` (MELPA).

Both put `lilyls-server` on `PATH`, or edit the config to use an absolute path.

## Testing status: scripted against the real binary, with one workaround each

Both were tested via `emacs --batch` against the real release `lilyls-server` binary, but each
client's normal auto-connect mechanism assumes an interactive command loop that `--batch` doesn't
provide, so each test script bypasses it deliberately (the *reference configs* above still use the
normal, correct interactive entry points — the workarounds are test-script-only):

- **eglot**: `eglot-ensure` (the hook the reference config uses) defers connecting via
  `post-command-hook`, which never fires in `--batch` mode. The test script calls
  `eglot--connect`/`eglot--guess-contact` directly instead — the same pair `eglot-ensure` calls
  internally, per `eglot.el`'s own source. Capabilities were read via `eglot--capabilities` (the
  `defclass eglot-lsp-server` slot accessor — `eglot--server-capabilities`, the first name tried,
  doesn't exist) and confirmed to include `documentFormattingProvider` and `hoverProvider`.
- **lsp-mode**: needs `lsp-auto-guess-root` set (otherwise it prompts interactively for a project
  root, which hangs `--batch` waiting on a minibuffer that can't exist). The test script also
  originally polled only `(lsp-workspaces)` for non-nil before checking capabilities, which raced
  the async `initialize` response — the workspace object exists slightly before
  `lsp--workspace-server-capabilities` is populated on it. Fixed by polling for non-nil
  capabilities specifically, not just a non-nil workspace list; a stray `(kill-emacs 0)` firing
  during that race window was also what produced a spurious `"lilyls has exited (exited
  abnormally with code 1)"` log line — with the race fixed and an orderly
  `(lsp-workspace-shutdown)` before exit, the run is clean with no abnormal exit and
  `documentFormattingProvider`/`hoverProvider` both present.
