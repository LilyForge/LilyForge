// SPDX-License-Identifier: MIT OR Apache-2.0

//! The semantic model: symbol tables, the statically inferred context tree, and
//! override/set/tweak/revert tracking.
//!
//! Everything here is computed by walking the typed AST ([`crate::ast`]) against the
//! [`crate::builtins::BuiltinDb`] extracted from a real installation — never by executing Scheme
//! (ADR-0002). A fact this module produces (an unresolvable context nesting, a mis-scoped override)
//! is exactly that: a fact, carrying enough context (a [`lilycore::span::TextRange`], a resolved
//! [`context_tree::ContextTree`] index) to become a `Diagnostic` — [`crate::diagnostics`] assigns
//! the code and the message; this module does not.
//!
//! # Example: a mis-scoped override, represented as data
//!
//! ```
//! use lilycore::text::Text;
//! use lilyparse::builtins::{BuiltinDb, BuiltinDbVersion};
//! use lilyparse::parser::parse;
//! use lilyparse::semantic::{collect_override_sites, ContextTree};
//!
//! let db = BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0))
//!     .expect("2.26.0 is embedded in this crate");
//! let text = Text::from_str("{ \\new Voice { \\override Beam.color = #red c4 } }")
//!     .expect("valid text");
//! let parsed = parse(&text);
//!
//! let tree = ContextTree::build(&parsed.syntax(), db);
//! let sites = collect_override_sites(&parsed.syntax(), &tree);
//!
//! // Not a diagnostic — a fact: this override's real, resolved context was `Voice`. Whether
//! // that is a mistake is the diagnostic layer's judgement, not this module's.
//! assert_eq!(sites[0].context.context_type.as_deref(), Some("Voice"));
//! ```

pub mod context_tree;
pub mod overrides;
pub mod symbols;

pub use context_tree::{ContextNode, ContextTree, Nesting};
pub use overrides::{collect_override_sites, replay_stack, ContextRef, OverrideKind, OverrideSite};
pub use symbols::{AssignmentScope, SymbolEntry, SymbolTable};
