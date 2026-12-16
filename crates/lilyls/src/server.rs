// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`LanguageServer`]: lifecycle, capability negotiation, and the session state every other
//! module in this crate reads and writes through `impl LanguageServer` blocks of their own.

use std::time::Duration;

use lilycore::id::FileId;
use lilycore::text::{PositionEncoding, Text};
use lilycore::vfs::Vfs;
use lilyparse::db::AnalysisHost;
use rustc_hash::FxHashMap;

use crate::diagnostics::RetainedDiagnostics;
use crate::extensions::point_and_click::SourceMapCache;
use crate::negotiate;
use crate::semtok::TokenCache;

/// The crate's single documented entry type (`docs/ARCHITECTURE.md` AC-1): one method per LSP
/// request or notification this crate implements, each taking and returning `lsp_types` values.
///
/// Every method is synchronous and takes `&self`/`&mut self`, deliberately: `docs/ARCHITECTURE.md`
/// §8 forbids CPU-bound work on an async executor, and this crate has no executor of its own — the
/// shape (plain values in, plain values out, no lock held across any call) is chosen so that
/// `apps/lilyls-server`'s async transport can call these methods without holding anything across an
/// `.await`.
#[derive(Debug)]
pub struct LanguageServer {
    pub(crate) config: ServerConfig,
    pub(crate) lifecycle: Lifecycle,
    pub(crate) workspace: lilyproject::model::Workspace,
    pub(crate) host: AnalysisHost,
    pub(crate) documents: FxHashMap<FileId, DocumentMeta>,
    pub(crate) retained_diagnostics: FxHashMap<FileId, RetainedDiagnostics>,
    pub(crate) semantic_tokens_cache: TokenCache,
    /// `lilyforge/buildStatus`: the most recently reported [`lilybuild::TargetStatus`] per
    /// document, pushed in by [`LanguageServer::record_build_status`].
    pub(crate) build_status: FxHashMap<FileId, lilybuild::TargetStatus>,
    /// `lilyforge/pointAndClick`: see [`crate::extensions::point_and_click`]'s own documentation
    /// for why this exists and why it is behind a `Mutex`.
    pub(crate) point_and_click_state: SourceMapCache,
}

/// Per-open-document bookkeeping for version tracking and debounce logging.
#[derive(Debug)]
pub(crate) struct DocumentMeta {
    pub(crate) version: i32,
    /// Bumped on every `did_change` since the last time a diagnostics computation was published
    /// for this file (see [`LanguageServer::diagnostics`]); logged at `debug` when it collapses
    /// more than one edit into the computation that follows, evidence that the debounce is doing
    /// its job even though the actual delay is `apps/lilyls-server`'s transport's to enforce (see
    /// [`ServerConfig::debounce`]).
    pub(crate) edits_since_publish: u32,
}

/// Lifecycle phase, carrying exactly the facts that exist only once `initialize` has run —
/// `docs/POSITION-ENCODING.md` §4.2: the negotiated encoding has no default and is never
/// re-derived once set.
#[derive(Debug)]
pub(crate) enum Lifecycle {
    Uninitialized,
    Running { position_encoding: PositionEncoding },
    ShuttingDown { position_encoding: PositionEncoding },
}

/// The initial configuration layer `LanguageServer::new` is constructed with.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    /// How long `apps/lilyls-server`'s transport should wait after the last `did_change` before
    /// calling [`LanguageServer::diagnostics`] — `docs/ARCHITECTURE.md` §5.1 names debouncing as
    /// this crate's own responsibility, but a synchronous, executor-free library has no timer of
    /// its own to enforce one with. This field is the *policy value*; the *mechanism* (a timer
    /// collapsing a burst of edits into one publish) belongs to whatever asynchronous transport
    /// eventually calls these methods. `did_change` itself always applies every edit immediately —
    /// `lilyparse`'s incremental reparse is cheap — so nothing here is ever stale; only *when to
    /// publish* is debounced.
    pub debounce: Duration,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            debounce: Duration::from_millis(25),
        }
    }
}

