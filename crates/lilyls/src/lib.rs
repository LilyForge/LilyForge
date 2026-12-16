// SPDX-License-Identifier: MIT OR Apache-2.0

//! The LilyPond Language Server Protocol implementation, as a library.
//!
//! # Charter
//!
//! **Owns**: the Language Server Protocol implementation as a library — lifecycle, capability and
//! position-encoding negotiation, document synchronisation onto the VFS overlay, merging of static
//! and compiler diagnostics with deduplication and correct attribution across `\include`
//! boundaries, completion, hover, navigation, semantic tokens, formatting, code actions, cross-file
//! rename, folding/selection ranges, document links, inlay hints, signature help, and the
//! namespaced `lilyforge/*` protocol extensions that degrade cleanly for generic clients.
//!
//! **Does not own**: transport. The library is transport-agnostic; `apps/lilyls-server` supplies
//! stdio and the IDE supplies `lilybridge`.
//!
//! **Depends on**: `lilycore`, `lilyparse`, `lilybuild`, `lilyproject`, `lsp-types`. This is the
//! crate where the parse side and the build side meet, by design.
//!
//! The layer this crate belongs to, the crates it is permitted to depend on and the architectural
//! contracts it owes are defined in [`docs/ARCHITECTURE.md`][arch] §3.7. Those rules are enforced
//! mechanically by `cargo xtask check-layers` against `layers.toml`; they are not a review
//! obligation.
//!
//! # Status
//!
//! Complete: lifecycle, negotiation, sync, diagnostics, completion, hover, navigation, semantic
//! tokens, formatting, code actions, cross-file rename, folding/selection ranges, document links,
//! inlay hints, signature help and the `lilyforge/*` extensions.
//!
//! # Scope
//!
//! [`LanguageServer`] implements LSP lifecycle and capability negotiation (including position
//! encoding), document synchronisation onto [`lilycore::vfs::Vfs`]'s overlay, wires
//! [`lilyparse::db::AnalysisHost`] to a real, resolved [`lilyproject::model::Workspace`], merges
//! static diagnostics with retained build diagnostics, and implements completion, hover,
//! navigation, semantic tokens, formatting, code actions, rename, folding/selection ranges,
//! document links, inlay hints, signature help, and the `lilyforge/*` extension namespace. No
//! transport, no process, no `apps/lilyls-server` — every method here takes and returns plain
//! values, proven by this crate's own fake-client test harness (`tests/`), which calls every
//! method directly with constructed `lsp_types` values.
//!
//! ```
//! use lilycore::cancel::CancellationToken;
//! use lilycore::vfs::Vfs;
//! use lilyls::{LanguageServer, ServerConfig};
//!
//! let (vfs, fs) = Vfs::in_memory();
//! fs.insert_str(
//!     lilycore::vfs::VfsPath::new("/score.ly").unwrap(),
//!     "\\version \"2.24.0\"\n{ c'4 d'4 e'4 f'4 }\n",
//! );
//!
//! let mut server = LanguageServer::new(vfs, ServerConfig::default());
//! server.initialize(lilyls::test_support::fake_initialize_params()).unwrap();
//! server.initialized();
//!
//! server.did_open(lilyls::test_support::fake_did_open(
//!     "file:///score.ly",
//!     "\\version \"2.24.0\"\n{ c'4 d'4 e'4 f'4 }\n",
//! ));
//!
//! let token = CancellationToken::new();
//! let uri: lsp_types::Uri = "file:///score.ly".parse().unwrap();
//! let diagnostics = server.diagnostics(&uri, &token);
//! assert!(diagnostics.is_some());
//! ```
//!
//! [arch]: https://github.com/LilyForge/LilyForge/blob/main/docs/ARCHITECTURE.md

// `docs/CONVENTIONS.md` §1.1 requires both at every crate root. They duplicate the
// workspace lint table on purpose: a reader of this file should not have to open the
// root manifest to learn that undocumented items and `unsafe` are refused here.
#![deny(missing_docs)]
#![forbid(unsafe_code)]

mod actions;
mod analysis;
mod completion;
mod cst;
mod diagnostics;
mod extensions;
mod format;
mod help;
mod hints;
mod hover;
mod hover_docs;
mod links;
mod navigation;
mod negotiate;
mod outline;
mod rename;
mod search;
mod semtok;
mod server;
mod siginfo;
mod sync;

pub use actions::CONVERT_LY_COMMAND;
pub use extensions::{
    BuildStatusKind, BuildStatusParams, BuildStatusResult, CacheOutcomeKind, GrobQueryParams,
    GrobQueryResult, LastBuildStatus, PointAndClickParams, PointAndClickResult, EXTENSIONS_VERSION,
};
pub use search::{WorkspaceSearchMatch, WorkspaceSearchParams, WorkspaceSearchResult};
pub use server::{LanguageServer, ServerConfig, ServerError};

// Re-exported so that a caller of this crate's public API surface (`diagnostics`,
// `record_build_outcome`) never has to name `lilycore`/`lilybuild` itself just to hold the values
// these methods take and return — `docs/ARCHITECTURE.md` AC-2's shared-vocabulary-types contract,
// not a new type invented here.
pub use lilybuild::BuildOutcome;
pub use lilycore::cancel::CancellationToken;

#[doc(hidden)]
pub mod test_support;

#[cfg(test)]
mod sync_send_check {
    #![allow(missing_docs, clippy::extra_unused_type_parameters)]

    fn assert_send_sync<T: Send + Sync>() {}

    #[test]
    fn language_server_is_send_and_sync() {
        assert_send_sync::<crate::LanguageServer>();
    }
}
