// SPDX-License-Identifier: MIT OR Apache-2.0

//! The lossless concrete syntax tree: [`kind::SyntaxKind`], the green tree, the red tree, and the
//! builder that produces one from the other — ADR-0001 made concrete.
//!
//! **Owns**: [`kind::SyntaxKind`]; [`green::GreenNode`]/[`green::GreenToken`] (interned,
//! position-free); [`red::SyntaxNode`]/[`red::SyntaxToken`] (positioned, on demand);
//! [`builder::TreeBuilder`] (the event sink `crate::parser` drives).
//!
//! # `tokenize_flat` is retired
//!
//! This module's tree machinery was first built against a minimal, deliberately ungrammatical flat
//! tree-building harness (`tokenize_flat`), because no real grammar-driven builder existed yet to
//! exercise it honestly. [`crate::parser`] is that builder, and the harness is deleted rather than
//! kept alongside it — see `crate::parser`'s module documentation for why demoting it to a
//! `#[cfg(test)]`-only helper was rejected in favour of deletion.
//!
//! # The seam to incremental reparsing
//!
//! The green tree's structural sharing (`green`'s module documentation) is precisely what makes
//! incremental reparsing affordable — a green node is reused, not recomputed, when an edit falls
//! entirely outside it. This module does not implement reuse-on-edit ([`crate::incremental`] does);
//! it only builds the interning that reuse depends on.

pub mod builder;
pub mod green;
pub mod kind;
pub mod red;

pub use green::{GreenChild, GreenNode, GreenToken};
pub use kind::SyntaxKind;
pub use red::{Descendants, SyntaxElement, SyntaxNode, SyntaxToken};
