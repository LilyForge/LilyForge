// SPDX-License-Identifier: MIT OR Apache-2.0

//! The boundary between Rust and TypeScript.
//!
//! # Charter
//!
//! **Owns**: the wire protocol: request/response/event envelopes ([`envelope`]), correlation, a
//! uniform error model, cancellation semantics, streaming and progress, versioning rules
//! ([`version`]); the shared DTOs for every domain this crate backs ([`dto`]), with JSON Schema
//! generated from the Rust types ([`schema`]) and TypeScript generated and drift-checked in CI
//! (`packages/lilybridge-client`); transports (Tauri IPC, stdio, WebSocket — [`transport`]); and a
//! typed event bus ([`bus`]) with filtered subscriptions, backpressure and coalescing.
//!
//! **Does not own**: domain logic. A DTO is a projection of a domain type, never a place where a
//! decision is made.
//!
//! **Depends on**: `lilycore`, `lilyproject`, `lilybuild`, `lilytool` (for [`dto::build`]'s
//! `ToolchainDto` — see that module's own rustdoc for why this is a deliberate, layer-permitted
//! addition beyond ADR-0008's own prose list), `groblens` and `grobtrace` (for the `grob`/
//! `geometry`/`trace` domains — see the next section), `lilyparse` (for `crate::grob::GrobState`'s
//! own throwaway static analysis, mirroring `apps/lilyforge-cli`'s own), `schemars`, `tokio` and
//! `tokio-tungstenite` for the dispatch loop and the two always-available transports, plus,
//! **optionally and feature-gated**, `tauri`.
//!
//! # The `grob`/`geometry`/`trace` domains: the fictitious fifth domain's prediction, collected
//!
//! The envelope, dispatch loop and schema pipeline were first built against a test-only, fictitious
//! domain, specifically to prove that adding a real one later would be "a new `dto` module and a
//! dependency line," never a redesign. The grob tools collected on that bet:
//! [`dto::grob`]/[`dto::geometry`] project `groblens`'s already-real model/overlay/ query/sourcemap
//! types, [`dto::trace`] projects `grobtrace`'s provenance/override-generation types,
//! `crate::grob::GrobState` holds this session's per-build grob indices (mirroring
//! `crate::preview::PreviewState`'s own established pattern), and
//! `crate::handlers::register_grob_handlers` registers their dispatcher methods. `envelope`,
//! `dispatch` and `bus` needed **no** change — exactly the outcome the fictitious domain predicted.
//! The fictitious domain itself (`dto::fictitious`, the `fictitious-fifth-domain` feature,
//! `tests/fictitious_fifth_domain.rs`) is retired now that a real one exists, per its own stated
//! instruction.
//!
//! # Status
//!
//! Every domain is implemented. The example below is a compiling doctest; it does not assert
//! anything about the wire protocol, only that the crate builds, links, and is nameable by a
//! dependant.
//!
//! ```
//! use lilybridge as _;
//! ```
//!
//! [arch]: https://github.com/LilyForge/LilyForge/blob/main/docs/ARCHITECTURE.md

// `docs/CONVENTIONS.md` §1.1 requires both at every crate root. They duplicate the
// workspace lint table on purpose: a reader of this file should not have to open the
// root manifest to learn that undocumented items and `unsafe` are refused here.
#![deny(missing_docs)]
#![forbid(unsafe_code)]

pub mod bus;
// The workbench's own settings type, kept
// out of `lilycore::config::CoreConfig` for that type's own stated reason.
pub mod config;
// Which files a request may reach. Crate-private: a transport gets refusals, never the policy.
mod containment;
pub mod dispatch;
// The domains added after the shell's own, one module each,
// registered alongside `handlers::register_shell_handlers`.
pub mod domain;
pub mod dto;
pub mod envelope;
// Per-build grob/geometry/provenance session state. Crate-
// private for the same reason `preview` is: an implementation detail of `handlers::ShellState`,
// never named directly outside this crate.
mod grob;
pub mod handlers;
// Point-and-click and artifact-fetch session state. Crate-
// private — `PreviewState` itself is an implementation detail of `handlers::ShellState`, reached
// from outside this crate only through `ShellState`'s own public surface
// (`handlers::ShellState::read_artifact_bytes`), never named directly. `apps/lilyforge/src-tauri`
// therefore needs no new `use` beyond what it already has for `lilybridge::handlers::ShellState`.
mod preview;
pub mod schema;
pub mod theme;
pub mod transport;
pub mod version;
