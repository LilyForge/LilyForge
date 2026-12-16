// SPDX-License-Identifier: MIT OR Apache-2.0

//! The LilyPond language front end.
//!
//! # Charter
//!
//! **Owns**: everything derived from source text without running LilyPond: the mode-stack lexer;
//! the lossless CST; the recursive-descent parser with error recovery; incremental reparsing; the
//! typed AST layer; the builtin database extracted from a real installation; the semantic model —
//! symbol tables, statically inferred context tree, tracking of
//! `\override`/`\set`/`\tweak`/`\revert` with real scope and source site; exact-rational musical
//! time; the cross-file index; static diagnostics; the canonical formatter; and the incremental
//! query engine.
//!
//! **Does not own**: running LilyPond, and any claim about what a score *looks like*. `lilyparse`
//! knows what the source says, never what it renders to.
//!
//! **Depends on**: `lilycore` only. An earlier draft of `docs/ARCHITECTURE.md` §3.6 also named
//! `lilytool`; there is no actual use for toolchain discovery in lexing or tree machinery, so that
//! document was corrected rather than an unneeded dependency added — see *Dependency correction*
//! below. It must never depend on `lilybuild`; see `docs/ARCHITECTURE.md` §2.1(3) and
//! `layers.toml`.
//!
//! The layer this crate belongs to, the crates it is permitted to depend on and the architectural
//! contracts it owes are defined in [`docs/ARCHITECTURE.md`][arch] §3.6. Those rules are enforced
//! mechanically by `cargo xtask check-layers` against `layers.toml`; they are not a review
//! obligation.
//!
//! # Status
//!
//! Complete. The **grammar specification** (`docs/LILYPOND-GRAMMAR.md`), the **mode-stack lexer**
//! ([`lexer`]), and the **lossless green/red syntax tree** ([`syntax`]). The **recursive-descent
//! parser with error recovery** ([`parser`]): a real, grammar-shaped [`syntax::SyntaxNode`] tree
//! for every construct the grammar document describes, built by driving
//! [`syntax::builder::TreeBuilder`] over [`lexer::Lexer`]'s tokens. **Incremental reparsing**
//! ([`incremental`]), the **typed AST layer** ([`ast`]), and the **incremental query engine**
//! ([`db`]). The **builtin database** ([`builtins`]) extracted from a real installation, and the
//! **semantic model** ([`semantic`], [`music`]) built by walking the typed AST against it — answers
//! about meaning rather than only about what the source says, within the honest limit ADR-0002
//! draws (never by executing Scheme). The **cross-file index** ([`index`]), **static diagnostics**
//! ([`diagnostics`], the `LP0001…` catalogue converting every fact the parser and the semantic
//! model defer), the **canonical formatter** ([`fmt`]), **semantic source transformations**
//! ([`transform`]), a `cargo-fuzz` target (`fuzz/`, a standalone crate outside this one's own
//! dependency graph), and the differential-conformance measurement against a real LilyPond that
//! ADR-0002 promised from the start (`cargo xtask measure-conformance`, `docs/CONFORMANCE.md`).
//! `lilyforge fmt` and `lilyforge check` expose it from the command line. Through all of this,
//! `lilyparse` depends on `lilycore` only.
//!
//! # Dependency correction
//!
//! This crate needs toolchain discovery for exactly nothing: lexing and tree construction consume
//! a `lilycore::text::Text` value already in memory and never touch the filesystem or a LilyPond
//! installation (see *Persistence* below, and `docs/LILYPOND-GRAMMAR.md`'s own note that this
//! crate never executes LilyPond source). The prior "Depends on: `lilycore`, `lilytool`" line in
//! `docs/ARCHITECTURE.md` §3.6 was corrected to `lilycore` only; `crates/lilyparse/Cargo.toml`
//! never declared a `lilytool` dependency to begin with, so there was nothing to remove there —
//! only the architecture document's prose needed fixing, per that document's own §12 precedent for
//! recording a divergence explicitly rather than papering over it.
//!
//! # No panics, ever
//!
//! The load-bearing guarantee of this crate: a language server calls this crate on every keystroke
//! of text a user is actively, transiently getting wrong, and a panic there takes the editor down.
//! [`lexer::Lexer`] and [`parser::parse`] are total over their documented input, proven by the
//! proptests in `tests/no_panic.rs`.
//!
//! # Persistence, concurrency
//!
//! This crate touches no filesystem and no cache: it reads a `Text` already in memory and produces
//! trees already in memory. Lexing and tree construction are synchronous, single-threaded,
//! CPU-bound functions with no I/O and no async — this crate does not depend on `tokio` at all,
//! consistent with `docs/ARCHITECTURE.md` §8's rule that this kind of work never runs on the async
//! executor. Cancellation is out of scope for lexing or building the flat harness's tree for a
//! single file (both are fast enough not to be a cancellation point in their own right); real
//! cancellable, incremental work across many files is [`db::AnalysisHost`]'s, where
//! `lilycore::cancel::CancellationToken` actually matters for this crate's family of operations.
//!
//! [`syntax::builder::TreeBuilder`]'s interning pool is **per build, not global-and-shared** — see
//! that module's documentation for the tradeoff, which matters because the query engine lexes
//! multiple files in parallel.
//!
//! # Examples
//!
//! ```
//! use lilycore::text::Text;
//! use lilyparse::lexer::{Lexer, TokenKind};
//!
//! let text = Text::from_str("{ c4 d4 e4 f4 }").expect("valid text");
//! let mut lexer = Lexer::new(&text);
//! let first = lexer.next_token().expect("at least one token");
//! assert_eq!(first.kind, TokenKind::LBrace);
//! ```
//!
//! [arch]: https://github.com/LilyForge/LilyForge/blob/main/docs/ARCHITECTURE.md

// `docs/CONVENTIONS.md` §1.1 requires both at every crate root. They duplicate the
// workspace lint table on purpose: a reader of this file should not have to open the
// root manifest to learn that undocumented items and `unsafe` are refused here.
#![deny(missing_docs)]
#![forbid(unsafe_code)]

pub mod ast;
pub mod builtins;
pub mod db;
pub mod diagnostics;
pub mod directives;
pub mod error;
pub mod fmt;
pub mod incremental;
pub mod index;
pub mod lexer;
pub mod music;
pub mod parser;
pub mod semantic;
pub mod syntax;
pub mod transform;

pub use error::LexError;
pub use parser::{parse, parse_with_builtins, Parse, SyntaxError};
