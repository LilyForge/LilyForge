// SPDX-License-Identifier: MIT OR Apache-2.0

//! The recursive-descent parser: `docs/LILYPOND-GRAMMAR.md`'s productions, driven over the
//! mode-stack lexer and [`crate::syntax::builder::TreeBuilder`], with error recovery as a
//! first-class design goal per ADR-0002.
//!
//! **Owns**: [`parse`], [`Parse`], [`SyntaxError`], and every grammar production reachable from
//! [`parse`].
//!
//! # No CLI command
//!
//! A parser is not itself a user-facing capability, so `docs/CLI.md` §0's rule does not require a
//! subcommand for it. The capabilities built on it — native diagnostics and formatting — are
//! `lilyforge check` and `lilyforge fmt`.
//!
//! # Retiring `tokenize_flat`
//!
//! A flat tokenising harness once existed only to exercise the tree machinery honestly before a
//! real grammar existed to drive it. The grammar exists, so the harness is **deleted** rather than
//! kept alongside it (demoting it to a `#[cfg(test)]`-only helper was rejected because both of its
//! only two callers, `tests/round_trip.rs` and `tests/no_panic.rs`, are integration tests outside
//! this crate's own `cfg(test)` boundary and would have needed the same rewrite against `parse`
//! regardless; keeping a second, ungrammatical entry point around after that rewrite would be a
//! confusing duplicate entry point). Both tests now exercise [`parse`] directly.
//!
//! # Error recovery, in one paragraph
//!
//! Every grammar production in this module is written to **always** produce a node — there is no
//! production that can fail to return. A token the current production does not recognise is either
//! (a) accepted as ordinary content when the surrounding grammar is permissive about it (an
//! unpaired slur, a spanner token, a postfix command this crate has no arity table for), or (b)
//! wrapped in a single [`SyntaxKind::ErrorNode`](crate::syntax::kind::SyntaxKind::ErrorNode)
//! covering just that token, with one [`SyntaxError`] recorded, and parsing continues in the same
//! enclosing node — or (c), for a small, fixed set of tokens that can only start a *new* top-level
//! construct, the enclosing sequence is closed early with one diagnostic naming what was expected,
//! and control returns to whatever can actually consume that token. See the crate-private
//! `recovery` module for exactly which case applies where, and `docs/book/` for two worked
//! examples.
//!
//! # Markup-command arity comes from the builtin database
//!
//! A small, hand-seeded table of markup-command arities, scoped to exactly what the fixture corpus
//! exercised and documented as deliberately temporary, once stood in for the database; it is
//! deleted. [`parse_with_builtins`] resolves the real arity from a [`crate::builtins::BuiltinDb`]
//! instead; [`parse`] (for every caller with no database) keeps the honest zero-argument fallback
//! that table's absence always meant for an unseeded name. See
//! `parser::markup::Parser::markup_arity`.

mod driver;
mod markup;
mod modes;
mod music;
mod recovery;
pub(crate) mod reentry;
mod structure;

pub use driver::{parse, parse_with_builtins, Parse};
pub use recovery::SyntaxError;
