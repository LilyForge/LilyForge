# API reference

The API reference is rustdoc, generated from the crates themselves. Build it locally:

```bash
cargo xtask docs
```

The command builds the whole workspace's documentation with `RUSTDOCFLAGS="-D warnings"`, then this
book, and reports where both landed; the rustdoc entry point is `target/doc/index.html`.

**Every crate carries its charter as crate-level documentation** — what it owns, what it explicitly
does *not* own, which crates it may depend on, and which step implements it. Read that before the
item list: the charter is where a crate's boundaries are stated, and most questions about where a
piece of logic belongs are answered there rather than in any individual type.

`#![deny(missing_docs)]` is set at every crate root, so there are no undocumented public items —
that is a compile error here, not a review note.

## The TypeScript side

`packages/lilybridge-client` is **generated**, not written: `cargo xtask gen-schema` emits JSON
Schema from `lilybridge`'s Rust DTOs, and `cargo xtask gen-ts` turns that into TypeScript. A CI job
fails on drift between the committed output and what regeneration would produce, so the two sides
of the boundary cannot disagree. Read
[`docs/BRIDGE-PROTOCOL.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/BRIDGE-PROTOCOL.md) for
the protocol itself, and [`lilybridge`](developer-guide/lilybridge.md) for how to add a domain.

## Publication

Nothing is published yet. The crates go to `docs.rs` with the first release; until
then the reference is local-only, because publishing documentation for crates nobody can depend on
would be advertising rather than documentation.
