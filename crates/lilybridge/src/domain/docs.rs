// SPDX-License-Identifier: MIT OR Apache-2.0

//! `docs/*` — the installed LilyPond manuals and LilyForge's own, askable.
//!
//! # What is opened, and when
//!
//! Building the index reads about a thousand files and costs a second, so it happens once per
//! session and is then held in this session's shell state. The held value is keyed by the things
//! that decide *which* manuals these are — the configured root, the active toolchain's binary and
//! the root the reader chose with `docs/select-root` — so changing any of them opens the new tree
//! on the next request and nothing has to be restarted. That is what makes
//! `documentation.root`'s `AppliesWhen::Immediate` an honest claim rather than an aspiration.
//!
//! `lilytool` does the caching *below* that: a session that opens a tree another session already
//! indexed restores it in milliseconds rather than rebuilding it.
//!
//! # Two corpora, labelled apart
//!
//! LilyForge's own manual is embedded in the binary and is always present; LilyPond's are found on
//! disk and usually are not. Every hit carries its `corpus`, a search with no manual named answers
//! from both with LilyPond's manuals ranked first at equal strength, and naming a manual confines it
//! to that one — so the two are never blended into one list that a reader cannot tell apart.
//!
//! # What it refuses to guess
//!
//! Most installations ship no manuals, so "there is no documentation" is an ordinary answer, and
//! it arrives with the paths that were looked at and the advice `lilytool` owns — not as an error,
//! and not as an empty result that looks like "nothing matched your query". A reference from a
//! manual to the Internals Reference becomes a catalogue entry only where the catalogue holds that
//! exact name.

use std::sync::Arc;

use lilycore::cancel::CancellationToken;
use lilycore::vfs::{OsFileSystem, VfsPath};
use lilyparse::builtins::{BuiltinDb, BuiltinDbVersion};
use lilytool::docs::index::{contents_page, DocQuery, DocumentationIndex};
use lilytool::docs::manual::{LilyForgeManual, MANUAL};
use lilytool::{
    DocEntry, DocHit, DocumentationCache, DocumentationDiscovery, MatchKind, INDEXED_MANUALS,
    MISSING_DOCUMENTATION_ADVICE,
};
use serde_json::Value;

use crate::dispatch::{Dispatcher, HandlerResult};
use crate::dto::docs::{
    DocsCorpusDto, DocsHitDto, DocsManualDto, DocsRefusalDto, DocsRootDto, DocsSearchParamsDto,
    DocsSearchResultDto, DocsSectionDto, DocsSectionParamsDto, DocsSectionResultDto,
    DocsSelectRootParamsDto, DocsStatusResultDto, DocsSymbolParamsDto,
};
use crate::envelope::BridgeError;
use crate::handlers::{
    ensure_toolchain_registry, resolve_workbench, to_value, workspace_config_path, ShellState,
};

/// How much of a section's text a hit carries.
///
/// Enough to see why a section matched in a result list, short enough that a hundred hits are not
/// a megabyte of IPC.
const SNIPPET_CHARACTERS: usize = 240;

/// What this session has open, and what it was opened for.
#[derive(Debug)]
pub(crate) struct OpenDocumentation {
    /// The configured root at the time it was opened, so a change to the setting reopens.
    pub(crate) configured_root: Option<String>,
    /// The toolchain it was opened beside, for the same reason.
    pub(crate) toolchain_binary: Option<VfsPath>,
    /// The root the reader preferred when it was opened, for the same reason.
    pub(crate) preferred_root: Option<String>,
    /// The release of that toolchain, for the version comparison.
    pub(crate) toolchain_version: Option<lilytool::LilyPondVersion>,
    /// What was found.
    pub(crate) opened: lilytool::OpenedDocumentation,
}

