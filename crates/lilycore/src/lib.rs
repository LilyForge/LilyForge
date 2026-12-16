// SPDX-License-Identifier: MIT OR Apache-2.0

//! Shared foundations for the LilyForge ecosystem.
//!
//! # Charter
//!
//! **Owns**: the vocabulary types every other crate needs, so that they are defined once: error
//! conventions, typed identifiers, source positions, the unified `Diagnostic` model, cooperative
//! cancellation, text handling (rope, line index, offset conversions across UTF-8/UTF-16/UTF-32),
//! the virtual file system with unsaved-buffer overlays and file watching, layered typed
//! configuration, and `tracing` setup with path redaction.
//!
//! **Does not own**: anything about LilyPond. `lilycore` does not know what a grob is. If a type
//! mentions music, it is in the wrong crate. The single exception is
//! [`DiagnosticSource::LilyBuild`](diagnostic::DiagnosticSource::LilyBuild), which carries a version
//! string as a provenance label and never interprets it.
//!
//! **Depends on**: nothing in the ecosystem.
//!
//! The layer this crate belongs to, the crates it is permitted to depend on and the architectural
//! contracts it owes are defined in [`docs/ARCHITECTURE.md`][arch] §3.1. Those rules are enforced
//! mechanically by `cargo xtask check-layers` against `layers.toml`; they are not a review
//! obligation.
//!
//! # Module map
//!
//! ```text
//! lilycore
//! ├── error      CoreError, Result                        (depends on: nothing)
//! ├── id         FileId, Symbol, Interner, id! macro      (nothing)
//! ├── span       TextSize, TextRange, Span                (error, id)
//! ├── cancel     CancellationToken, Cancelled             (nothing)
//! ├── text       Text, LineIndex, PositionEncoding,       (error, span)
//! │              LineEnding, TextEdit, TextEdits, OffsetMap
//! ├── diagnostic Diagnostic, Severity, DiagnosticCode,    (error, id, span, text)
//! │              DiagnosticSource, SuggestedFix
//! ├── vfs        VfsPath, Vfs, FileSystem, FileWatcher    (error, id, text, cancel)
//! ├── config     ConfigLayer, Resolved<T>, ConfigHandle,  (error, id, span, text, diagnostic, vfs)
//! │              CoreConfig, ConfigDirs
//! └── obs        init, ObsConfig, ObsGuard, redact_path   (error, config, vfs)
//! ```
//!
//! Module dependencies run strictly downward and there are no cycles between them. This is a review
//! obligation, not a mechanical one: `cargo xtask check-layers` reasons about crates, and extending
//! it to modules has not been done.
//!
//! Two placements are worth stating because they were decisions rather than defaults.
//! [`TextEdit`](text::TextEdit) lives in [`text`], not in [`span`], because applying one is a rope
//! operation and its replacement is a `String`; [`diagnostic`] therefore depends on [`text`] for the
//! edits inside a [`SuggestedFix`](diagnostic::SuggestedFix). And [`error`] depends on no sibling of
//! its own, which is why its variants carry `camino` paths and raw offsets rather than
//! [`VfsPath`](vfs::VfsPath) and [`Span`](span::Span) — see that module's documentation.
//!
//! # Feature matrix
//!
//! | Feature | Default | Enables |
//! |---|---|---|
//! | `serde` | off | `serde` derives on the public data types: [`Diagnostic`](diagnostic::Diagnostic), [`Span`](span::Span), [`TextEdit`](text::TextEdit), [`VfsPath`](vfs::VfsPath) and the rest |
//! | `async` | off | [`CancellationToken::cancelled`](cancel::CancellationToken::cancelled), and the `tokio` driver behind [`FileWatcher::into_async_receiver`](vfs::FileWatcher::into_async_receiver) |
//! | `watch` | off | the `notify`-based [`FileWatcher`](vfs::FileWatcher) |
//! | `schema` | off | [`json_schema_for`](config::json_schema_for). Implies `serde` |
//! | `json` | off | [`LogFormat::Json`](config::LogFormat) in [`obs::init`] |
//! | `fonts` | off | `fonts`: the fonts installed on this computer, and the files that draw a score, through `read-fonts` |
//!
//! **`--no-default-features` builds, and provides every module** — not only `error`, `id`, `span`,
//! `diagnostic`, `cancel`, `text` and the in-memory `vfs`. That follows from what the features are
//! actually for: keeping `tokio` and `notify` out of the dependency closure of a crate that uses
//! neither, which is `lilyparse`. Nothing about configuration or logging needs a runtime.
//!
//! Two notes on the matrix, both deliberate:
//!
//! - The `serde` **crate** is a mandatory dependency, because [`config`] parses TOML with it, so the
//!   `serde` **feature** gates only the derives on the data types. The configuration types
//!   ([`CoreConfig`](config::CoreConfig), [`LogLevel`](config::LogLevel),
//!   [`WatcherConfig`](vfs::WatcherConfig), [`PositionEncoding`](text::PositionEncoding)) therefore
//!   derive `serde` unconditionally: their implementations are load-bearing, not optional.
//! - `json` puts the machine-readable configuration layer behind a feature of its own, so that a
//!   crate that reads only TOML does not compile a JSON serialiser.
//!
//! # Contracts this crate owes
//!
//! - **No `unsafe`.** `#![forbid(unsafe_code)]`, with no exception anywhere.
//! - **No panics on any input.** Every fallible operation returns a typed error or an `Option`. There
//!   is no `unwrap`, `expect`, `panic!`, `todo!` or `unimplemented!` outside test and benchmark code,
//!   which the workspace lint table enforces.
//! - **Every conversion between an offset and a line/column pair names its encoding.** There is no
//!   default and no function that omits it. See [`docs/POSITION-ENCODING.md`][enc].
//! - **Every test runs in memory**, except those explicitly exercising
//!   [`OsFileSystem`](vfs::OsFileSystem), the [`FileWatcher`](vfs::FileWatcher), symlink resolution and
//!   atomic writes, and the one `fonts` test that lists the platform's installed fonts. No test
//!   depends on the developer's home directory.
//!
//! [arch]: https://github.com/LilyForge/LilyForge/blob/main/docs/ARCHITECTURE.md
//! [enc]: https://github.com/LilyForge/LilyForge/blob/main/docs/POSITION-ENCODING.md
//!
//! # Example
//!
//! A virtual filesystem over memory, an unsaved buffer laid over a file on disk, a position converted
//! into two encodings, and a diagnostic that names its own file — which is most of the crate in one
//! page.
//!
//! ```
//! use std::sync::Arc;
//!
//! use lilycore::diagnostic::{
//!     CodeProducer, Diagnostic, DiagnosticCode, DiagnosticSource, Severity,
//! };
//! use lilycore::span::{Span, TextRange, TextSize};
//! use lilycore::text::{PositionEncoding, Text};
//! use lilycore::vfs::{CaseSensitivity, FileSystem, MemoryFileSystem, Vfs, VfsPath};
//!
//! # fn main() -> Result<(), lilycore::error::CoreError> {
//! // A filesystem that exists only in memory, holding one file.
//! let fs = Arc::new(MemoryFileSystem::new());
//! let path = VfsPath::new("/scores/hymn.ly")?;
//! fs.insert_str(path.clone(), "\\version \"2.26.0\"\n{ c d e }\n");
//!
//! let shared: Arc<dyn FileSystem> = fs;
//! let mut vfs = Vfs::new(shared, CaseSensitivity::Sensitive);
//! let file = vfs.file_id(&path);
//! assert_eq!(vfs.version(file), 0);
//! assert_eq!(vfs.contents(file)?.line_index().line_count(), 3);
//!
//! // The editor has the file open, with an unsaved change: a lyric with a non-ASCII character.
//! vfs.set_overlay(file, Text::from_str("{ c d e }\n\\addlyrics { Kyrie e-lé-i-son }\n")?);
//! assert!(vfs.has_overlay(file));
//! assert_eq!(vfs.version(file), 1);
//!
//! // Read a snapshot. It is an owned value: no lock is held while we work with it.
//! let text = vfs.contents(file)?;
//! let index = text.line_index();
//!
//! // The `é` is two UTF-8 bytes and one UTF-16 code unit, so the column differs by encoding — which
//! // is exactly why every conversion has to name one.
//! let end_of_lyrics = index.line_range(1).expect("there is a second line").end();
//! let utf8 = index.offset_to_line_col(end_of_lyrics, PositionEncoding::Utf8);
//! let utf16 = index.offset_to_line_col(end_of_lyrics, PositionEncoding::Utf16);
//! assert_eq!(utf8.expect("a valid position").col, 32);
//! assert_eq!(utf16.expect("a valid position").col, 31);
//!
//! // A diagnostic against that file, in the one representation the whole ecosystem uses.
//! let diagnostic = Diagnostic::builder(
//!         DiagnosticCode::new(CodeProducer::LilyParse, 1),
//!         Severity::Warning,
//!     )
//!     .message("no \\version statement; convert-ly cannot tell what to upgrade from")
//!     .primary(Span::new(file, TextRange::at(TextSize::ZERO, TextSize::new(1))?))
//!     .source(DiagnosticSource::LilyParse)
//!     .build()?;
//!
//! assert_eq!(diagnostic.code.to_string(), "LP0001");
//! assert_eq!(diagnostic.severity.to_lsp(), 2);
//! // The diagnostic names its own file, which is what makes it attributable across `\include`.
//! assert_eq!(vfs.path(diagnostic.primary.file), Some(&path));
//! # Ok(())
//! # }
//! ```

// `docs/CONVENTIONS.md` §1.1 requires both at every crate root. They duplicate the
// workspace lint table on purpose: a reader of this file should not have to open the
// root manifest to learn that undocumented items and `unsafe` are refused here.
#![deny(missing_docs)]
#![forbid(unsafe_code)]

pub mod build_info;
pub mod cancel;
pub mod config;
pub mod diagnostic;
pub mod error;
pub mod fileset;
#[cfg(feature = "fonts")]
pub mod fonts;
pub mod id;
pub mod obs;
pub mod span;
pub mod text;
pub mod vfs;
