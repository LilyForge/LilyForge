// SPDX-License-Identifier: GPL-3.0-or-later

//! `lilyforge docs` — the installed LilyPond manuals and LilyForge's own, headlessly.
//!
//! # Which documentation answers
//!
//! The manuals belonging to the LilyPond this machine would build with, found beside its data tree
//! or its binary — or the tree `--root` names. Every answer states the release the documentation
//! describes and whether that is the release of the toolchain, because documentation for another
//! version is the failure this command exists to make visible rather than to hide.
//!
//! **No LilyPond is executed.** The manuals are files; this reads them.
//!
//! `--manual lilyforge` answers from LilyForge's own manual instead, which is embedded in this
//! binary: no installation is looked for, and the answer is the same on every machine. A search that
//! names no manual stays with LilyPond's, so "this machine has no manuals" is still the answer a
//! script gets when that is the truth.
//!
//! # When there are none
//!
//! Most installations ship no documentation at all — the Homebrew LilyPond this project develops
//! against ships none. That is [`Exit::NotFound`] with the paths that were looked at and what to do
//! about it, not an error and not silence.

use anyhow::{Context as _, Result};
use clap::{Args, Subcommand};
use lilybridge::dto::docs::{DocsCorpusDto, DocsSectionDto, DocsSectionResultDto};
use lilycore::vfs::VfsPath;
use lilyparse::builtins::{BuiltinDb, BuiltinDbVersion};
use lilytool::docs::index::DocQuery;
use lilytool::docs::manual::{LilyForgeManual, MANUAL};
use lilytool::{
    DocEntry, DocHit, DocumentationCache, DocumentationDiscovery, DocumentationRoot, MatchKind,
    VersionMatch,
};

use crate::ctx::Context;
use crate::exit::Exit;
use crate::json::{
    DocsHitSummary, DocsRefusalSummary, DocsRootSummary, DocsSearchResponse, DocsStatusResponse,
};
use crate::output::Style;

/// How much of a section's text a search result shows.
const SNIPPET_CHARACTERS: usize = 160;

/// The `docs` group.
#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Report which documentation was found, for which release, and where.
    Status(RootArgs),
    /// Search the manuals' text, titles and index terms.
    Search(SearchArgs),
    /// Show where a LilyPond command or index term is documented.
    Show(ShowArgs),
    /// Show one section: its examples, and the catalogue entries its references name.
    Section(SectionArgs),
}

/// The argument every subcommand shares.
#[derive(Debug, Args)]
pub(crate) struct RootArgs {
    /// Use the documentation at this path instead of the installation's own.
    ///
    /// May be the HTML tree itself, the Info directory, or a prefix containing either — including
    /// the directory an official `lilypond-<version>-documentation.tar.xz` unpacks into.
    #[arg(long, value_name = "PATH")]
    pub(crate) root: Option<String>,
}

/// Arguments for `docs search`.
#[derive(Debug, Args)]
pub(crate) struct SearchArgs {
    /// What to look for, case-insensitively.
    #[arg(value_name = "TEXT")]
    pub(crate) text: String,
    /// Restrict to one manual: `notation`, `learning`, `usage`, … — or `lilyforge` for
    /// LilyForge's own manual, which needs no LilyPond installation.
    #[arg(long, value_name = "MANUAL")]
    pub(crate) manual: Option<String>,
    /// Show at most this many results.
    #[arg(long, value_name = "N", default_value_t = 20)]
    pub(crate) limit: usize,
    #[command(flatten)]
    pub(crate) root: RootArgs,
}

/// Arguments for `docs show`.
#[derive(Debug, Args)]
pub(crate) struct ShowArgs {
    /// The command or index term, exactly as the manuals index it: `\fixed`, `octave changing
    /// mark`.
    #[arg(value_name = "SYMBOL")]
    pub(crate) symbol: String,
    #[command(flatten)]
    pub(crate) root: RootArgs,
}

/// Arguments for `docs section`.
#[derive(Debug, Args)]
pub(crate) struct SectionArgs {
    /// The section, as a search result's `link` names it: `notation/writing-pitches.html#…`.
    #[arg(value_name = "LINK")]
    pub(crate) link: String,
    /// `lilyforge` when the link is into LilyForge's own manual.
    #[arg(long, value_name = "MANUAL")]
    pub(crate) manual: Option<String>,
    #[command(flatten)]
    pub(crate) root: RootArgs,
}

