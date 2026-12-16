// SPDX-License-Identifier: MIT OR Apache-2.0

//! The corpus: what fixtures exist, what each is for, and what LilyPond does with it.
//!
//! # One manifest, not a sidecar per fixture
//!
//! The metadata lives in **`fixtures/manifest.toml`**, one entry per fixture. The alternative — a
//! `.toml` beside each `.ly` — was considered and rejected for three reasons:
//!
//! - `Corpus::load` would be a directory walk and a hundred file reads rather than one read, and
//!   it has a 20 ms budget it is expected to keep on a cold cache.
//! - A fixture and its metadata could drift apart silently. In one file, an entry with no file and
//!   a file with no entry are both single-line diffs, and both are checked by a test.
//! - The corpus is reviewable. Adding a fixture is one hunk that shows the music and one that shows
//!   what it is claimed to do, which is the review a corpus needs.
//!
//! # The expectation is a claim, and it is checked
//!
//! Every [`FixtureMeta::expectation`] in the manifest has been compiled by a real LilyPond and
//! observed to hold. `lilyforge fixtures verify` re-checks the whole corpus, and it is also run as
//! a gated test. A fixture whose declared expectation is wrong is worse than no fixture: it makes
//! every test that selects on the expectation assert something false.

use std::collections::BTreeMap;

use camino::{Utf8Path, Utf8PathBuf};
use lilytool::LilyPondVersion;

use crate::error::{FixtureError, Result};

/// The manifest file, relative to the corpus root.
pub const MANIFEST_FILE: &str = "manifest.toml";

/// The environment variable that relocates the corpus.
///
/// For a consumer that has vendored the fixtures, or a test run from an unpacked archive rather
/// than a checkout. Unset in normal use, where the corpus is found relative to this crate.
pub const CORPUS_DIR_VAR: &str = "LILYFORGE_FIXTURES_DIR";

/// The directory generated fixtures are written into, relative to the corpus root.
///
/// Git-ignored. See [`crate::generate`].
pub const GENERATED_SUBDIRECTORY: &str = "generated";

/// The manifest schema version this build understands.
///
/// Carried on every [`FixtureMeta`] so that a consumer can branch on it. The metadata grew once
/// already, for differential conformance testing; a fixture set written to a newer schema than the
/// reader knows is refused by name rather than half-understood.
pub const MANIFEST_VERSION: u32 = 1;

/// What a fixture is for.
///
/// An enum rather than a free string, so that a typo in the manifest is a parse failure naming the
/// key rather than a category with one member that nobody notices.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum Category {
    /// The smallest valid inputs.
    Minimal,
    /// Every lexical mode and the constructs that nest inside them.
    Syntax,
    /// Embedded Scheme, including LilyPond inside Scheme inside LilyPond.
    Scheme,
    /// `\markup` and `\markuplist`.
    Markup,
    /// `\lyricmode`, `\addlyrics` and their punctuation.
    Lyrics,
    /// `\book`, `\bookpart`, `\score`, `\layout`, `\paper`, `\header`.
    Structure,
    /// Include hierarchies, search paths, a cycle and a missing file.
    Includes,
    /// `\override`, `\tweak`, `\set`, `\revert`, `\once`.
    Overrides,
    /// Inputs LilyPond rejects.
    Errors,
    /// Non-ASCII text, including astral-plane characters and file names.
    Unicode,
    /// Line endings and byte-order marks.
    Encoding,
    /// Scores with deliberate typographic collisions.
    Collisions,
    /// Large works, produced by the committed generator.
    Large,
}

impl Category {
    /// Every category, in the order `fixtures/README.md` lists them.
    pub const ALL: [Self; 13] = [
        Self::Minimal,
        Self::Syntax,
        Self::Scheme,
        Self::Markup,
        Self::Lyrics,
        Self::Structure,
        Self::Includes,
        Self::Overrides,
        Self::Errors,
        Self::Unicode,
        Self::Encoding,
        Self::Collisions,
        Self::Large,
    ];

