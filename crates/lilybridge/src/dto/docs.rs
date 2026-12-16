// SPDX-License-Identifier: MIT OR Apache-2.0

//! The `docs` domain: the installed LilyPond manuals, made askable.
//!
//! A projection of [`lilytool::docs`], which owns discovery, the reader, the index and its cache.
//! Nothing is decided here: the version a tree describes, whether that matches the toolchain, why
//! a candidate was refused and what to tell a user who has no manuals all come from below.
//!
//! # Why an answer carries the release it describes
//!
//! The same question has different answers in 2.24 and 2.26, and most installations ship no
//! documentation at all — so a documentation panel that does not say which release it is showing,
//! or that silently answers from a tree belonging to another one, is worse than an empty panel.
//! Every result therefore carries `documentation-version`, and [`DocsRootDto`] carries both the
//! sentence and the boolean a UI branches on.

use lilytool::docs::index::MatchKind;
use lilytool::{DocumentationFormat, DocumentationRoot, RejectedRoot, VersionMatch};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Which form a documentation tree is in. Mirrors [`DocumentationFormat`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum DocsFormatDto {
    /// The HTML manuals — the form the browser renders and the only one that is indexed.
    Html,
    /// The Info manuals, which are found and reported but not indexed.
    Info,
}

impl From<DocumentationFormat> for DocsFormatDto {
    fn from(format: DocumentationFormat) -> Self {
        match format {
            DocumentationFormat::Html => Self::Html,
            DocumentationFormat::Info => Self::Info,
        }
    }
}

/// One documentation tree that was found. Mirrors [`DocumentationRoot`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct DocsRootDto {
    /// Which form it is in.
    pub format: DocsFormatDto,
    /// Where it is.
    pub path: String,
    /// The release it states, when it states one. An Info tree never does.
    pub version: Option<String>,
    /// How that relates to the toolchain, in words a panel can show.
    pub version_match: String,
    /// The same fact as a boolean, so a UI branches on this and shows the sentence.
    pub matches_toolchain: bool,
    /// Which precedence layer found it.
    pub source: String,
}

impl DocsRootDto {
    /// Project `root`, comparing it against `toolchain_version` when there is one.
    #[must_use]
    pub fn of(
        root: &DocumentationRoot,
        toolchain_version: Option<lilytool::LilyPondVersion>,
    ) -> Self {
        let version_match = toolchain_version.map_or(VersionMatch::Unstated, |version| {
            root.version_match(version)
        });
        Self {
            format: root.format().into(),
            path: root.path().to_string(),
            version: root.version().map(|version| version.to_string()),
            version_match: version_match.to_string(),
            matches_toolchain: matches!(version_match, VersionMatch::Matching),
            source: root.discovered_via().to_string(),
        }
    }
}

/// A candidate that was looked at and refused. Mirrors [`RejectedRoot`].
///
/// Carried so an empty panel can answer "why did it find nothing?" with the paths it tried rather
/// than with silence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct DocsRefusalDto {
    /// The path that was probed.
    pub path: String,
    /// The form it would have been.
    pub format: DocsFormatDto,
    /// The layer that produced it.
    pub source: String,
    /// What was wrong with it.
    pub reason: String,
}

impl From<&RejectedRoot> for DocsRefusalDto {
    fn from(refusal: &RejectedRoot) -> Self {
        Self {
            path: refusal.path.to_string(),
            format: refusal.format.into(),
            source: refusal.source.to_string(),
            reason: refusal.problem.to_string(),
        }
    }
}

/// Which body of documentation an answer comes from.
///
/// The two are labelled apart everywhere, because they answer different questions: LilyPond's
/// manuals describe a *release* of LilyPond and are found beside an installation, while
/// LilyForge's manual describes this build of LilyForge and travels inside it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum DocsCorpusDto {
    /// The installed LilyPond manuals; `page` is relative to their `Documentation` directory.
    #[default]
    Lilypond,
    /// LilyForge's own manual; `page` is relative to the manual.
    Lilyforge,
}

/// One manual a reader can open at its table of contents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct DocsManualDto {
    /// Its short name, as hits carry it: `notation`, `lilyforge`.
    pub name: String,
    /// Which corpus it belongs to.
    pub corpus: DocsCorpusDto,
    /// Its own table of contents page, when it has one on disk.
    pub contents_page: Option<String>,
}