/// Register every `docs/*` method.
pub fn register_docs_handlers(dispatcher: &mut Dispatcher, state: &Arc<ShellState>) {
    macro_rules! route {
        ($method:literal, $handler:path) => {{
            let state = Arc::clone(state);
            dispatcher.register($method, move |params, token| {
                let state = Arc::clone(&state);
                async move { $handler(state, params, token).await }
            });
        }};
    }

    route!("docs/status", handle_status);
    route!("docs/search", handle_search);
    route!("docs/symbol", handle_symbol);
    route!("docs/section", handle_section);
    route!("docs/select-root", handle_select_root);
}

/// Parse a request's parameters, treating `null` as the defaults.
fn params_or_default<T: serde::de::DeserializeOwned + Default>(
    params: Value,
) -> Result<T, BridgeError> {
    if params.is_null() {
        return Ok(T::default());
    }
    serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))
}

/// `docs/status`: which manuals are installed, for which release, and where.
async fn handle_status(
    state: Arc<ShellState>,
    _params: Value,
    token: CancellationToken,
) -> HandlerResult {
    ensure_documentation(&state, token).await?;
    to_value(&status(&state).await?)
}

/// `docs/select-root`: open one of the HTML roots discovery found, or return to the best one.
///
/// Answers with the status that results, so the reader sees which root is actually open — which is
/// not the one asked for when that one is no longer found.
async fn handle_select_root(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> HandlerResult {
    let params: DocsSelectRootParamsDto = params_or_default(params)?;
    state.cache.lock().await.documentation_preference = params.path;
    ensure_documentation(&state, token).await?;
    to_value(&status(&state).await?)
}

/// The status of what is open now.
async fn status(state: &Arc<ShellState>) -> Result<DocsStatusResultDto, BridgeError> {
    let cache = state.cache.lock().await;
    let open = cache
        .documentation
        .as_ref()
        .ok_or_else(|| BridgeError::internal("the documentation state was not opened"))?;

    let index = open.opened.index.as_ref();
    let root = open
        .opened
        .root
        .as_ref()
        .filter(|root| root.format() == lilytool::DocumentationFormat::Html);
    let mut manuals: Vec<DocsManualDto> = root
        .map(|root| {
            INDEXED_MANUALS
                .iter()
                .filter_map(|manual| {
                    contents_page(&OsFileSystem, root, manual).map(|page| DocsManualDto {
                        name: (*manual).to_owned(),
                        corpus: DocsCorpusDto::Lilypond,
                        contents_page: Some(page),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    manuals.push(DocsManualDto {
        name: MANUAL.to_owned(),
        corpus: DocsCorpusDto::Lilyforge,
        contents_page: Some(lilytool::docs::manual::CONTENTS_PAGE.to_owned()),
    });

    Ok(DocsStatusResultDto {
        toolchain_version: open.toolchain_version.map(|version| version.to_string()),
        roots: open
            .opened
            .report
            .roots
            .iter()
            .map(|root| DocsRootDto::of(root, open.toolchain_version))
            .collect(),
        indexed: index.is_some(),
        from_cache: open.opened.from_cache,
        entries: index.map_or(0, |index| index.entries().len()),
        terms: index.map_or(0, DocumentationIndex::symbol_count),
        refused: open
            .opened
            .report
            .rejected
            .iter()
            .map(DocsRefusalDto::from)
            .collect(),
        advice: open
            .opened
            .report
            .roots
            .is_empty()
            .then(|| MISSING_DOCUMENTATION_ADVICE.to_owned()),
        open_root: root.map(|root| root.path().to_string()),
        manuals,
    })
}

/// `docs/search`: ranked search over index terms, titles and text, in both corpora.
async fn handle_search(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> HandlerResult {
    let params: DocsSearchParamsDto = params_or_default(params)?;

    ensure_documentation(&state, token).await?;
    let cache = state.cache.lock().await;
    let open = cache
        .documentation
        .as_ref()
        .ok_or_else(|| BridgeError::internal("the documentation state was not opened"))?;
    let index = open.opened.index.as_ref();
    let manual = LilyForgeManual::get();

    // Which corpora this query may touch: the one `corpus` names, else the one a named manual is
    // in, else — for a page with no corpus named — LilyPond's, whose pages are what a page usually
    // is; and with none of those, both.
    let confined = params
        .corpus
        .or(match (params.manual.as_deref(), &params.page) {
            (Some(MANUAL), _) => Some(DocsCorpusDto::Lilyforge),
            (Some(_), _) | (None, Some(_)) => Some(DocsCorpusDto::Lilypond),
            (None, None) => None,
        });
    let lilypond_manual = params.manual.clone().filter(|name| name != MANUAL);
    let query = |manual: Option<String>| DocQuery {
        text: params.text.clone(),
        manual,
        page: params.page.clone(),
        limit: None,
    };

    // Searched unbounded and truncated here, so `total` is the honest number of matches rather
    // than `min(matches, limit)` — the same reasoning `catalog/search` records.
    let mut ranked: Vec<(MatchKind, DocsCorpusDto, usize, DocsHitDto)> = Vec::new();
    if confined != Some(DocsCorpusDto::Lilyforge) {
        if let Some(index) = index {
            for hit in index.search(&query(lilypond_manual)) {
                if let Some(dto) = project_hit(
                    index.entry(hit.entry),
                    &hit,
                    DocsCorpusDto::Lilypond,
                    &params.text,
                ) {
                    ranked.push((hit.kind, DocsCorpusDto::Lilypond, hit.entry, dto));
                }
            }
        }
    }
    if confined != Some(DocsCorpusDto::Lilypond) {
        for hit in manual.search(&query(params.manual.clone())) {
            if let Some(dto) = project_hit(
                manual.entry(hit.entry),
                &hit,
                DocsCorpusDto::Lilyforge,
                &params.text,
            ) {
                ranked.push((hit.kind, DocsCorpusDto::Lilyforge, hit.entry, dto));
            }
        }
    }
    // Strength first; at equal strength LilyPond's manuals before LilyForge's, since a LilyPond
    // question is what a documentation search in a LilyPond IDE is most often; then document order.
    ranked.sort_by_key(|(kind, corpus, position, _)| (*kind, corpus_order(*corpus), *position));
    let total = ranked.len();

    to_value(&DocsSearchResultDto {
        documentation_version: index
            .and_then(DocumentationIndex::version)
            .map(|version| version.to_string()),
        total,
        hits: ranked
            .into_iter()
            .take(params.limit.unwrap_or(usize::MAX))
            .map(|(_, _, _, hit)| hit)
            .collect(),
        indexed: index.is_some(),
    })
}

/// The order corpora rank in at equal match strength.
const fn corpus_order(corpus: DocsCorpusDto) -> u8 {
    match corpus {
        DocsCorpusDto::Lilypond => 0,
        DocsCorpusDto::Lilyforge => 1,
    }
}

/// `docs/symbol`: where a command or index term is documented.
///
/// LilyPond's manuals only: the index terms it resolves through are ones the manuals' authors
/// wrote, and LilyForge's manual writes none.
async fn handle_symbol(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> HandlerResult {
    let params: DocsSymbolParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;

    ensure_documentation(&state, token).await?;
    let cache = state.cache.lock().await;
    let open = cache
        .documentation
        .as_ref()
        .ok_or_else(|| BridgeError::internal("the documentation state was not opened"))?;

    let Some(index) = open.opened.index.as_ref() else {
        return to_value(&DocsSearchResultDto::default());
    };

    let hits = index.resolve_symbol(&params.symbol);
    to_value(&DocsSearchResultDto {
        documentation_version: index.version().map(|version| version.to_string()),
        total: hits.len(),
        hits: hits
            .iter()
            .filter_map(|hit| {
                project_hit(
                    index.entry(hit.entry),
                    hit,
                    DocsCorpusDto::Lilypond,
                    &params.symbol,
                )
            })
            .collect(),
        indexed: true,
    })
}

/// `docs/section`: one section, its examples and its references resolved against the catalogue.
async fn handle_section(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> HandlerResult {
    let params: DocsSectionParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;

    if params.corpus == DocsCorpusDto::Lilyforge {
        let manual = LilyForgeManual::get();
        let section = manual
            .locate(&params.page, &params.anchor)
            .and_then(|position| manual.entry(position))
            .map(|entry| DocsSectionDto::of(entry, DocsCorpusDto::Lilyforge, None));
        return to_value(&DocsSectionResultDto {
            section,
            ..DocsSectionResultDto::default()
        });
    }

    ensure_documentation(&state, token.clone()).await?;
    let (entry, documentation_version) = {
        let cache = state.cache.lock().await;
        let index = cache
            .documentation
            .as_ref()
            .and_then(|open| open.opened.index.as_ref());
        (
            index
                .and_then(|index| index.locate(&params.page, &params.anchor))
                .and_then(|position| index.and_then(|index| index.entry(position)))
                .cloned(),
            index.and_then(DocumentationIndex::version),
        )
    };
    let Some(entry) = entry else {
        return to_value(&DocsSectionResultDto {
            documentation_version: documentation_version.map(|version| version.to_string()),
            ..DocsSectionResultDto::default()
        });
    };

    // The catalogue for the release the manual describes, since that is the release its
    // references name; the active toolchain's when the tree states none.
    let wanted = match documentation_version {
        Some(version) => BuiltinDbVersion::new(version.major, version.minor, version.patch),
        None => crate::domain::catalog::active_version(&state, token).await,
    };
    let db = BuiltinDb::for_version(wanted);

    to_value(&DocsSectionResultDto {
        section: Some(DocsSectionDto::of(&entry, DocsCorpusDto::Lilypond, db)),
        documentation_version: documentation_version.map(|version| version.to_string()),
        catalog_version: db.map(|db| db.version().to_string()),
        catalog_exact_version: db.is_some_and(|db| db.version() == wanted),
    })
}

/// One ranked hit as a wire row.
fn project_hit(
    entry: Option<&DocEntry>,
    hit: &DocHit,
    corpus: DocsCorpusDto,
    needle: &str,
) -> Option<DocsHitDto> {
    entry.map(|entry| DocsHitDto {
        corpus,
        manual: entry.manual.clone(),
        title: entry.title.clone(),
        page: entry.page.clone(),
        anchor: entry.anchor.clone(),
        matched: hit.kind.into(),
        term: hit.term.clone(),
        snippet: entry.snippet(needle, SNIPPET_CHARACTERS),
    })
}

/// Open this session's documentation if it is not open, or if what it was opened for has changed.
///
/// **Blocks** on a blocking task when it has to build: about a second for the real manuals, and a
/// few milliseconds when `lilytool`'s own cache still describes the tree.
async fn ensure_documentation(
    state: &Arc<ShellState>,
    token: CancellationToken,
) -> Result<(), BridgeError> {
    let workspace_config = workspace_config_path(state).await;
    let configured_root = resolve_workbench(&state.dirs.config_dir, workspace_config.as_ref())
        .ok()
        .and_then(|resolution| {
            resolution
                .get("documentation.root", |config| {
                    config.documentation.root.clone()
                })
                .value
        });

    ensure_toolchain_registry(state, token.clone()).await?;
    let (toolchain, preferred_root) = {
        let cache = state.cache.lock().await;
        (
            cache
                .toolchains
                .as_ref()
                .and_then(lilytool::ToolchainRegistry::default)
                .cloned(),
            cache.documentation_preference.clone(),
        )
    };

    let toolchain_binary = toolchain
        .as_ref()
        .map(|toolchain| toolchain.binary().clone());
    let toolchain_version = toolchain.as_ref().map(lilytool::Toolchain::version);
    {
        let cache = state.cache.lock().await;
        if let Some(open) = cache.documentation.as_ref() {
            if open.configured_root == configured_root
                && open.toolchain_binary == toolchain_binary
                && open.preferred_root == preferred_root
            {
                return Ok(());
            }
        }
    }

    let cache_dir = state.runtime_cache_dir.clone();
    let root_for_discovery = configured_root.clone();
    let preferred = preferred_root
        .as_deref()
        .and_then(|path| VfsPath::new(path).ok());
    let opened = tokio::task::spawn_blocking(move || {
        let mut discovery = DocumentationDiscovery::new();
        if let Some(root) = root_for_discovery
            .as_deref()
            .and_then(|root| VfsPath::new(root).ok())
        {
            discovery = discovery.with_configured_root(root);
        }
        let index_cache = DocumentationCache::under(&cache_dir).ok();
        discovery.open_preferring(
            toolchain.as_ref(),
            preferred.as_ref(),
            index_cache.as_ref(),
            &token,
        )
    })
    .await
    .map_err(|error| BridgeError::internal(format!("documentation indexing panicked: {error}")))?;

    // A tree that cannot be indexed — a cancelled build, an unreadable root — degrades to "no
    // documentation" rather than to a failed request: the panel can say so, and the next request
    // tries again.
    let opened = opened.unwrap_or_else(|error| {
        tracing::warn!(%error, "the documentation index could not be opened");
        lilytool::OpenedDocumentation {
            report: lilytool::DocumentationReport::default(),
            root: None,
            index: None,
            from_cache: false,
        }
    });

    // The protocol handler resolves every page, image and stylesheet inside this root, and reads
    // it from a blocking thread with no async context — hence a slot of its own rather than a
    // second reader of `cache`.
    state.set_documentation_root(
        opened
            .root
            .as_ref()
            .filter(|root| root.format() == lilytool::DocumentationFormat::Html)
            .map(|root| root.path().clone()),
    );

    let mut cache = state.cache.lock().await;
    cache.documentation = Some(OpenDocumentation {
        configured_root,
        toolchain_binary,
        preferred_root,
        toolchain_version,
        opened,
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code; the allowance is an
    // inner attribute on the `#[cfg(test)]` module and nowhere wider.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use crate::bus::EventBus;
    use crate::envelope::Request;
    use crate::handlers::{register_shell_handlers, ShellDirs};

    use super::*;
    use crate::dto::docs::DocsCatalogTargetDto;

    /// A shell over a temporary configuration, data and cache directory.
    fn temp_shell() -> (tempfile::TempDir, ShellDirs) {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let root = VfsPath::new(dir.path().to_str().expect("a UTF-8 temporary path"))
            .expect("an absolute path");
        let dirs = ShellDirs {
            config_dir: root.join("config").expect("config path"),
            data_dir: root.join("data").expect("data path"),
            cache_dir: root.join("cache").expect("cache path"),
        };
        (dir, dirs)
    }

    /// A tiny documentation tree, and a user configuration naming it.
    fn documentation_at(dir: &tempfile::TempDir, dirs: &ShellDirs) -> String {
        let prefix = dir.path().join("docs-prefix");
        let html = prefix.join("share/doc/lilypond/html");
        std::fs::create_dir_all(html.join("Documentation/notation")).expect("a manual directory");
        std::fs::write(html.join("VERSION"), "2.26.0\n").expect("a VERSION file");
        std::fs::write(
            html.join("Documentation/notation/writing-pitches.html"),
            r#"<html><head><title>1.1 Writing pitches (LilyPond Notation Reference)</title></head>
<body lang="en" class="notation">
<div class="section" id="writing-pitches">
<h3 class="section">1.1 Writing pitches</h3>
<span id="index-_005cfixed"></span>
<p>This section discusses how to input pitches in absolute and relative mode.</p>
<pre class="verbatim">{
  c'4
}
</pre>
<p>Internals Reference: <a href="../internals/notehead.html">NoteHead</a>,
<a href="../internals/note_005fheads_005fengraver.html">Note_heads_engraver</a>.</p>
</div></body></html>"#,
        )
        .expect("a page");
        std::fs::write(
            html.join("Documentation/notation/notation_toc.html"),
            "<title>Table of Contents (LilyPond Notation Reference)</title>",
        )
        .expect("a contents page");

        let root = prefix.to_str().expect("a UTF-8 path").to_owned();
        std::fs::create_dir_all(dirs.config_dir.as_std_path()).expect("the config directory");
        std::fs::write(
            dirs.config_dir
                .join("config.toml")
                .expect("a config path")
                .as_std_path(),
            format!("[documentation]\nroot = {root:?}\n"),
        )
        .expect("a user configuration");
        root
    }

    #[tokio::test]
    async fn status_reports_the_configured_tree_and_what_it_documents() {
        let (dir, dirs) = temp_shell();
        let root = documentation_at(&dir, &dirs);
        let state = Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64))));
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(&mut dispatcher, &state);
        register_docs_handlers(&mut dispatcher, &state);

        let response = dispatcher
            .dispatch(Request::new("docs/status", Value::Null))
            .await;
        let dto: DocsStatusResultDto =
            serde_json::from_value(response.outcome.into_std().expect("not an error"))
                .expect("a status document");

        assert!(dto.indexed, "the configured tree is an HTML one: {dto:?}");
        assert_eq!(dto.entries, 1);
        assert_eq!(dto.terms, 1);
        // Against the path's **normal form**, not against what the operating system handed the
        // test: `VfsPath::new` replaces `\` with `/`, so on Windows the DTO reports
        // `C:/Users/…/docs-prefix/…` while `TempDir::path` gives `C:\Users\…`. Comparing the two
        // directly is a mistake that once failed five project tests at once.
        let expected = VfsPath::new(&root).expect("the temporary root is absolute");
        assert!(
            dto.roots
                .iter()
                .any(|found| found.path.starts_with(expected.as_str())),
            "the configured root {expected} is reported: {:?}",
            dto.roots
        );
        assert_eq!(
            dto.roots[0].version.as_deref(),
            Some("2.26.0"),
            "read from the tree's own VERSION file"
        );
        assert!(
            dto.advice.is_none(),
            "advice is for the empty case, not for every answer"
        );
        assert!(
            dto.open_root
                .as_deref()
                .is_some_and(|open| open.starts_with(expected.as_str())),
            "the open root is the configured tree's HTML root: {:?}",
            dto.open_root
        );
        let manuals: Vec<_> = dto
            .manuals
            .iter()
            .map(|manual| (manual.name.as_str(), manual.contents_page.as_deref()))
            .collect();
        assert_eq!(
            manuals,
            vec![
                ("notation", Some("notation/notation_toc.html")),
                ("lilyforge", Some("index.html")),
            ],
            "a manual with a contents page on disk, and LilyForge's own, which is always there"
        );
    }

    /// A dispatcher over the tiny tree.
    fn dispatcher_with_documentation() -> (tempfile::TempDir, Dispatcher) {
        let (dir, dirs) = temp_shell();
        documentation_at(&dir, &dirs);
        let state = Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64))));
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(&mut dispatcher, &state);
        register_docs_handlers(&mut dispatcher, &state);
        (dir, dispatcher)
    }

    async fn ask<T: serde::de::DeserializeOwned>(
        dispatcher: &Dispatcher,
        method: &str,
        params: Value,
    ) -> T {
        let response = dispatcher.dispatch(Request::new(method, params)).await;
        serde_json::from_value(response.outcome.into_std().expect("not an error"))
            .expect("a well-formed answer")
    }

    #[tokio::test]
    async fn a_search_answers_from_both_corpora_labelled_apart_unless_a_manual_is_named() {
        let (_dir, dispatcher) = dispatcher_with_documentation();

        let both: DocsSearchResultDto = ask(
            &dispatcher,
            "docs/search",
            serde_json::json!({ "text": "relative" }),
        )
        .await;
        let corpora: Vec<_> = both.hits.iter().map(|hit| hit.corpus).collect();
        assert_eq!(
            corpora.first(),
            Some(&DocsCorpusDto::Lilypond),
            "at equal strength the LilyPond manual ranks first: {corpora:?}"
        );
        assert!(
            corpora.contains(&DocsCorpusDto::Lilyforge),
            "and LilyForge's manual, which discusses relative mode too, answers beside it: {corpora:?}"
        );
        assert!(both
            .hits
            .iter()
            .all(|hit| (hit.corpus == DocsCorpusDto::Lilyforge) == (hit.manual == "lilyforge")));

        let lilyforge: DocsSearchResultDto = ask(
            &dispatcher,
            "docs/search",
            serde_json::json!({ "text": "relative", "manual": "lilyforge" }),
        )
        .await;
        assert!(!lilyforge.hits.is_empty());
        assert!(lilyforge
            .hits
            .iter()
            .all(|hit| hit.corpus == DocsCorpusDto::Lilyforge));

        let on_page: DocsSearchResultDto = ask(
            &dispatcher,
            "docs/search",
            serde_json::json!({
                "text": "relative",
                "page": "notation/writing-pitches.html",
                "corpus": "lilypond"
            }),
        )
        .await;
        assert_eq!(on_page.total, 1, "in-page find is confined to that page");
    }

    #[tokio::test]
    async fn a_section_carries_its_examples_and_references_resolved_against_the_catalogue() {
        let (_dir, dispatcher) = dispatcher_with_documentation();

        let result: DocsSectionResultDto = ask(
            &dispatcher,
            "docs/section",
            serde_json::json!({
                "corpus": "lilypond",
                "page": "notation/writing-pitches.html",
                "anchor": "writing-pitches"
            }),
        )
        .await;
        let section = result.section.expect("the section");
        assert_eq!(section.examples, vec!["{\n  c'4\n}".to_owned()]);
        assert_eq!(section.references.len(), 2);
        assert_eq!(
            section.references[0].catalog,
            vec![DocsCatalogTargetDto {
                kind: "grob".to_owned(),
                name: "NoteHead".to_owned(),
            }],
            "a grob the catalogue holds becomes its entry"
        );
        assert!(
            section.references[1].catalog.is_empty(),
            "an engraver is not in the catalogue, and is not guessed into it"
        );
        assert_eq!(result.documentation_version.as_deref(), Some("2.26.0"));
        assert_eq!(result.catalog_version.as_deref(), Some("2.26.0"));
        assert!(result.catalog_exact_version);

        let missing: DocsSectionResultDto = ask(
            &dispatcher,
            "docs/section",
            serde_json::json!({ "corpus": "lilypond", "page": "internals/notehead.html" }),
        )
        .await;
        assert!(
            missing.section.is_none(),
            "an Internals Reference page is not an indexed section"
        );

        let manual: DocsSectionResultDto = ask(
            &dispatcher,
            "docs/section",
            serde_json::json!({ "corpus": "lilyforge", "page": "user-guide/snippets.html" }),
        )
        .await;
        let manual = manual.section.expect("a chapter of LilyForge's manual");
        assert_eq!(manual.corpus, DocsCorpusDto::Lilyforge);
        assert_eq!(manual.page, "user-guide/snippets.html");
    }

    #[tokio::test]
    async fn selecting_a_root_discovery_did_not_find_leaves_the_open_one_visible() {
        let (_dir, dispatcher) = dispatcher_with_documentation();
        let before: DocsStatusResultDto = ask(&dispatcher, "docs/status", Value::Null).await;

        let after: DocsStatusResultDto = ask(
            &dispatcher,
            "docs/select-root",
            serde_json::json!({ "path": "/nowhere/share/doc/lilypond/html" }),
        )
        .await;
        assert_eq!(
            after.open_root, before.open_root,
            "the root actually open is reported, not the one asked for"
        );

        let reset: DocsStatusResultDto = ask(
            &dispatcher,
            "docs/select-root",
            serde_json::json!({ "path": null }),
        )
        .await;
        assert_eq!(reset.open_root, before.open_root);
    }

    #[tokio::test]
    async fn search_and_symbol_answer_from_that_tree() {
        let (dir, dirs) = temp_shell();
        documentation_at(&dir, &dirs);
        let state = Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64))));
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(&mut dispatcher, &state);
        register_docs_handlers(&mut dispatcher, &state);

        let response = dispatcher
            .dispatch(Request::new(
                "docs/search",
                serde_json::json!({ "text": "relative", "manual": "notation" }),
            ))
            .await;
        let dto: DocsSearchResultDto =
            serde_json::from_value(response.outcome.into_std().expect("not an error"))
                .expect("a search document");
        assert_eq!(dto.total, 1);
        assert_eq!(dto.hits[0].page, "notation/writing-pitches.html");
        assert_eq!(dto.hits[0].corpus, DocsCorpusDto::Lilypond);
        assert_eq!(dto.hits[0].anchor, "writing-pitches");
        assert!(
            dto.hits[0].snippet.contains("relative mode"),
            "the excerpt says why: {:?}",
            dto.hits[0].snippet
        );

        let response = dispatcher
            .dispatch(Request::new(
                "docs/symbol",
                serde_json::json!({ "symbol": "\\fixed" }),
            ))
            .await;
        let dto: DocsSearchResultDto =
            serde_json::from_value(response.outcome.into_std().expect("not an error"))
                .expect("a symbol document");
        assert_eq!(dto.total, 1);
        assert_eq!(dto.hits[0].term.as_deref(), Some("\\fixed"));
    }

    #[tokio::test]
    async fn with_no_manuals_the_answer_carries_the_advice_rather_than_an_empty_list() {
        let (_dir, dirs) = temp_shell();
        // No `documentation.root`, and the machine's own installation ships none — which is the
        // ordinary case this must answer well rather than the exception.
        let state = Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64))));
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(&mut dispatcher, &state);
        register_docs_handlers(&mut dispatcher, &state);

        let response = dispatcher
            .dispatch(Request::new("docs/status", Value::Null))
            .await;
        let dto: DocsStatusResultDto =
            serde_json::from_value(response.outcome.into_std().expect("not an error"))
                .expect("a status document");

        if dto.roots.is_empty() {
            assert!(!dto.indexed);
            assert_eq!(dto.entries, 0);
            assert_eq!(
                dto.advice.as_deref(),
                Some(MISSING_DOCUMENTATION_ADVICE),
                "an empty answer says what to do, and says it in `lilytool`'s words so the CLI \
                 and the IDE cannot drift apart"
            );

            let response = dispatcher
                .dispatch(Request::new(
                    "docs/search",
                    serde_json::json!({ "text": "anything" }),
                ))
                .await;
            let search: DocsSearchResultDto =
                serde_json::from_value(response.outcome.into_std().expect("not an error"))
                    .expect("a search document");
            assert!(
                !search.indexed,
                "`indexed: false` is what distinguishes \"no manuals here\" from \"no manual says \
                 that\""
            );

            let manual: DocsSearchResultDto = ask(
                &dispatcher,
                "docs/search",
                serde_json::json!({ "text": "Quick Insert" }),
            )
            .await;
            assert!(
                manual
                    .hits
                    .iter()
                    .any(|hit| hit.corpus == DocsCorpusDto::Lilyforge),
                "LilyForge's own manual answers with no LilyPond documentation installed"
            );
            assert!(!manual.indexed);
        } else {
            // This machine has documentation installed beside its LilyPond. Then the assertion
            // that matters is the opposite one: an answer that found something must not carry
            // advice about finding nothing.
            assert!(dto.advice.is_none());
        }
    }
}