    /// The category's name, which is also its directory under the corpus root.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Minimal => "minimal",
            Self::Syntax => "syntax",
            Self::Scheme => "scheme",
            Self::Markup => "markup",
            Self::Lyrics => "lyrics",
            Self::Structure => "structure",
            Self::Includes => "includes",
            Self::Overrides => "overrides",
            Self::Errors => "errors",
            Self::Unicode => "unicode",
            Self::Encoding => "encoding",
            Self::Collisions => "collisions",
            Self::Large => "large",
        }
    }

    /// How many fixtures this category must hold.
    ///
    /// The minimum size of each category the corpus commits to, encoded here so that
    /// `corpus_meets_every_stated_minimum` in `tests/corpus.rs` can check them rather than a
    /// reviewer counting. A category may exceed its minimum; it may not fall below it.
    #[must_use]
    pub const fn minimum(self) -> usize {
        match self {
            Self::Minimal | Self::Unicode => 5,
            Self::Syntax => 20,
            Self::Scheme | Self::Markup | Self::Overrides => 10,
            Self::Lyrics | Self::Structure => 8,
            Self::Includes | Self::Collisions => 6,
            Self::Errors => 15,
            Self::Encoding => 4,
            Self::Large => 3,
        }
    }

    /// The category a name denotes.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|category| category.name() == name)
    }
}

impl std::fmt::Display for Category {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// What a real LilyPond does with a fixture.
///
/// Not a guess and not an intention: each of these has been observed, and
/// `lilyforge fixtures verify` observes them again.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Expectation {
    /// Compiles, with nothing on the warning channel.
    Compiles,
    /// Compiles, and complains while doing so.
    ///
    /// A distinct outcome rather than a flavour of success, because `docs/CONVENTIONS.md` EH-4
    /// makes a failing LilyPond invocation normal data, and a *warning* invocation is the case
    /// where `lilybuild`'s diagnostic parser has something to parse and a zero exit code to
    /// reconcile it with.
    CompilesWithWarnings,
    /// Is rejected.
    FailsToCompile {
        /// What LilyPond objects to, in a few words. Prose for a human reading a report; no test
        /// matches on it, because LilyPond's own wording is not a contract.
        reason: String,
    },
}

impl Expectation {
    /// This expectation without its payload, for filtering.
    #[must_use]
    pub const fn kind(&self) -> ExpectationKind {
        match self {
            Self::Compiles => ExpectationKind::Compiles,
            Self::CompilesWithWarnings => ExpectationKind::CompilesWithWarnings,
            Self::FailsToCompile { .. } => ExpectationKind::FailsToCompile,
        }
    }
}

impl std::fmt::Display for Expectation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.kind().name())
    }
}

/// An [`Expectation`] with its payload discarded, so that it can be compared and selected on.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum ExpectationKind {
    /// See [`Expectation::Compiles`].
    Compiles,
    /// See [`Expectation::CompilesWithWarnings`].
    CompilesWithWarnings,
    /// See [`Expectation::FailsToCompile`].
    FailsToCompile,
}

impl ExpectationKind {
    /// The kind's name, as the manifest and the CLI spell it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Compiles => "compiles",
            Self::CompilesWithWarnings => "compiles-with-warnings",
            Self::FailsToCompile => "fails-to-compile",
        }
    }

    /// The kind a name denotes.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        [
            Self::Compiles,
            Self::CompilesWithWarnings,
            Self::FailsToCompile,
        ]
        .into_iter()
        .find(|kind| kind.name() == name)
    }
}

impl std::fmt::Display for ExpectationKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// Where a fixture came from, and under what licence.
///
/// **Original is the default and the strong preference.** Example scores must not be copied out of
/// the LilyPond documentation or a published edition without recording the licence, and this type
/// is how that rule is kept: a non-original fixture with no licence is a manifest that fails its
/// own test.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FixtureSource {
    /// `original` for a fixture written for this repository, otherwise where it came from.
    pub origin: String,
    /// The licence external material is under. Required whenever `origin` is not `original`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub licence: Option<String>,
}

impl FixtureSource {
    /// The value `origin` takes for material written for this repository.
    pub const ORIGINAL: &'static str = "original";