/// Run a `docs` subcommand.
///
/// # Errors
///
/// If no LilyPond can be discovered, or `--root` is not an absolute path. Documentation that is
/// simply absent is [`Exit::NotFound`], not an error.
pub(crate) fn run(context: &mut Context, command: &Command) -> Result<Exit> {
    match command {
        Command::Status(args) => status(context, args),
        Command::Search(args) => search(context, args),
        Command::Show(args) => show(context, args),
        Command::Section(args) => section(context, args),
    }
}

/// Everything a `docs` subcommand needs, opened once.
struct Opened {
    /// The release of the LilyPond the documentation was looked for beside, when there is one.
    toolchain_version: Option<String>,
    opened: lilytool::docs::OpenedDocumentation,
}

/// Discover the toolchain, then its documentation, restoring the index from the cache when it
/// still describes the tree.
fn open(context: &mut Context, args: &RootArgs) -> Result<Opened> {
    let configured = args
        .root
        .as_deref()
        .map(|text| {
            VfsPath::new(text).with_context(|| {
                format!("`{text}` is not an absolute path to a documentation root")
            })
        })
        .transpose()?;

    let cache_dir = context.dirs.cache_dir().clone();
    let token = context.token.clone();

    // A toolchain is *needed* only when the documentation has to be found beside one. A user who
    // has unpacked the manuals but not installed LilyPond is exactly the user who most needs to
    // read them, so `--root` answers without one — the same reasoning that keeps `catalog`
    // answering on a machine with no LilyPond.
    let toolchain = if configured.is_some() {
        context
            .registry()
            .ok()
            .and_then(|registry| registry.default().cloned())
    } else {
        Some(
            context
                .registry()?
                .default()
                .context(
                    "no LilyPond installation was found, so there is nowhere to look for its \
                     documentation; pass --root to name a documentation tree directly",
                )?
                .clone(),
        )
    };

    let mut discovery = DocumentationDiscovery::new();
    if let Some(configured) = configured {
        discovery = discovery.with_configured_root(configured);
    }
    let cache = DocumentationCache::under(&cache_dir).ok();
    let opened = discovery
        .open(toolchain.as_ref(), cache.as_ref(), &token)
        .context("the documentation index could not be built")?;

    Ok(Opened {
        toolchain_version: toolchain.map(|toolchain| toolchain.version().to_string()),
        opened,
    })
}

fn status(context: &mut Context, args: &RootArgs) -> Result<Exit> {
    let Opened {
        toolchain_version,
        opened,
    } = open(context, args)?;

    let response = DocsStatusResponse {
        toolchain_version: toolchain_version.clone(),
        roots: opened
            .report
            .roots
            .iter()
            .map(|root| summarise(root, toolchain_version.as_deref()))
            .collect(),
        indexed: opened.index.is_some(),
        from_cache: opened.from_cache,
        entries: opened
            .index
            .as_ref()
            .map_or(0, |index| index.entries().len()),
        terms: opened
            .index
            .as_ref()
            .map_or(0, lilytool::DocumentationIndex::symbol_count),
        refused: opened
            .report
            .rejected
            .iter()
            .map(|refusal| DocsRefusalSummary {
                path: refusal.path.to_string(),
                format: refusal.format.to_string(),
                source: refusal.source.to_string(),
                reason: refusal.problem.to_string(),
            })
            .collect(),
    };
    context.output.json(&response)?;

    if response.roots.is_empty() {
        context
            .output
            .line(describe_absence(toolchain_version.as_deref()));
        for refusal in &response.refused {
            context.output.line(format!(
                "  {} — {} ({})",
                refusal.path, refusal.reason, refusal.source
            ));
        }
        advise(context);
        return Ok(Exit::NotFound);
    }

    context.output.heading(&match &toolchain_version {
        Some(version) => format!("Documentation for LilyPond {version}"),
        None => "Documentation (no LilyPond installation was found)".to_owned(),
    });
    for root in &response.roots {
        context.output.line(format!(
            "  {:5}  {}",
            context.output.styled(Style::Dim, &root.format),
            root.path
        ));
        context.output.line(format!(
            "         {} — found via {}",
            root.version_match, root.source
        ));
    }
    if response.indexed {
        context.output.line(format!(
            "  {} sections, {} index terms, {}",
            response.entries,
            response.terms,
            if response.from_cache {
                "restored from cache"
            } else {
                "indexed now"
            }
        ));
    }
    Ok(Exit::Success)
}