/// Lifecycle misuse, and nothing else: every per-document query returns `Option`, not `Result` —
/// see each method's own doc comment.
#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    /// A request arrived before `initialize`.
    #[error("`initialize` must be the first request a client sends")]
    NotInitialized,
    /// `initialize` was called twice for one session.
    #[error("`initialize` was already called for this session")]
    AlreadyInitialized,
    /// A URI could not be interpreted as a filesystem path this server can track.
    #[error("not a usable document URI: {0}")]
    InvalidUri(String),
}

impl LanguageServer {
    /// A server with no session yet: `initialize` has not run, so there is no negotiated
    /// position encoding and no workspace has been opened.
    #[must_use]
    pub fn new(vfs: Vfs, config: ServerConfig) -> Self {
        Self {
            config,
            lifecycle: Lifecycle::Uninitialized,
            workspace: lilyproject::model::Workspace::new(vfs),
            host: new_analysis_host(),
            documents: FxHashMap::default(),
            retained_diagnostics: FxHashMap::default(),
            semantic_tokens_cache: TokenCache::default(),
            build_status: FxHashMap::default(),
            point_and_click_state: SourceMapCache::default(),
        }
    }

    pub(crate) fn position_encoding(&self) -> Option<PositionEncoding> {
        match self.lifecycle {
            Lifecycle::Running { position_encoding }
            | Lifecycle::ShuttingDown { position_encoding } => Some(position_encoding),
            Lifecycle::Uninitialized => None,
        }
    }

    /// Negotiates capabilities and the position encoding (per `docs/POSITION-ENCODING.md` §4.2 and
    /// the LSP 3.17 specification), and opens every workspace folder the client named as a real,
    /// content-scanned `lilyproject::model::Project` — the wiring of `AnalysisHost` to a resolved
    /// `IncludeGraph`.
    ///
    /// # Errors
    ///
    /// [`ServerError::AlreadyInitialized`] if this session has already been initialized.
    // `params` is taken by value, matching
    // the natural LSP dispatch idiom — a transport deserialises a request once and hands the
    // resulting value to its handler, which has no further use for it afterwards, so the caller
    // never wants it back. This method itself only borrows fields, hence the lint.
    #[allow(clippy::needless_pass_by_value)]
    pub fn initialize(
        &mut self,
        params: lsp_types::InitializeParams,
    ) -> Result<lsp_types::InitializeResult, ServerError> {
        if !matches!(self.lifecycle, Lifecycle::Uninitialized) {
            return Err(ServerError::AlreadyInitialized);
        }

        let position_encoding = negotiate::negotiate_position_encoding(&params);
        self.lifecycle = Lifecycle::Running { position_encoding };

        for root in workspace_folder_roots(&params) {
            if let Ok(path) = negotiate::uri_to_vfs_path(&root) {
                crate::analysis::open_project_root(self, &path);
            }
        }

        Ok(lsp_types::InitializeResult {
            capabilities: server_capabilities(position_encoding),
            server_info: Some(lsp_types::ServerInfo {
                name: "lilyls".to_owned(),
                version: Some(env!("CARGO_PKG_VERSION").to_owned()),
            }),
        })
    }

    /// Acknowledges that the client has received [`initialize`](Self::initialize)'s result and
    /// may now send further requests. Nothing here depends on it — this crate has no registration
    /// dance that must wait for it — but the method exists so a fake-client test sequence can
    /// mirror the real LSP handshake exactly.
    pub fn initialized(&mut self) {}