    /// Whether this fixture was written for LilyForge.
    #[must_use]
    pub fn is_original(&self) -> bool {
        self.origin == Self::ORIGINAL
    }
}

impl Default for FixtureSource {
    fn default() -> Self {
        Self {
            origin: Self::ORIGINAL.to_owned(),
            licence: None,
        }
    }
}

/// Everything the manifest says about one fixture.
///
/// The contract between the corpus and every test that uses it, which is why it carries
/// [`FixtureMeta::manifest_version`]: this type has been extended before, for differential
/// conformance testing, and a consumer needs to be able to tell which shape it has been handed.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FixtureMeta {
    /// The stable identifier tests address this fixture by, `category/name`.
    pub id: String,
    /// Which category it belongs to.
    pub category: Category,
    /// Its file, relative to the corpus root.
    pub path: Utf8PathBuf,
    /// What it exercises, and why it exists. Not a restatement of the file name.
    pub description: String,
    /// The oldest LilyPond it applies to, or `None` for all of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_lilypond: Option<LilyPondVersion>,
    /// The newest LilyPond it applies to, or `None` for all of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_lilypond: Option<LilyPondVersion>,
    /// What LilyPond does with it.
    pub expectation: Expectation,
    /// Free-form labels for selecting subsets.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Where it came from.
    #[serde(default)]
    pub source: FixtureSource,
    /// Other files it `\include`s, relative to the corpus root.
    ///
    /// Declared rather than discovered, because discovering them means parsing LilyPond and
    /// `lilyparse` does not exist yet. [`crate::harness::materialise`] copies them alongside, so
    /// that a fixture with includes works in an isolated tree.
    #[serde(default)]
    pub includes: Vec<Utf8PathBuf>,
    /// Directories that must be passed to LilyPond as `-I`, relative to the corpus root.
    #[serde(default)]
    pub include_path: Vec<Utf8PathBuf>,
    /// Whether the file is produced by [`crate::generate`] rather than committed.
    #[serde(default)]
    pub generated: bool,
    /// The manifest schema this entry was read from. Not written in the manifest; filled in by
    /// [`Corpus::load`] from the file's own `manifest_version`.
    #[serde(skip, default = "default_manifest_version")]
    pub manifest_version: u32,
}

const fn default_manifest_version() -> u32 {
    MANIFEST_VERSION
}

impl FixtureMeta {
    /// Whether this fixture applies to `version`.
    #[must_use]
    pub fn applies_to(&self, version: LilyPondVersion) -> bool {
        self.min_lilypond.is_none_or(|minimum| version >= minimum)
            && self.max_lilypond.is_none_or(|maximum| version <= maximum)
    }

    /// Whether this fixture carries `tag`.
    #[must_use]
    pub fn has_tag(&self, tag: &str) -> bool {
        self.tags.iter().any(|carried| carried == tag)
    }
}

/// One fixture: its metadata and where its file actually is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fixture {
    meta: FixtureMeta,
    absolute: Utf8PathBuf,
    root: Utf8PathBuf,
}

impl Fixture {
    /// The fixture's file, as an absolute path.
    #[must_use]
    pub fn path(&self) -> &Utf8Path {
        &self.absolute
    }

    /// The fixture's contents.
    ///
    /// **Blocks** on a file read (contract AC-5).
    ///
    /// # Errors
    ///
    /// [`FixtureError::Unreadable`] if the file is missing or cannot be read, and
    /// [`FixtureError::NotUtf8`] if it is not valid UTF-8. Both name the fixture as well as the
    /// path, because the interesting question is which fixture is broken.
    pub fn text(&self) -> Result<String> {
        let bytes = std::fs::read(&self.absolute).map_err(|source| FixtureError::Unreadable {
            id: self.meta.id.clone(),
            path: self.absolute.clone(),
            source,
        })?;
        String::from_utf8(bytes).map_err(|error| FixtureError::NotUtf8 {
            id: self.meta.id.clone(),
            path: self.absolute.clone(),
            valid_up_to: error.utf8_error().valid_up_to(),
        })
    }

