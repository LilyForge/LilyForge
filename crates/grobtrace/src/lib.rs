// SPDX-License-Identifier: MIT OR Apache-2.0

//! The typographic debugger: why the engraver did what it did.
//!
//! # Charter
//!
//! **Owns**: explanation: trace event collection with filtering; property provenance, joining
//! runtime trace with `lilyparse`'s static semantic model; the Override Generator; collision
//! analysis over skylines with classification and severity; spacing, line-breaking and page-
//! breaking analysis; Scheme evaluation in the context of a build via a dedicated sandboxed
//! LilyPond process; and the explanation engine that turns measured data into prose.
//!
//! **Does not own**: measurement. Geometry comes from `groblens`; `grobtrace` interprets it.
//!
//! **Depends on**: `lilycore`, `lilybuild`, `lilyparse`, `groblens`.
//!
//! The layer this crate belongs to, the crates it is permitted to depend on and the architectural
//! contracts it owes are defined in [`docs/ARCHITECTURE.md`][arch] §3.9. Those rules are enforced
//! mechanically by `cargo xtask check-layers` against `layers.toml`; they are not a review
//! obligation.
//!
//! # Hard rule
//!
//! The explanation engine states no cause that is not supported by collected data. An
//! explanation with no evidence behind it is a bug of the most damaging kind, because it is
//! convincing.
//!
//! # Status
//!
//! Complete. Property provenance: trace event collection ([`trace`]), the runtime/static join and
//! provenance chain ([`provenance`]), and the Override Generator ([`override_gen`]). Analysis:
//! collision analysis ([`collision`]), spacing and line/page-breaking analysis ([`spacing`]),
//! Scheme evaluation in a dedicated process with breakpoint filtering ([`scheme`]), the
//! evidence-bound explanation engine ([`explain`]), geometric diff ([`diff`]), and the shared
//! [`analysis`] input/completeness shape every one of them reports through.
//!
//! What each analysis can honestly conclude is bounded by what the probe generation in use
//! actually collects, and that boundary is stated per module rather than smoothed over — see
//! [`collision`]'s own documentation, `docs/GROBLENS-PROBE.md` §4 and `docs/EXPLANATIONS.md` §5.
//!
//! `docs/GROBTRACE.md` is the reference for the trace format, the empirical hook matrix by
//! LilyPond version, and every measured basis for a non-obvious decision in this crate.
//!
//! [arch]: https://github.com/LilyForge/LilyForge/blob/main/docs/ARCHITECTURE.md

// `docs/CONVENTIONS.md` §1.1 requires both at every crate root. They duplicate the
// workspace lint table on purpose: a reader of this file should not have to open the
// root manifest to learn that undocumented items and `unsafe` are refused here.
#![deny(missing_docs)]
#![forbid(unsafe_code)]

pub mod analysis;
pub mod collision;
pub mod diff;
pub mod explain;
pub mod override_gen;
pub mod provenance;
pub mod scheme;
pub mod spacing;
pub mod trace;
