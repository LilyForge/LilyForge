// SPDX-License-Identifier: MIT OR Apache-2.0

//! The builtin database: everything about LilyPond's vocabulary — grobs, grob properties,
//! interfaces, contexts, context properties, translators, markup commands, music functions, note
//! names, drum names, output-definition variables, header fields, clefs, MIDI instruments, music
//! glyphs, accidental styles, key modes and repeat types — that is only available by reading a real
//! installation, never by reading a specification (`docs/adr/0002-native-rust-parser.md`'s
//! *Consequences*).
//!
//! # The two sides of this boundary
//!
//! - **The generator is `xtask gen-builtins`**, excluded from the workspace's layered dependency
//!   graph (`layers.toml`) and therefore free to depend on `lilytool` for toolchain discovery and
//!   on this crate for [`schema`]'s types — see that file's `xtask` -> `lilytool` and
//!   `xtask` -> `lilyparse` entries for why both are narrow, named exceptions rather than a
//!   general relaxation.
//! - **This crate never invokes LilyPond, never depends on `lilytool`, and never reads a data
//!   tree at runtime.** [`db::BuiltinDb`] deserialises data `xtask gen-builtins` generated and this
//!   repository commits, embedded with `include_bytes!` — the same shape `lilytool`'s captured
//!   `-dhelp` golden files use, applied to a larger, more structured dataset.
//!
//! # One vocabulary is transcribed, and it says so
//!
//! Every table here is extracted from evaluated LilyPond state except one: `\repeat`'s type words
//! ([`db::BuiltinDb::repeat_types`]), whose alist is written inline inside `make-repeat` and bound
//! to no name any accessor can reach. It is a [`schema::CuratedVocabulary`], which carries the
//! release a human read and the Notation Reference section they read — and `xtask gen-builtins`
//! still refuses to write a word the installation it is extracting from rejects, so the
//! transcription is checked against the same evidence everything else here is derived from.
//!
//! Two vocabularies that looked as though they would have to be transcribed alongside it turned out
//! to have registries after all — `accidental-styles` is a `define-session-public` alist, and
//! `\key`'s own `number-pair-list?` predicate identifies the scale definitions exactly — and are
//! extracted. `crates/lilyparse/tests/vocabulary_oracle.rs` compiles all three vocabularies against
//! a real LilyPond.
//!
//! # A ranking signal is not a filter
//!
//! [`db::BuiltinDb::context_relevant_properties`] answers which properties a context's own default
//! translators declare. That is a real signal and an **incomplete** one — `midiInstrument` is
//! declared by no translator yet is exactly what a user sets in a `Staff`'s `\with` block — so a
//! caller may sort on it and may not filter on it. A test in [`db`] pins the counter-example.
//!
//! # No procedure or closure value is ever embedded
//!
//! [`schema::SchemeValue::Callback`] records a procedure's *name*, never the procedure itself —
//! this crate parses LilyPond source and never executes Scheme, and a callback embedded as
//! executable data would violate that categorically (ADR-0002).
//!
//! # Example
//!
//! ```
//! use lilyparse::builtins::{BuiltinDb, BuiltinDbVersion};
//!
//! let db = BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0))
//!     .expect("2.26.0 is embedded in this crate");
//! assert_eq!(db.version(), BuiltinDbVersion::new(2, 26, 0));
//!
//! let note_head = db.grob("NoteHead").expect("NoteHead is a real grob");
//! assert_eq!(note_head.class, "Item");
//!
//! let bold = db.markup_command("bold").expect("\\bold is a real markup command");
//! assert_eq!(bold.arity, 1);
//!
//! // Context properties are their own namespace, distinct from grob properties: what a
//! // `\with { … }` block, a `\set` or a `\context { … }` definition sets.
//! let instrument_name = db.context_property("instrumentName").expect("a real context property");
//! assert_eq!(instrument_name.type_predicate, "cheap-markup?");
//! assert!(db.grob_property("instrumentName").is_none());
//!
//! // Translators — engravers and performers — carry what they create and what they declare.
//! let note_heads = db.translator("Note_heads_engraver").expect("a real engraver");
//! assert!(note_heads.grobs_created.iter().any(|grob| grob == "NoteHead"));
//!
//! // The closed vocabularies are plain, sorted word lists.
//! assert!(db.clefs().iter().any(|clef| clef == "treble"));
//! assert!(db.key_modes().iter().any(|mode| mode == "dorian"));
//!
//! // `\paper`'s variables carry the default value this release gives them.
//! let paper = db.output_def_variables("paper").expect("the default \\paper definition");
//! assert!(paper.names().contains(&"indent"));
//!
//! // An unknown name never panics; it answers `None`.
//! assert!(db.grob("NoSuchGrobEverInvented").is_none());
//! assert!(db.output_def_variables("no-such-output-definition").is_none());
//! ```

pub mod catalog;
pub mod db;
pub mod schema;

pub use catalog::{CatalogAnswer, CatalogEntry, CatalogKind, CatalogQuery};
pub use db::{is_extra_command, BuiltinDb};
pub use schema::BuiltinDbVersion;