    /// The fixture's raw bytes.
    ///
    /// Distinct from [`Fixture::text`] because the `encoding` category exists: a fixture whose
    /// point is its byte-order mark or its `CR` line endings has to be readable without those being
    /// normalised away.
    ///
    /// # Errors
    ///
    /// [`FixtureError::Unreadable`].
    pub fn bytes(&self) -> Result<Vec<u8>> {
        std::fs::read(&self.absolute).map_err(|source| FixtureError::Unreadable {
            id: self.meta.id.clone(),
            path: self.absolute.clone(),
            source,
        })
    }

    /// Everything the manifest says about it.
    #[must_use]
    pub const fn metadata(&self) -> &FixtureMeta {
        &self.meta
    }

    /// Its identifier, which is what tests should name it by.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.meta.id
    }

    /// The absolute paths of the files it `\include`s.
    #[must_use]
    pub fn include_paths(&self) -> Vec<Utf8PathBuf> {
        self.meta
            .includes
            .iter()
            .map(|relative| self.root.join(relative))
            .collect()
    }

    /// The absolute directories LilyPond must be given as `-I` to compile it.
    #[must_use]
    pub fn include_search_path(&self) -> Vec<Utf8PathBuf> {
        self.meta
            .include_path
            .iter()
            .map(|relative| self.root.join(relative))
            .collect()
    }
}

/// Which fixtures a caller wants.
///
/// Every field is a conjunction with the others and a disjunction within itself: a filter with two
/// categories and two tags selects fixtures that are in **either** category and carry **either**
/// tag. An empty field constrains nothing.
///
/// # Examples
///
/// ```
/// use lilyfixtures::{Category, ExpectationKind, FixtureFilter};
///
/// // Everything LilyPond rejects, plus everything tagged `scheme` wherever it lives.
/// let rejected = FixtureFilter::new().with_expectation(ExpectationKind::FailsToCompile);
/// let scheme = FixtureFilter::new().with_tag("scheme");
///
/// // A filter with nothing set selects everything, which is what `fixtures list` starts from.
/// assert!(FixtureFilter::new().is_unconstrained());
/// assert!(!rejected.is_unconstrained());
/// let _ = (scheme, Category::Scheme);
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FixtureFilter {
    categories: Vec<Category>,
    tags: Vec<String>,
    expectation: Option<ExpectationKind>,
    applicable_to: Option<LilyPondVersion>,
    ids: Vec<String>,
}

impl FixtureFilter {
    /// A filter that selects everything.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Also accept fixtures in `category`.
    #[must_use]
    pub fn with_category(mut self, category: Category) -> Self {
        self.categories.push(category);
        self
    }

    /// Also accept fixtures carrying `tag`.
    #[must_use]
    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        self.tags.push(tag.into());
        self
    }

    /// Accept only fixtures with this expectation.
    #[must_use]
    pub const fn with_expectation(mut self, expectation: ExpectationKind) -> Self {
        self.expectation = Some(expectation);
        self
    }

    /// Accept only fixtures that apply to `version`.
    #[must_use]
    pub const fn applicable_to(mut self, version: LilyPondVersion) -> Self {
        self.applicable_to = Some(version);
        self
    }

    /// Also accept the fixture with this identifier.
    #[must_use]
    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.ids.push(id.into());
        self
    }

    /// Whether this filter constrains nothing.
    #[must_use]
    pub fn is_unconstrained(&self) -> bool {
        self.categories.is_empty()
            && self.tags.is_empty()
            && self.expectation.is_none()
            && self.applicable_to.is_none()
            && self.ids.is_empty()
    }

    /// Whether `meta` passes.
    #[must_use]
    pub fn accepts(&self, meta: &FixtureMeta) -> bool {
        if !self.categories.is_empty() && !self.categories.contains(&meta.category) {
            return false;
        }
        if !self.tags.is_empty() && !self.tags.iter().any(|tag| meta.has_tag(tag)) {
            return false;
        }
        if !self.ids.is_empty() && !self.ids.contains(&meta.id) {
            return false;
        }
        if self
            .expectation
            .is_some_and(|wanted| meta.expectation.kind() != wanted)
        {
            return false;
        }
        if self
            .applicable_to
            .is_some_and(|version| !meta.applies_to(version))
        {
            return false;
        }
        true
    }
}

