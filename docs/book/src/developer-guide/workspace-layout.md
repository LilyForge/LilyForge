# Workspace layout

```text
Cargo.toml        virtual manifest: members, shared metadata, dependency versions, lints, profiles
layers.toml       the layer policy, enforced by `cargo xtask check-layers`
deny.toml         licence, advisory, ban and source policy, enforced by `cargo deny check`
rustfmt.toml      formatting, checked by `cargo fmt --all --check`
crates/           the ten libraries
apps/             the three applications
packages/         lilybridge-client: the TypeScript client generated from lilybridge's schemas
xtask/            workspace automation, invoked as `cargo xtask`
fixtures/         the shared `.ly` corpus and its manifest
examples/         reference editor configurations for lilyls-server
e2e/              the tauri-driver end-to-end suite for the desktop application
docs/             the normative documents and the ADRs
docs/book/        this manual
```

## The fourteen Cargo members

Membership is listed explicitly in the root manifest, never as a glob: a crate that appears by
accident must show up in review as a change to that list.

| Rank | Members |
|---|---|
| `foundations` | `lilycore`, `lilytool`, `lilyfixtures` |
| `domain` | `lilyproject`, `lilybuild`, `lilyparse` |
| `services` | `lilyls`, `groblens`, `grobtrace` |
| `boundary` | `lilybridge` |
| `applications` | `lilyforge-cli`, `lilyls-server`, `lilyforge` (`apps/lilyforge/src-tauri`) |
| excluded | `xtask` — automation, deliberately outside the architecture |

## Where the rules live

The workspace is meant to be self-enforcing: a rule that exists only in prose is a rule that gets
skipped. Each mechanism owns one part of the policy.

| Rule | Enforced by |
|---|---|
| Lints, documentation coverage, no `unsafe`, no `unwrap` outside tests | `[workspace.lints]` in the root `Cargo.toml`, with `-D warnings` in CI |
| One version of every third-party crate, declared once | `[workspace.dependencies]`; crates write `dep.workspace = true` |
| Licences, advisories, duplicate versions, dependency sources | `deny.toml` |
| Which crate may depend on which | `layers.toml`, checked by `cargo xtask check-layers` |
| Every `ls/*` handler in the IDE is a thin translation | `cargo xtask check-ls-handlers` |
| Formatting | `rustfmt.toml`, checked by `cargo fmt --all --check` |

## The layer rule

`docs/ARCHITECTURE.md` §2.1 defines four layers and forbids depending upward. Cargo enforces
acyclicity but has no notion of layers, so `layers.toml` declares five ranks — the architecture's
fourth layer split into `boundary` and `applications`, so that "applications are leaves" is
mechanically true rather than merely stated — the crate-to-rank assignment, and the same-rank
prohibitions the rank rule cannot express: `lilyparse` ↛ `lilybuild`, and the five edges that keep
the desktop application's Rust half honest — `lilyforge` may not reach `lilyproject`, `lilybuild`,
`lilyparse`, `groblens` or `grobtrace`, only `lilybridge` and (by a named charter exception)
`lilyls`.

Two kinds of escape hatch exist, both named and both narrow:

- **An exemption**: `lilyfixtures` may be a dev-dependency of anything at any rank, because test
  support is what it is — and it is a violation the moment it appears as a normal dependency.
- **A permission**: an edge allowed by name, with its reasoning recorded in `layers.toml` itself.
  There are exactly two families of them today — `lilyforge-cli` → `lilyfixtures`, conditional on
  the dependency staying **optional and outside the default features**, and `xtask` → the handful
  of crates whose own types its generators serialise.

`cargo xtask check-layers` reports every violation, not the first, and names both crates and both
layers in each message. If it rejects a dependency you were about to add, changing `layers.toml` is
almost never the right fix.

## Why `apps/lilyforge` is only half a Cargo member

`apps/lilyforge/src-tauri` — the Rust half of the desktop application — **is** a workspace member,
and `cargo build --workspace` builds it with no Node toolchain present at all (a dedicated CI job
strips Node from `PATH` to prove it). The frontend half — `apps/lilyforge/package.json` and
`apps/lilyforge/src/` — stays outside the Cargo workspace, exactly as `packages/lilybridge-client`
does, so that a Rust-only contributor never needs Node to build and test the workspace.

The Cargo package is named `lilyforge` and its binary is `lilyforge-desktop`, because
`apps/lilyforge-cli` already owns the name a user types.