fn search(context: &mut Context, args: &SearchArgs) -> Result<Exit> {
    let query = DocQuery {
        text: args.text.clone(),
        manual: args.manual.clone(),
        page: None,
        limit: Some(args.limit),
    };

    let response = if args.manual.as_deref() == Some(MANUAL) {
        let manual = LilyForgeManual::get();
        let hits = manual.search(&query);
        DocsSearchResponse {
            toolchain_version: None,
            documentation_version: None,
            total: hits.len(),
            hits: summarise_hits(&hits, |at| manual.entry(at), MANUAL, &args.text),
        }
    } else {
        let Opened {
            toolchain_version,
            opened,
        } = open(context, &args.root)?;
        let Some(index) = opened.index else {
            return Ok(missing(context, toolchain_version.as_deref()));
        };
        let hits = index.search(&query);
        DocsSearchResponse {
            toolchain_version,
            documentation_version: index.version().map(|version| version.to_string()),
            total: hits.len(),
            hits: summarise_hits(&hits, |at| index.entry(at), "lilypond", &args.text),
        }
    };
    context.output.json(&response)?;

    for hit in &response.hits {
        context.output.line(format!(
            "  {:14}  {}",
            context.output.styled(Style::Dim, &hit.manual),
            hit.title
        ));
        context
            .output
            .line(format!("                  {}", hit.link));
        context
            .output
            .line(format!("                  {}", hit.snippet));
    }
    if response.hits.is_empty() {
        context
            .output
            .line(format!("Nothing in the manuals matches `{}`.", args.text));
        return Ok(Exit::NotFound);
    }
    Ok(Exit::Success)
}

fn show(context: &mut Context, args: &ShowArgs) -> Result<Exit> {
    let Opened {
        toolchain_version,
        opened,
    } = open(context, &args.root)?;

    let Some(index) = opened.index else {
        return Ok(missing(context, toolchain_version.as_deref()));
    };

    let hits = index.resolve_symbol(&args.symbol);
    let response = DocsSearchResponse {
        toolchain_version,
        documentation_version: index.version().map(|version| version.to_string()),
        total: hits.len(),
        hits: summarise_hits(&hits, |at| index.entry(at), "lilypond", &args.symbol),
    };
    context.output.json(&response)?;

    for hit in &response.hits {
        context.output.line(format!(
            "  {:14}  {}",
            context.output.styled(Style::Dim, &hit.manual),
            hit.title
        ));
        context
            .output
            .line(format!("                  {}", hit.link));
    }
    if response.hits.is_empty() {
        context.output.line(format!(
            "`{}` is not indexed by these manuals.",
            args.symbol
        ));
        return Ok(Exit::NotFound);
    }
    Ok(Exit::Success)
}