/// The manifest, as it is written.
#[derive(Debug, serde::Deserialize)]
struct ManifestDocument {
    manifest_version: u32,
    #[serde(default)]
    fixture: Vec<FixtureMeta>,
}

/// The whole corpus.
#[derive(Debug, Clone)]
pub struct Corpus {
    root: Utf8PathBuf,
    manifest_version: u32,
    fixtures: Vec<Fixture>,
    by_id: BTreeMap<String, usize>,
}

impl Corpus {
    /// Load the corpus.
    ///
    /// The root is [`CORPUS_DIR_VAR`] when it is set, and otherwise `fixtures/` beside this crate's
    /// workspace — resolved from `CARGO_MANIFEST_DIR` **at compile time**, so that it does not
    /// depend on the working directory a test happens to be run from. `cargo test` runs tests from
    /// the workspace root and `cargo test -p` from the package directory; a corpus found relative
    /// to `.` would work under one and not the other.
    ///
    /// Fixtures marked [`FixtureMeta::generated`] are produced on demand if they are absent; see
    /// [`crate::generate`]. On a checkout where they already exist this costs one `stat` each.
    ///
    /// **Blocks** on filesystem I/O (contract AC-5).
    ///
    /// # Errors
    ///
    /// - [`FixtureError::NoCorpus`] if the root does not exist.
    /// - [`FixtureError::ManifestUnreadable`] or [`FixtureError::ManifestMalformed`].
    /// - [`FixtureError::UnsupportedManifestVersion`] if the manifest is newer than this build.
    /// - [`FixtureError::Generate`] if a generated fixture could not be written.
    ///
    /// It does **not** fail on a fixture whose file is missing: that is reported by
    /// [`Corpus::missing_files`] and asserted by a test, so that one absent file does not stop
    /// every other fixture being usable.
    pub fn load() -> Result<Self> {
        Self::load_from(&Self::default_root()?)
    }

    /// Load the corpus rooted at `root`.
    ///
    /// # Errors
    ///
    /// As [`Corpus::load`].
    pub fn load_from(root: &Utf8Path) -> Result<Self> {
        if !root.is_dir() {
            return Err(FixtureError::NoCorpus {
                root: root.to_owned(),
            });
        }

        let manifest_path = root.join(MANIFEST_FILE);
        let text = std::fs::read_to_string(&manifest_path).map_err(|source| {
            FixtureError::ManifestUnreadable {
                path: manifest_path.clone(),
                source,
            }
        })?;

        let document: ManifestDocument =
            toml::from_str(&text).map_err(|error| FixtureError::ManifestMalformed {
                path: manifest_path.clone(),
                reason: error.to_string(),
            })?;

        if document.manifest_version > MANIFEST_VERSION {
            return Err(FixtureError::UnsupportedManifestVersion {
                path: manifest_path,
                found: document.manifest_version,
                supported: MANIFEST_VERSION,
            });
        }

        let mut fixtures: Vec<Fixture> = document
            .fixture
            .into_iter()
            .map(|mut meta| {
                meta.manifest_version = document.manifest_version;
                Fixture {
                    absolute: root.join(&meta.path),
                    root: root.to_owned(),
                    meta,
                }
            })
            .collect();
        fixtures.sort_by(|left, right| left.meta.id.cmp(&right.meta.id));

        crate::generate::ensure_generated(root, &fixtures)?;

        let by_id = fixtures
            .iter()
            .enumerate()
            .map(|(index, fixture)| (fixture.meta.id.clone(), index))
            .collect();

        Ok(Self {
            root: root.to_owned(),
            manifest_version: document.manifest_version,
            fixtures,
            by_id,
        })
    }

