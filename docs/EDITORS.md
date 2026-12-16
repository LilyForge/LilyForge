# Editor integration

`lilyls-server` speaks LSP 3.17 over stdio (`docs/DEPENDENCIES.md` §3.20). Reference
configurations for five editors live in [`examples/editors/`](../examples/editors/); this document
is the testing methodology behind them and the findings worth keeping around, not a duplicate of
the configs themselves — see [`examples/editors/README.md`](../examples/editors/README.md) for the
per-editor index and install steps.

**What the server offers each editor** — the completion situations, hover, code actions and the
rest — is described once, for the person using them, in the user guide's
[Editing](book/src/user-guide/editing.md) page. It is not duplicated here: this document is about
whether a given editor can be made to talk to the server at all, and a feature table copied into
two places drifts in one of them.

## Why every config is tested against the real binary

Every reference config is tested against the real binary, not merely written from memory — scripted
where the editor's own tooling supports a headless or batch invocation, manually verified and
recorded where it does not. This is not process for its own sake: a config transcribed from an
extension's README turned out to be wrong in exactly the way that rule predicts.
`examples/editors/vscode/settings.json`'s first draft used `glspc.serverCommand` — the config key
documented in the *upstream* `llllvvuu/vscode-glspc` project's README, the first source found. The
actually-installed extension (`zsol.vscode-glspc`, a maintained fork) uses a different, nested
schema — `glspc.server.command` — and the wrong key produced a real, observable failure
(`"No server command, not starting glspc"` in the extension's own log), not a silent
misconfiguration. Reading the fork's actual `package.json` and re-testing is what caught it. A
config "written from memory" of a plausible-sounding schema would have shipped that bug.

## Per-editor findings

### Neovim — scripted, headless

Neovim's own `vim.lsp` client needs no plugin. Tested with
`nvim --headless -u NONE -c "luafile <script>"`: the script calls `vim.lsp.start()` directly against
the real binary, opens a real `.ly` file, polls `vim.lsp.get_clients()`, and asserts on
`client.server_capabilities`. Fully automatable, no GUI, no manual step.

### Helix — scripted, headless

Helix's own health check does the whole job: `hx --health lilypond` resolves the `languages.toml`
entry, locates `lilyls-server` on `PATH`, and reports it runnable — a real, scripted check against
the actual config file and the actual binary.

### Emacs (`eglot` and `lsp-mode`) — scripted, `emacs --batch`, each with a workaround

Both of Emacs's mainstream LSP clients were tested via `emacs --batch`, and both needed a
workaround because each one's normal auto-connect path assumes an interactive command loop that
`--batch` doesn't provide — the *reference configs* still use the normal path; only the *test
scripts* bypass it:

- **`eglot-ensure`** (what the reference config hooks) defers connecting via `post-command-hook`,
  which never fires without an interactive command loop. Reading `eglot.el`'s own source showed
  `eglot-ensure` itself just calls `eglot--connect`/`eglot--guess-contact` once that hook finally
  fires — so the test script calls that same pair directly. Capabilities were read via
  `eglot--capabilities`, the `defclass eglot-lsp-server` slot accessor; the first name tried,
  `eglot--server-capabilities`, does not exist.
- **`lsp-mode`** prompts interactively for a project root unless `lsp-auto-guess-root` is set,
  which hangs `--batch` waiting on a minibuffer read that can never resolve. Once fixed, an
  independent bug showed up in the *test script*: it polled only `(lsp-workspaces)` for non-nil
  before checking capabilities, but the workspace object exists slightly before
  `lsp--workspace-server-capabilities` is actually populated on it — a real race, not a server
  bug. That race produced a second, misleading symptom: a stray `(kill-emacs 0)` firing during the
  race window logged `"lilyls has exited (exited abnormally with code 1)"`, which read like a
  server-side crash under `lsp-mode` specifically until the race itself was fixed. Polling for
  non-nil capabilities specifically (not just a non-nil workspace list) and shutting down in an
  orderly way (`lsp-workspace-shutdown`, not an abrupt kill) before exit produced a clean run with
  no abnormal exit.

Both are documented in more detail, with the exact log lines, in
[`examples/editors/emacs/README.md`](../examples/editors/emacs/README.md).

### VS Code — scripted, headless (`code --disable-workspace-trust`)

VS Code has no built-in generic LSP client, unlike the other four editors here — every server needs
an extension in the middle. A dedicated `lilyforge` extension does not exist, so the reference
config targets a generic-LSP-client extension instead (`zsol.vscode-glspc`, "Generic LSP Client
(v2)").

Tested via `code --disable-workspace-trust -n <folder> <file>` — the flag exists precisely so a
workspace-trust dialog (VS Code's default response to a folder it has never seen before) doesn't
block a scripted run. The extension's own trace log confirmed a real `initialize` round trip
completing in 44ms, with the response's `capabilities` object matching `lilyls`'s actual
`server_capabilities()` output field-for-field, and a real `textDocument/didOpen` notification
following it. The wrong-config-key finding above (§"Why every config is tested") came from this
run.

### Kate — not interactively verified

Kate has no headless or batch mode at all (confirmed via `kate --help` — there is no flag
equivalent to `hx --health` or `emacs --batch`), and interactive verification in its GUI has
not been done.

The reference config (`examples/editors/kate/`) is written directly from KDE's published LSP
Client plugin schema — not guessed, and not transcribed from an unrelated editor's config shape —
but it has not been confirmed end-to-end against the real binary the way the other four have.
[`examples/editors/kate/README.md`](../examples/editors/kate/README.md) states this plainly and
explains the two-file setup Kate specifically needs (a minimal syntax-highlighting definition
*and* the LSP client's own server config), since Kate — unlike the other four editors — keys its
server selection off its own highlighting-mode name rather than off a file extension directly.

## Summary

| Editor | Tested | Method |
|---|---|---|
| Neovim | Yes | Headless, scripted (`nvim --headless`) |
| Helix | Yes | Headless, scripted (`hx --health`) |
| Emacs / eglot | Yes | `emacs --batch`, scripted, one documented workaround |
| Emacs / lsp-mode | Yes | `emacs --batch`, scripted, one documented workaround |
| VS Code | Yes | Headless, scripted (`code --disable-workspace-trust`) |
| Kate | **No** | No headless mode exists; not verified in its GUI |