fn section(context: &mut Context, args: &SectionArgs) -> Result<Exit> {
    let (page, anchor) = args
        .link
        .split_once('#')
        .unwrap_or((args.link.as_str(), ""));

    let result = if args.manual.as_deref() == Some(MANUAL) {
        let manual = LilyForgeManual::get();
        DocsSectionResultDto {
            section: manual
                .locate(page, anchor)
                .and_then(|at| manual.entry(at))
                .map(|entry| DocsSectionDto::of(entry, DocsCorpusDto::Lilyforge, None)),
            ..DocsSectionResultDto::default()
        }
    } else {
        let Opened {
            toolchain_version,
            opened,
        } = open(context, &args.root)?;
        let Some(index) = opened.index else {
            return Ok(missing(context, toolchain_version.as_deref()));
        };
        // The catalogue for the release the manual describes, since that is the release its
        // references name — the same choice `docs/section` makes, through the same projection.
        let wanted = index
            .version()
            .map(|version| BuiltinDbVersion::new(version.major, version.minor, version.patch));
        let db = wanted.and_then(BuiltinDb::for_version);
        DocsSectionResultDto {
            section: index
                .locate(page, anchor)
                .and_then(|at| index.entry(at))
                .map(|entry| DocsSectionDto::of(entry, DocsCorpusDto::Lilypond, db)),
            documentation_version: index.version().map(|version| version.to_string()),
            catalog_version: db.map(|db| db.version().to_string()),
            catalog_exact_version: db
                .zip(wanted)
                .is_some_and(|(db, wanted)| db.version() == wanted),
        }
    };
    context.output.json(&result)?;

    let Some(section) = &result.section else {
        context.output.line(format!(
            "`{}` is not a section these manuals index.",
            args.link
        ));
        return Ok(Exit::NotFound);
    };
    context.output.heading(&section.title);
    context
        .output
        .line(format!("  {}#{}", section.page, section.anchor));
    for (number, example) in section.examples.iter().enumerate() {
        context.output.line(
            context
                .output
                .styled(Style::Dim, &format!("  example {}", number + 1)),
        );
        for line in example.lines() {
            context.output.line(format!("    {line}"));
        }
    }
    for reference in &section.references {
        let kinds = reference
            .catalog
            .iter()
            .map(|target| target.kind.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        context.output.line(format!(
            "  {:28}  {}",
            reference.name,
            if kinds.is_empty() {
                "not in the catalogue".to_owned()
            } else {
                kinds
            }
        ));
    }
    Ok(Exit::Success)
}

/// Ranked hits as the JSON document lists them.
fn summarise_hits<'index>(
    hits: &[DocHit],
    entry: impl Fn(usize) -> Option<&'index DocEntry>,
    corpus: &str,
    needle: &str,
) -> Vec<DocsHitSummary> {
    hits.iter()
        .filter_map(|hit| {
            entry(hit.entry).map(|entry| DocsHitSummary {
                corpus: corpus.to_owned(),
                manual: entry.manual.clone(),
                title: entry.title.clone(),
                link: entry.link(),
                matched: describe(hit.kind),
                term: hit.term.clone(),
                snippet: entry.snippet(needle, SNIPPET_CHARACTERS),
            })
        })
        .collect()
}

/// One found root, as the JSON document describes it.
fn summarise(root: &DocumentationRoot, toolchain_version: Option<&str>) -> DocsRootSummary {
    let version_match = toolchain_version
        .and_then(|version| version.parse().ok())
        .map_or(VersionMatch::Unstated, |version| {
            root.version_match(version)
        });
    DocsRootSummary {
        format: root.format().to_string(),
        path: root.path().to_string(),
        version: root.version().map(|version| version.to_string()),
        version_match: version_match.to_string(),
        matches_toolchain: matches!(version_match, VersionMatch::Matching),
        source: root.discovered_via().to_string(),
    }
}

/// How a hit matched, in a word a reader can act on.
fn describe(kind: MatchKind) -> String {
    match kind {
        MatchKind::Symbol => "index term",
        MatchKind::SymbolPrefix => "index term (prefix)",
        MatchKind::Title => "title",
        MatchKind::TitleSubstring => "title (partial)",
        MatchKind::Text => "text",
    }
    .to_owned()
}

/// The answer when there is nothing to search.
///
/// [`Exit::NotFound`] rather than an error: "this machine has no manuals" is an answer, and the
/// note says what to do about it.
fn missing(context: &Context, toolchain_version: Option<&str>) -> Exit {
    context.output.line(describe_absence(toolchain_version));
    advise(context);
    Exit::NotFound
}

/// What to say when no documentation was found, with or without a LilyPond to name.
fn describe_absence(toolchain_version: Option<&str>) -> String {
    match toolchain_version {
        Some(version) => format!("No local documentation was found for LilyPond {version}."),
        None => "No local documentation was found at the root given.".to_owned(),
    }
}

/// What to do about having no manuals.
///
/// The explicit missing-manual state, with guidance, in the one place both the empty status and an
/// attempted search reach, so the two cannot drift apart.
fn advise(context: &Context) {
    context.output.note(format!(
        "{} Here, that is `--root <path>`.",
        lilytool::docs::MISSING_DOCUMENTATION_ADVICE
    ));
}