    /// Where the corpus would be loaded from.
    ///
    /// # Errors
    ///
    /// [`FixtureError::NoCorpus`] if [`CORPUS_DIR_VAR`] names something that is not a directory, or
    /// if the compiled-in location no longer exists — which happens when this crate is used from a
    /// vendored copy without the corpus, and is exactly when the override is needed.
    pub fn default_root() -> Result<Utf8PathBuf> {
        if let Some(value) = std::env::var_os(CORPUS_DIR_VAR) {
            let Some(text) = value.to_str() else {
                return Err(FixtureError::NoCorpus {
                    root: Utf8PathBuf::from(value.to_string_lossy().into_owned()),
                });
            };
            return Ok(Utf8PathBuf::from(text));
        }

        // `CARGO_MANIFEST_DIR` is `<workspace>/crates/lilyfixtures`, so the corpus is two levels up.
        let manifest_dir = Utf8Path::new(env!("CARGO_MANIFEST_DIR"));
        manifest_dir
            .parent()
            .and_then(Utf8Path::parent)
            .map(|workspace| workspace.join("fixtures"))
            .ok_or_else(|| FixtureError::NoCorpus {
                root: manifest_dir.to_owned(),
            })
    }

    /// The corpus root.
    #[must_use]
    pub fn root(&self) -> &Utf8Path {
        &self.root
    }

    /// The manifest schema version this corpus was written to.
    #[must_use]
    pub const fn manifest_version(&self) -> u32 {
        self.manifest_version
    }

    /// Every fixture, sorted by identifier.
    #[must_use]
    pub fn all(&self) -> &[Fixture] {
        &self.fixtures
    }