    /// Releases every in-memory resource this session holds: open documents, the workspace (and
    /// with it every `Project`'s in-memory state), the analysis host's tracked files, retained
    /// build diagnostics, and the semantic-token delta cache. `exit` (never sent in this crate's
    /// tests, since it is a transport-level notification with no library-level effect beyond what
    /// `shutdown` already did) has nothing left to release afterwards.
    pub fn shutdown(&mut self) {
        if let Some(position_encoding) = self.position_encoding() {
            self.lifecycle = Lifecycle::ShuttingDown { position_encoding };
        }
        self.documents.clear();
        self.retained_diagnostics.clear();
        // `get_mut`, not `lock`: `shutdown` already holds `&mut self`, so no other thread can be
        // holding this `Mutex` at the same time, and `get_mut` proves that statically rather than
        // paying for (or having to poison-tolerate) a runtime lock.
        self.semantic_tokens_cache
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        self.build_status.clear();
        self.point_and_click_state
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        self.workspace = lilyproject::model::Workspace::new(Vfs::in_memory().0);
        self.host = new_analysis_host();
    }
}

#[allow(deprecated)] // `root_uri` is deprecated by the protocol but still a valid fallback source.
fn workspace_folder_roots(params: &lsp_types::InitializeParams) -> Vec<lsp_types::Uri> {
    if let Some(folders) = &params.workspace_folders {
        return folders.iter().map(|folder| folder.uri.clone()).collect();
    }
    params.root_uri.iter().cloned().collect()
}

/// The `BuiltinDb` used by diagnostics, completion and hover: the newest LilyPond release this
/// crate embeds data for. `BuiltinDb::for_version` never returns `None` for a version within (or
/// newest-not-newer than) the embedded set, and this constant names a version the crate actually
/// embeds (one of `lilyparse`'s embedded releases), so the `expect` below documents an invariant
/// rather than papering over a real failure mode.
#[allow(clippy::expect_used)] // see this function's own doc comment: not a reachable failure mode.
pub(crate) fn builtin_db() -> &'static lilyparse::builtins::BuiltinDb {
    const NEWEST: lilyparse::builtins::BuiltinDbVersion =
        lilyparse::builtins::BuiltinDbVersion::new(2, 26, 0);
    lilyparse::builtins::BuiltinDb::for_version(NEWEST)
        .expect("BuiltinDb embeds at least the newest LilyPond release it was built against")
}

/// The embedded builtin database appropriate for one document's declared `\\version`.
///
/// A missing or malformed directive uses [`builtin_db`], the same newest-known fallback used by
/// the diagnostic that asks the author to add/fix the declaration. `BuiltinDb::for_version`
/// records its own approximation policy for releases between or outside the embedded set; every
/// contextual result labels the database version it actually used rather than claiming an exact
/// match the data cannot prove.
pub(crate) fn builtin_db_for_text(text: &Text) -> &'static lilyparse::builtins::BuiltinDb {
    let newest = builtin_db();
    let parse = lilyparse::parser::parse_with_builtins(text, Some(newest));
    lilyparse::directives::scan_directives(&parse)
        .version
        .as_ref()
        .and_then(|directive| {
            lilyparse::builtins::BuiltinDbVersion::parse(directive.version.as_str())
        })
        .and_then(lilyparse::builtins::BuiltinDb::for_version)
        .unwrap_or(newest)
}

/// A fresh [`AnalysisHost`], seeded with [`builtin_db`]'s version so every parse it produces
/// resolves markup-command arity for real (`AnalysisHost::set_builtin_db_version`, the fix for the
/// gap `crate::siginfo`'s own module documentation found and worked around: without this,
/// `AnalysisHost`/`Snapshot` had no seam for a `BuiltinDb` at all, so every markup command parsed
/// with zero arguments attached to its CST node, in every query this crate answers — hover,
/// completion, navigation, semantic tokens, and `signature_help` — not only in the separate,
/// already-`BuiltinDb`-aware pipeline `crate::diagnostics` uses via
/// `lilyparse::diagnostics::analyze_file`). One version for the whole session, not resolved per
/// file's own `\version` — see `AnalysisHost::set_builtin_db_version`'s own documentation for why.
fn new_analysis_host() -> AnalysisHost {
    let mut host = AnalysisHost::new();
    host.set_builtin_db_version(builtin_db().version());
    host
}