/// `docs/status`' answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct DocsStatusResultDto {
    /// The release of the LilyPond the manuals were looked for beside, when there is one.
    pub toolchain_version: Option<String>,
    /// Every tree found, best first.
    pub roots: Vec<DocsRootDto>,
    /// Whether there is an index to search.
    pub indexed: bool,
    /// Whether it was restored from the cache rather than built now.
    pub from_cache: bool,
    /// How many sections it holds.
    pub entries: usize,
    /// How many distinct index terms the manuals carry.
    pub terms: usize,
    /// Candidates that were refused.
    pub refused: Vec<DocsRefusalDto>,
    /// What to tell the user when there is nothing — empty when there is something.
    ///
    /// The text comes from [`lilytool::MISSING_DOCUMENTATION_ADVICE`], so the IDE and the CLI say
    /// the same thing.
    pub advice: Option<String>,
    /// The HTML root the index describes and the documentation scheme serves, when one is open.
    /// One of `roots`; which one is what `docs/select-root` chooses.
    pub open_root: Option<String>,
    /// Every manual that can be opened at its contents: the indexed LilyPond manuals present in
    /// the open root, and LilyForge's own, which is always present.
    pub manuals: Vec<DocsManualDto>,
}

/// `docs/select-root`'s parameters: the documentation browser's version selector.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "kebab-case")]
pub struct DocsSelectRootParamsDto {
    /// The path of one of `docs/status`' HTML roots, or `null` to return to the best one.
    pub path: Option<String>,
}

/// `docs/search`' parameters.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "kebab-case")]
pub struct DocsSearchParamsDto {
    /// What to look for, case-insensitively. Empty matches nothing.
    pub text: String,
    /// Restrict to one manual. `lilyforge` searches LilyForge's own manual alone; any other name
    /// searches that LilyPond manual alone; `null` searches both, LilyPond's first.
    pub manual: Option<String>,
    /// Restrict to the sections of one page — the browser's in-page find, at the granularity the
    /// index has, which is the section.
    pub page: Option<String>,
    /// Confine the search to one corpus — the one `page` belongs to, for in-page find, or LilyPond's
    /// manuals alone for a search that must not answer from LilyForge's.
    pub corpus: Option<DocsCorpusDto>,
    /// At most this many results.
    pub limit: Option<usize>,
}

/// `docs/symbol`'s parameters.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct DocsSymbolParamsDto {
    /// The command or index term, exactly as the manuals index it: `\fixed`.
    pub symbol: String,
}

/// How a hit matched. Mirrors [`MatchKind`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum DocsMatchDto {
    /// An index term the manual's author wrote, matched exactly.
    Symbol,
    /// An index term matched by prefix.
    SymbolPrefix,
    /// The section's own title, matched exactly.
    Title,
    /// The title, partially.
    TitleSubstring,
    /// The section's text.
    Text,
}

impl From<MatchKind> for DocsMatchDto {
    fn from(kind: MatchKind) -> Self {
        match kind {
            MatchKind::Symbol => Self::Symbol,
            MatchKind::SymbolPrefix => Self::SymbolPrefix,
            MatchKind::Title => Self::Title,
            MatchKind::TitleSubstring => Self::TitleSubstring,
            MatchKind::Text => Self::Text,
        }
    }
}

/// One search result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct DocsHitDto {
    /// Which body of documentation it is in, which decides how `page` is addressed.
    pub corpus: DocsCorpusDto,
    /// The manual it is in.
    pub manual: String,
    /// The section's own heading.
    pub title: String,
    /// Its page, relative to the manuals directory.
    pub page: String,
    /// The anchor within that page — a section, not merely the page it lives in.
    pub anchor: String,
    /// What matched.
    pub matched: DocsMatchDto,
    /// The index term that matched, when one did.
    pub term: Option<String>,
    /// A short excerpt, which is what tells a reader why this section is in the list.
    pub snippet: String,
}

/// `docs/search` and `docs/symbol`'s answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct DocsSearchResultDto {
    /// The release the documentation describes, when it states one.
    pub documentation_version: Option<String>,
    /// How many matched, before any limit.
    pub total: usize,
    /// The matches, ranked.
    pub hits: Vec<DocsHitDto>,
    /// Whether there was an index to search at all. `false` with no hits is "no manuals here",
    /// which is a different thing from "no manual says that".
    pub indexed: bool,
}

