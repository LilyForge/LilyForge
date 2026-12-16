# Building LilyForge

## Prerequisites

**The Rust workspace builds with Rust alone**, from a clean checkout, reaching the crate registry
and nothing else on the network. Node is needed only for the desktop application's frontend, and
LilyPond only for the things that actually compile a score.

| Component | Version | Needed for |
|---|---|---|
| Rust | 1.94.0 | Everything. `rust-toolchain.toml` pins it, so `rustup` installs the right one on first build. |
| GNU LilyPond | 2.24+ (2.26 recommended) | Every integration test that compiles, and every grob/provenance/collision feature. Discovered at runtime — never bundled. |
| Node.js | 25+ | `apps/lilyforge`'s frontend, `packages/lilybridge-client`, and the `e2e/` suite. |
| `cargo-deny` | any recent | The `deny` stage of `cargo xtask ci`. `cargo install cargo-deny --locked`. |
| `mdbook` | any recent | This book. `cargo install mdbook --locked`. |
| `tauri-driver` | any recent | The `e2e/` suite only, on Linux or Windows. `cargo install tauri-driver --locked`. |

**Tests that need LilyPond are skipped with a clear message when it is absent** — never silently
passed, and never quietly reported as green.

## The commands

```bash
cargo build --workspace
```

```bash
cargo test --workspace --all-features
```

```bash
cargo xtask ci
```

`cargo xtask ci` runs the same stages as the CI pipeline, in the same order, cheapest first, and
stops at the first failure. It is the fastest reliable way to find out whether a change will pass
CI. Pass `--keep-going` to see every failure instead of the first, or `--skip-external-tools` to
omit the stages that need `cargo-deny` and `mdbook`.

## `cargo xtask`, in full

| Command | What it does |
|---|---|
| `ci` | The whole local equivalent of CI, failing fast |
| `fmt` | Format the workspace |
| `docs` | Build the rustdoc (with `-D warnings`) and this book, and report where both landed |
| `check-layers` | Verify the dependency graph against `layers.toml` — see [Workspace layout](workspace-layout.md) |
| `check-ls-handlers` | Prove every `ls/*` handler in the desktop app is a thin translation |
| `gen-schema` | Write `lilybridge`'s JSON Schema files from its Rust DTOs |
| `gen-ts` | Generate `packages/lilybridge-client`'s TypeScript from those schemas |
| `gen-builtins` | Extract `lilyparse`'s builtin database from an installed LilyPond |
| `gen-probe` | Generate `groblens`'s Scheme probe from an installed LilyPond |
| `capture-logs` | Regenerate `lilybuild`'s golden log corpus against an installed LilyPond |
| `measure-conformance` | Measure `lilyparse` against a real LilyPond and publish `docs/CONFORMANCE.md` |

The last five need a real LilyPond installation, because each of them exists precisely to avoid
hard-coding what a LilyPond release contains.

## The frontend

```bash
cd apps/lilyforge && npm install
```

```bash
npm run tauri -- dev
```

| Command | What it does |
|---|---|
| `npm run typecheck` | `tsc -b --noEmit`, strict, with `noUncheckedIndexedAccess` |
| `npm run lint` | ESLint, including the "no `invoke()` outside the bridge" and no-domain-logic rules |
| `npm test` | Vitest: stores, primitives, docking, LSP position maths, `axe-core` passes |
| `npm run test:visual` | The deterministic Playwright visual-regression suite |
| `npm run i18n:extract:check` | Fails if extraction would change the committed `en` locale |
| `npm run i18n:status` | Fails if any secondary locale has fewer keys than `en` |
| `npm run audit:security` | A real browser check: zero outbound requests, CSP genuinely enforced |
| `npm run build` | `tsc -b && vite build` |

`npm run dev` alone opens the frontend in a plain browser with no Tauri host — every bridge call
degrades to its honest error state, which is a real way to work on layout and theming.

The end-to-end suite lives in `e2e/` at the workspace root and drives the compiled desktop binary
through WebDriver. `tauri-driver` supports Linux and Windows only; see
[Testing across the workspace](testing.md) for what that means and for this suite's honest status.

## Documentation

```bash
cargo xtask docs
```

Builds the rustdoc for the whole workspace with `RUSTDOCFLAGS="-D warnings"` and then this book,
and reports where both landed. `create-missing = false` in `book.toml` means a link to a page that
does not exist fails the build: a dead link in the manual is a defect in the manual.

## Checking the architecture

```bash
cargo xtask check-layers
```

Reads `layers.toml` and the real dependency graph and reports every crate that depends outside its
permitted set — every violation, not the first. See [Workspace layout](workspace-layout.md).