fn server_capabilities(position_encoding: PositionEncoding) -> lsp_types::ServerCapabilities {
    lsp_types::ServerCapabilities {
        position_encoding: Some(negotiate::to_lsp_kind(position_encoding)),
        text_document_sync: Some(lsp_types::TextDocumentSyncCapability::Kind(
            lsp_types::TextDocumentSyncKind::INCREMENTAL,
        )),
        completion_provider: Some(lsp_types::CompletionOptions {
            trigger_characters: Some(vec!["\\".to_owned(), ".".to_owned()]),
            ..Default::default()
        }),
        hover_provider: Some(lsp_types::HoverProviderCapability::Simple(true)),
        definition_provider: Some(lsp_types::OneOf::Left(true)),
        references_provider: Some(lsp_types::OneOf::Left(true)),
        document_symbol_provider: Some(lsp_types::OneOf::Left(true)),
        workspace_symbol_provider: Some(lsp_types::OneOf::Left(true)),
        semantic_tokens_provider: Some(
            lsp_types::SemanticTokensOptions {
                legend: crate::semtok::legend(),
                full: Some(lsp_types::SemanticTokensFullOptions::Delta { delta: Some(true) }),
                range: Some(false),
                ..Default::default()
            }
            .into(),
        ),
        document_formatting_provider: Some(lsp_types::OneOf::Left(true)),
        document_range_formatting_provider: Some(lsp_types::OneOf::Left(true)),
        document_on_type_formatting_provider: Some({
            let (first, more) = crate::format::ON_TYPE_FORMATTING_TRIGGERS;
            lsp_types::DocumentOnTypeFormattingOptions {
                first_trigger_character: first.to_owned(),
                more_trigger_character: Some(more.iter().map(|s| (*s).to_owned()).collect()),
            }
        }),
        code_action_provider: Some(lsp_types::CodeActionProviderCapability::Options(
            lsp_types::CodeActionOptions {
                code_action_kinds: Some(vec![
                    lsp_types::CodeActionKind::QUICKFIX,
                    lsp_types::CodeActionKind::REFACTOR_EXTRACT,
                    lsp_types::CodeActionKind::REFACTOR_INLINE,
                    lsp_types::CodeActionKind::REFACTOR_REWRITE,
                    lsp_types::CodeActionKind::new("source.fixAll.convertLy"),
                ]),
                work_done_progress_options: lsp_types::WorkDoneProgressOptions::default(),
                resolve_provider: Some(false),
            },
        )),
        rename_provider: Some(lsp_types::OneOf::Right(lsp_types::RenameOptions {
            prepare_provider: Some(true),
            work_done_progress_options: lsp_types::WorkDoneProgressOptions::default(),
        })),
        folding_range_provider: Some(lsp_types::FoldingRangeProviderCapability::Simple(true)),
        selection_range_provider: Some(lsp_types::SelectionRangeProviderCapability::Simple(true)),
        document_link_provider: Some(lsp_types::DocumentLinkOptions {
            resolve_provider: Some(false),
            work_done_progress_options: lsp_types::WorkDoneProgressOptions::default(),
        }),
        inlay_hint_provider: Some(lsp_types::OneOf::Left(true)),
        signature_help_provider: Some(lsp_types::SignatureHelpOptions {
            trigger_characters: Some(vec!["\\".to_owned(), " ".to_owned()]),
            retrigger_characters: None,
            work_done_progress_options: lsp_types::WorkDoneProgressOptions::default(),
        }),
        execute_command_provider: Some(lsp_types::ExecuteCommandOptions {
            commands: vec![crate::actions::CONVERT_LY_COMMAND.to_owned()],
            work_done_progress_options: lsp_types::WorkDoneProgressOptions::default(),
        }),
        ..Default::default()
    }
}