/// `docs/section`'s parameters: one section, by the address a hit or a link gave.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "kebab-case")]
pub struct DocsSectionParamsDto {
    /// Which corpus the page belongs to.
    pub corpus: DocsCorpusDto,
    /// The page, as a hit names it.
    pub page: String,
    /// The anchor within it; empty, or one that names no section, is the page's first section.
    pub anchor: String,
}

/// A catalogue entry an Internals Reference link names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct DocsCatalogTargetDto {
    /// `grob`, `interface`, `context` or `property` — the catalogue's own closed set.
    pub kind: String,
    /// The name exactly as the catalogue holds it.
    pub name: String,
}

/// One link from a manual section into the Internals Reference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct DocsReferenceDto {
    /// The link's text, which is the Internals Reference's name for the thing.
    pub name: String,
    /// The Internals Reference page, relative to the manuals directory.
    pub page: String,
    /// Every catalogue entry holding exactly that name — usually one, none for an engraver or a
    /// music type the catalogue does not cover, and more than one only when two kinds share a name,
    /// which is left for the reader rather than guessed.
    pub catalog: Vec<DocsCatalogTargetDto>,
}

impl DocsCatalogTargetDto {
    /// Every catalogue kind holding exactly `name` in `db`, in the catalogue's own order.
    ///
    /// Exact names only. An Internals Reference link's text is the name LilyPond itself gives the
    /// thing, so a near miss is not a spelling to correct but something the catalogue does not
    /// cover — an engraver, a music type — and is left unlinked rather than guessed into an entry.
    #[must_use]
    pub fn all_named(db: &lilyparse::builtins::BuiltinDb, name: &str) -> Vec<Self> {
        [
            ("grob", db.grob(name).is_some()),
            ("interface", db.interface(name).is_some()),
            ("context", db.context(name).is_some()),
            ("property", db.grob_property(name).is_some()),
        ]
        .into_iter()
        .filter(|(_, held)| *held)
        .map(|(kind, _)| Self {
            kind: kind.to_owned(),
            name: name.to_owned(),
        })
        .collect()
    }
}

/// One section, with what the browser offers beside it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct DocsSectionDto {
    /// Which corpus it is in.
    pub corpus: DocsCorpusDto,
    /// Its manual.
    pub manual: String,
    /// Its heading.
    pub title: String,
    /// Its page.
    pub page: String,
    /// Its own anchor — which may differ from the one asked for, when that named no section.
    pub anchor: String,
    /// The source of every verbatim example it prints: what *Insert example* inserts.
    pub examples: Vec<String>,
    /// Its links into the Internals Reference.
    pub references: Vec<DocsReferenceDto>,
}

impl DocsSectionDto {
    /// Project `entry`, resolving its references against `db` when there is one.
    ///
    /// Shared by `docs/section` and `lilyforge docs section`, so the IDE and the CLI cannot
    /// disagree about which reference is a catalogue entry.
    #[must_use]
    pub fn of(
        entry: &lilytool::DocEntry,
        corpus: DocsCorpusDto,
        db: Option<&lilyparse::builtins::BuiltinDb>,
    ) -> Self {
        Self {
            corpus,
            manual: entry.manual.clone(),
            title: entry.title.clone(),
            page: entry.page.clone(),
            anchor: entry.anchor.clone(),
            examples: entry.examples.clone(),
            references: entry
                .references
                .iter()
                .map(|reference| DocsReferenceDto {
                    name: reference.name.clone(),
                    page: reference.page.clone(),
                    catalog: db
                        .map(|db| DocsCatalogTargetDto::all_named(db, &reference.name))
                        .unwrap_or_default(),
                })
                .collect(),
        }
    }
}

/// `docs/section`'s answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct DocsSectionResultDto {
    /// The section, or `null` when the page is not one the index covers — an Internals Reference
    /// page reached by following a link, say.
    pub section: Option<DocsSectionDto>,
    /// The release the documentation describes, for a LilyPond section, when it states one.
    pub documentation_version: Option<String>,
    /// The catalogue release references were resolved against.
    pub catalog_version: Option<String>,
    /// Whether that is the release the documentation describes, rather than the nearest one this
    /// build embeds.
    pub catalog_exact_version: bool,
}