    /// How many fixtures there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.fixtures.len()
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.fixtures.is_empty()
    }

    /// The fixtures `filter` accepts, sorted by identifier.
    #[must_use]
    pub fn select(&self, filter: &FixtureFilter) -> Vec<&Fixture> {
        self.fixtures
            .iter()
            .filter(|fixture| filter.accepts(&fixture.meta))
            .collect()
    }

    /// The fixture with this identifier.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Fixture> {
        self.by_id
            .get(id)
            .and_then(|index| self.fixtures.get(*index))
    }

    /// How many fixtures each category holds.
    #[must_use]
    pub fn counts(&self) -> BTreeMap<Category, usize> {
        let mut counts: BTreeMap<Category, usize> =
            Category::ALL.into_iter().map(|c| (c, 0)).collect();
        for fixture in &self.fixtures {
            *counts.entry(fixture.meta.category).or_default() += 1;
        }
        counts
    }

    /// Every fixture whose file is not on disk, and every declared include that is not either.
    ///
    /// Data rather than an error, so that a test can assert it is empty and report *all* of them at
    /// once. A corpus with one missing file should not hide the other four.
    #[must_use]
    pub fn missing_files(&self) -> Vec<(&str, Utf8PathBuf)> {
        let mut missing = Vec::new();
        for fixture in &self.fixtures {
            if !fixture.absolute.is_file() {
                missing.push((fixture.meta.id.as_str(), fixture.absolute.clone()));
            }
            for include in fixture.include_paths() {
                if !include.is_file() {
                    missing.push((fixture.meta.id.as_str(), include));
                }
            }
        }
        missing
    }
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code; the allowance is an
    // inner attribute on the `#[cfg(test)]` module and nowhere wider.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn meta(id: &str, category: Category, expectation: Expectation, tags: &[&str]) -> FixtureMeta {
        FixtureMeta {
            id: id.to_owned(),
            category,
            path: Utf8PathBuf::from(format!("{id}.ly")),
            description: "a fixture".to_owned(),
            min_lilypond: None,
            max_lilypond: None,
            expectation,
            tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
            source: FixtureSource::default(),
            includes: Vec::new(),
            include_path: Vec::new(),
            generated: false,
            manifest_version: MANIFEST_VERSION,
        }
    }

    #[test]
    fn every_category_has_a_name_that_round_trips() {
        for category in Category::ALL {
            assert_eq!(
                Category::parse(category.name()),
                Some(category),
                "{category}"
            );
        }
        assert_eq!(Category::parse("nonsense"), None);
    }

    #[test]
    fn every_expectation_kind_has_a_name_that_round_trips() {
        for kind in [
            ExpectationKind::Compiles,
            ExpectationKind::CompilesWithWarnings,
            ExpectationKind::FailsToCompile,
        ] {
            assert_eq!(ExpectationKind::parse(kind.name()), Some(kind), "{kind}");
        }
        assert_eq!(ExpectationKind::parse("maybe"), None);
    }

    #[test]
    fn an_empty_filter_accepts_everything() {
        let filter = FixtureFilter::new();
        assert!(filter.is_unconstrained());
        assert!(filter.accepts(&meta("a", Category::Minimal, Expectation::Compiles, &[])));
    }

    #[test]
    fn categories_and_tags_are_disjunctions_and_the_fields_are_a_conjunction() {
        let filter = FixtureFilter::new()
            .with_category(Category::Scheme)
            .with_category(Category::Markup)
            .with_tag("nested")
            .with_tag("unicode");

        // In one of the categories and carrying one of the tags.
        assert!(filter.accepts(&meta(
            "a",
            Category::Scheme,
            Expectation::Compiles,
            &["nested"]
        )));
        assert!(filter.accepts(&meta(
            "b",
            Category::Markup,
            Expectation::Compiles,
            &["unicode"]
        )));
        // Right category, no matching tag.
        assert!(!filter.accepts(&meta(
            "c",
            Category::Scheme,
            Expectation::Compiles,
            &["other"]
        )));
        // Right tag, wrong category.
        assert!(!filter.accepts(&meta(
            "d",
            Category::Lyrics,
            Expectation::Compiles,
            &["nested"]
        )));
    }

    #[test]
    fn an_expectation_filter_selects_only_that_outcome() {
        let filter = FixtureFilter::new().with_expectation(ExpectationKind::FailsToCompile);
        assert!(filter.accepts(&meta(
            "a",
            Category::Errors,
            Expectation::FailsToCompile {
                reason: "unbalanced braces".to_owned()
            },
            &[]
        )));
        assert!(!filter.accepts(&meta("b", Category::Errors, Expectation::Compiles, &[])));
        assert!(!filter.accepts(&meta(
            "c",
            Category::Errors,
            Expectation::CompilesWithWarnings,
            &[]
        )));
    }

    #[test]
    fn version_applicability_respects_both_bounds() {
        let mut bounded = meta("a", Category::Syntax, Expectation::Compiles, &[]);
        bounded.min_lilypond = Some(LilyPondVersion::new(2, 24, 0));
        bounded.max_lilypond = Some(LilyPondVersion::new(2, 26, 0));

        assert!(!bounded.applies_to(LilyPondVersion::new(2, 22, 2)));
        assert!(bounded.applies_to(LilyPondVersion::new(2, 24, 0)));
        assert!(bounded.applies_to(LilyPondVersion::new(2, 25, 28)));
        assert!(bounded.applies_to(LilyPondVersion::new(2, 26, 0)));
        assert!(!bounded.applies_to(LilyPondVersion::new(2, 27, 0)));

        // Unbounded applies to everything, which is the common case.
        let unbounded = meta("b", Category::Syntax, Expectation::Compiles, &[]);
        assert!(unbounded.applies_to(LilyPondVersion::new(1, 0, 0)));
        assert!(unbounded.applies_to(LilyPondVersion::new(9, 9, 9)));
    }

    #[test]
    fn the_thirteen_categories_have_the_minimums_the_prompt_states() {
        let stated = [
            (Category::Minimal, 5),
            (Category::Syntax, 20),
            (Category::Scheme, 10),
            (Category::Markup, 10),
            (Category::Lyrics, 8),
            (Category::Structure, 8),
            (Category::Includes, 6),
            (Category::Overrides, 10),
            (Category::Errors, 15),
            (Category::Unicode, 5),
            (Category::Encoding, 4),
            (Category::Collisions, 6),
            (Category::Large, 3),
        ];
        assert_eq!(stated.len(), Category::ALL.len());
        for (category, minimum) in stated {
            assert_eq!(category.minimum(), minimum, "{category}");
        }
    }

    #[test]
    fn a_source_is_original_unless_it_says_otherwise() {
        assert!(FixtureSource::default().is_original());
        assert!(!FixtureSource {
            origin: "the LilyPond Notation Reference".to_owned(),
            licence: Some("GPL-3.0-or-later".to_owned()),
        }
        .is_original());
    }
}
