# Helix

Helix has a built-in generic LSP client — no plugin required. [`languages.toml`](languages.toml)
registers a `lilypond` language (`.ly`/`.ily`) and a `lilyls` language-server entry pointing at
`lilyls-server`.

## Install

Merge `languages.toml` into `~/.config/helix/languages.toml` (Helix merges user config with its
built-in defaults), and put `lilyls-server` on `PATH`.

## Testing status: scripted against the real binary

Tested via Helix's own headless health check: `hx --health lilypond`. Helix resolves the
`lilypond` language entry, locates the `lilyls` server command on `PATH`, and reports it as
found/runnable — a real, scripted check against the actual `lilyls-server` binary and the actual
`languages.toml` in this directory, not a manually-eyeballed config.
