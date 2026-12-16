// SPDX-License-Identifier: MIT OR Apache-2.0

//! The searchable index over a documentation tree.
//!
//! # What is in it
//!
//! One [`DocEntry`] per **section** — not per file. The distinction is the one
//! [`docs/DOCUMENTATION-SERVICE.md`][doc] §1.3 measures: 405 of the Notation Reference's 624
//! English files are redirect stubs, and its 219 content files hold 588 sections between them. A
//! per-file index would return four hundred empty results and would be unable to link to a
//! subsection at all.
//!
//! A stub is not discarded. It is the manual's own alias for a node — `absolute-octave-entry.html`
//! is where "Absolute octave entry" lives as far as every other page's links are concerned — so it
//! is recorded as an [`Alias`] pointing at the entry it redirects to.
//!
//! The index-entry anchors the manuals carry (`index-_005cfixed`) become the symbol map, which is
//! what *Show Documentation for Symbol* resolves through: an authored map from a LilyPond command
//! to the place that documents it, not a guess from a name.
//!
//! # What is not in it
//!
//! `internals` and `contributor`, deliberately. The Internals Reference is 96 MB and is already
//! covered, version-matched, by the grob/property/context catalogue — indexing it here would be a
//! second answer to the same question that can disagree with the first. The Contributor's Guide
//! documents LilyPond's own development. `snippets` is 158 MB and is left to the snippet library,
//! which is where snippets are actually used.
//!
//! Translations are not indexed either. The manuals ship up to nine languages per page, and the
//! index holds the English one; a query in another language finds nothing rather than something
//! wrong. Said here because it is a real limitation, not an oversight.
//!
//! [doc]: https://github.com/LilyForge/LilyForge/blob/main/docs/DOCUMENTATION-SERVICE.md

use std::collections::BTreeMap;

use lilycore::cancel::CancellationToken;
use lilycore::vfs::{FileSystem, VfsPath};

use crate::docs::texinfo::{self, Reference, SectionLevel};
use crate::docs::{DocumentationFormat, DocumentationRoot};
use crate::error::{Result, ToolError};
use crate::identify::LilyPondVersion;

/// The directory holding the manuals within an HTML root.
const MANUALS_DIRECTORY: &str = "Documentation";

/// How much of a documentation tree an index may hold. Every documentation index has an explicit
/// size limit.
///
/// Measured against the real 2.26.0 tree (`docs/DOCUMENTATION-SERVICE.md` §2.3): the largest
/// English page is 1,257,142 bytes, and the whole index 1,349 entries holding under 8 MiB of text.
/// The defaults leave six times the page and eight times the index — room for a larger release, not
/// for a tree that is something other than LilyPond's manuals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexLimits {
    /// A page larger than this is skipped unread, as an unreadable page is.
    pub max_page_bytes: u64,
    /// Indexing stops once this many entries are held.
    pub max_entries: usize,
    /// Indexing stops once the entries' text reaches this many bytes.
    pub max_text_bytes: usize,
}

impl IndexLimits {
    /// The limits [`build`] applies.
    pub const DEFAULT: Self = Self {
        max_page_bytes: 8 * 1024 * 1024,
        max_entries: 12_000,
        max_text_bytes: 64 * 1024 * 1024,
    };
}

/// The manuals the index covers, in the order a reader meets them.
///
/// A closed list rather than "every directory found": `internals`, `contributor` and `snippets`
/// are all present in a real tree and all deliberately out, for the reasons in this module's own
/// documentation. A tree that grows a manual this list does not name is not indexed, which is a
/// visible gap rather than a silent size increase.
pub const INDEXED_MANUALS: [&str; 8] = [
    "learning",
    "notation",
    "usage",
    "essay",
    "extending",
    "music-glossary",
    "web",
    "changes",
];

/// One indexed section.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DocEntry {
    /// The manual it belongs to: `notation`.
    pub manual: String,
    /// Its page, relative to the manuals directory: `notation/writing-pitches.html`.
    pub page: String,
    /// The anchor within that page — the section `div`'s id.
    pub anchor: String,
    /// Its heading as rendered: `1.1.1 Absolute octave entry`.
    pub title: String,
    /// How deep it sits.
    pub level: SectionLevel,
    /// Its text, for full-text search and for a result snippet.
    pub text: String,
    /// The index terms the manual's own author attached to it, decoded.
    ///
    /// Carried on the entry rather than only in the index's map so that an entry is
    /// self-describing: the map is rebuilt from these, which is what lets a cached index be
    /// restored without re-reading a single page.
    pub terms: Vec<String>,
    /// The source of every verbatim example the section prints — what *Insert example* offers. See
    /// [`texinfo::Section::examples`] for why only those.
    ///
    /// Defaulted when absent so that a cache entry written before the field existed still parses
    /// far enough to be discarded as the older *format version* it is, rather than logged as
    /// something that is not a cache document at all.
    #[serde(default)]
    pub examples: Vec<String>,
    /// The section's links into the Internals Reference, which the browser turns into catalogue
    /// entries where the catalogue holds the name. Defaulted for the same reason as `examples`.
    #[serde(default)]
    pub references: Vec<Reference>,
}

impl DocEntry {
    /// A short excerpt of the text around the first occurrence of `needle`.
    ///
    /// For a result list, which needs to show *why* a section matched. Returns the start of the
    /// text when `needle` does not occur in it — which is the normal case for a hit that matched
    /// on a title or an index term, and is still the most useful thing to show.
    ///
    /// The window is measured in characters, not bytes, and never splits one: an excerpt of a
    /// manual that discusses `staccatissimo` and `»` must not be able to produce invalid UTF-8.
    #[must_use]
    pub fn snippet(&self, needle: &str, characters: usize) -> String {
        let found = (!needle.is_empty())
            .then(|| self.text.to_lowercase().find(&needle.to_lowercase()))
            .flatten();

        // Start a little before the match, on a character boundary, and never mid-word.
        let start = found.map_or(0, |byte| {
            let prefix_characters = self.text[..byte].chars().count();
            prefix_characters.saturating_sub(characters / 4)
        });
        let mut excerpt: String = self
            .text
            .chars()
            .skip(start)
            .take(characters)
            .collect::<String>();

        if start > 0 {
            excerpt.insert_str(0, "… ");
        }
        if self.text.chars().count() > start + characters {
            excerpt.push_str(" …");
        }
        excerpt
    }

    /// The link to this entry, relative to the manuals directory.
    #[must_use]
    pub fn link(&self) -> String {
        if self.anchor.is_empty() {
            self.page.clone()
        } else {
            format!("{}#{}", self.page, self.anchor)
        }
    }
}

/// A node name the manual itself uses as an address, and the entry it names.
///
/// Built from the redirect stubs. `absolute-octave-entry.html` is a page as far as every link in
/// the corpus is concerned; this is what turns it into the section it actually shows.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Alias {
    /// The stub's own page, relative to the manuals directory.
    pub page: String,
    /// Its title, which is the node's name.
    pub title: String,
    /// The entry it redirects to, if the target was indexed.
    pub entry: Option<usize>,
}

/// How well a candidate matched, for ranking. Lower is better.
///
/// The same shape as `lilyparse::builtins::catalog`'s own `Rank`, for the same reason: a name
/// match is worth more than a body match, and a user typing `\fixed` means the command.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum MatchKind {
    /// An index term the manual's author wrote, matched exactly.
    Symbol,
    /// An index term matched by prefix.
    SymbolPrefix,
    /// The section's own title, matched exactly.
    Title,
    /// The section's title, matched by prefix or substring.
    TitleSubstring,
    /// The section's text.
    Text,
}

/// One search result.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DocHit {
    /// Which entry matched.
    pub entry: usize,
    /// How it matched.
    pub kind: MatchKind,
    /// The index term that matched, when [`MatchKind`] is a symbol one.
    pub term: Option<String>,
}

/// What to look for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DocQuery {
    /// The text to match, case-insensitively. Empty matches nothing: a documentation browser's
    /// unfiltered state is its table of contents, not every section in eight manuals.
    pub text: String,
    /// Restrict to one manual. `None` searches all of [`INDEXED_MANUALS`].
    pub manual: Option<String>,
    /// Restrict to the sections of one page, relative to the manuals directory — the browser's
    /// in-page find, answered at the granularity the index has, which is the section.
    pub page: Option<String>,
    /// At most this many results.
    pub limit: Option<usize>,
}

/// A searchable index over one documentation tree.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DocumentationIndex {
    root: VfsPath,
    version: Option<LilyPondVersion>,
    entries: Vec<DocEntry>,
    aliases: Vec<Alias>,
    /// Index term to the entries carrying it, lower-cased for lookup.
    symbols: BTreeMap<String, Vec<usize>>,
}

impl DocumentationIndex {
    /// The tree this index describes.
    #[must_use]
    pub const fn root(&self) -> &VfsPath {
        &self.root
    }

    /// The release it documents, when the tree said.
    #[must_use]
    pub const fn version(&self) -> Option<LilyPondVersion> {
        self.version
    }

    /// Every entry, in document order within each manual.
    #[must_use]
    pub fn entries(&self) -> &[DocEntry] {
        &self.entries
    }

    /// One entry.
    #[must_use]
    pub fn entry(&self, index: usize) -> Option<&DocEntry> {
        self.entries.get(index)
    }

    /// Every node alias built from the redirect stubs.
    #[must_use]
    pub fn aliases(&self) -> &[Alias] {
        &self.aliases
    }

    /// How many distinct index terms the manuals' own authors wrote.
    #[must_use]
    pub fn symbol_count(&self) -> usize {
        self.symbols.len()
    }

    /// Rebuild an index from parts that were stored rather than read.
    ///
    /// The symbol map is *derived*, not restored: it is a projection of the entries' own terms, and
    /// storing it as well would be storing the same fact twice with a way for the two to disagree.
    #[must_use]
    pub fn from_parts(
        root: VfsPath,
        version: Option<LilyPondVersion>,
        entries: Vec<DocEntry>,
        aliases: Vec<Alias>,
    ) -> Self {
        let symbols = symbol_map(&entries);
        Self {
            root,
            version,
            entries,
            aliases,
            symbols,
        }
    }

    /// Every node alias, for a caller that is storing this index.
    #[must_use]
    pub fn take_parts(self) -> (Vec<DocEntry>, Vec<Alias>) {
        (self.entries, self.aliases)
    }

    /// The bytes of extracted text the index holds, for a caller that has a memory budget.
    #[must_use]
    pub fn text_bytes(&self) -> usize {
        self.entries.iter().map(|entry| entry.text.len()).sum()
    }

    /// Where a symbol is documented.
    ///
    /// The exact-match route *Show Documentation for Symbol* takes: `\fixed` under the cursor asks
    /// for `\fixed`, and gets every place the manuals index it — several, when the authors indexed
    /// it several times, which is why this returns a list and the caller shows candidates rather
    /// than guessing one.
    #[must_use]
    pub fn resolve_symbol(&self, symbol: &str) -> Vec<DocHit> {
        let needle = symbol.trim().to_lowercase();
        self.symbols
            .get(&needle)
            .map(|entries| {
                entries
                    .iter()
                    .map(|entry| DocHit {
                        entry: *entry,
                        kind: MatchKind::Symbol,
                        term: Some(needle.clone()),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The entry a link names: `page#anchor`, the first section of `page` when the anchor is empty
    /// or names no section, or — for a redirect stub's page — the section the stub points at.
    ///
    /// `None` when the page is not in the index at all, which is what a link into the Internals
    /// Reference or a manual this index does not cover resolves to.
    #[must_use]
    pub fn locate(&self, page: &str, anchor: &str) -> Option<usize> {
        let on_page = || self.entries.iter().position(|entry| entry.page == page);
        if !anchor.is_empty() {
            if let Some(position) = self
                .entries
                .iter()
                .position(|entry| entry.page == page && entry.anchor == anchor)
            {
                return Some(position);
            }
        }
        on_page().or_else(|| {
            self.aliases
                .iter()
                .find(|alias| alias.page == page)
                .and_then(|alias| alias.entry)
        })
    }

    /// Search the index, ranked and bounded.
    #[must_use]
    pub fn search(&self, query: &DocQuery) -> Vec<DocHit> {
        rank(&self.entries, &self.symbols, query)
    }
}

/// Rank `entries` against `query`: an exact index term, then a term prefix, then an exact title, a
/// title substring, and the text — ties in document order.
///
/// A function over the parts rather than a method, so that a corpus which is not a documentation
/// *tree* — LilyForge's own manual, embedded rather than found on disk — ranks the same way and
/// cannot drift into a second notion of what a good match is.
pub(crate) fn rank(
    entries: &[DocEntry],
    symbols: &BTreeMap<String, Vec<usize>>,
    query: &DocQuery,
) -> Vec<DocHit> {
    let needle = query.text.trim().to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }

    let mut hits: Vec<(MatchKind, usize, DocHit)> = Vec::new();
    let mut seen = vec![false; entries.len()];

    for (term, positions) in symbols {
        let kind = if *term == needle {
            MatchKind::Symbol
        } else if term.starts_with(&needle) {
            MatchKind::SymbolPrefix
        } else {
            continue;
        };
        for position in positions {
            if in_scope(entries, *position, query) && !seen[*position] {
                seen[*position] = true;
                hits.push((
                    kind,
                    *position,
                    DocHit {
                        entry: *position,
                        kind,
                        term: Some(term.clone()),
                    },
                ));
            }
        }
    }

    for (position, entry) in entries.iter().enumerate() {
        if seen[position] || !in_scope(entries, position, query) {
            continue;
        }
        let title = entry.title.to_lowercase();
        let kind = if title == needle {
            MatchKind::Title
        } else if title.contains(&needle) {
            MatchKind::TitleSubstring
        } else if entry.text.to_lowercase().contains(&needle) {
            MatchKind::Text
        } else {
            continue;
        };
        hits.push((
            kind,
            position,
            DocHit {
                entry: position,
                kind,
                term: None,
            },
        ));
    }

    hits.sort_by_key(|(kind, position, _)| (*kind, *position));
    let mut results: Vec<DocHit> = hits.into_iter().map(|(_, _, hit)| hit).collect();
    if let Some(limit) = query.limit {
        results.truncate(limit);
    }
    results
}

/// Whether an entry belongs to the manual and the page a query restricted itself to.
fn in_scope(entries: &[DocEntry], entry: usize, query: &DocQuery) -> bool {
    entries.get(entry).is_some_and(|entry| {
        query
            .manual
            .as_deref()
            .is_none_or(|manual| entry.manual == manual)
            && query.page.as_deref().is_none_or(|page| entry.page == page)
    })
}

/// Build an index over `root`.
///
/// **Blocks**, for as long as reading every English page of [`INDEXED_MANUALS`] takes — 1.5 s for
/// the real 2.26.0 tree on the development machine (contract AC-5). Cancellation is checked once
/// per file and reported as [`ToolError::Cancelled`] (contract AC-3).
///
/// # Errors
///
/// - [`ToolError::Refused`] if `root` is not an HTML root: there is nothing to read in an Info
///   tree, and pretending otherwise would produce an empty index that looks like a working one.
/// - [`ToolError::Cancelled`] if `token` is cancelled while building.
///
/// A manual directory that is missing, or a page that cannot be read, is **skipped rather than
/// fatal**: a partial documentation installation is a real thing, and an index of seven manuals is
/// worth more than an error.
pub fn build(
    filesystem: &dyn FileSystem,
    root: &DocumentationRoot,
    token: &CancellationToken,
) -> Result<DocumentationIndex> {
    build_with_limits(filesystem, root, token, IndexLimits::DEFAULT)
}

/// [`build`] under `limits` rather than [`IndexLimits::DEFAULT`].
///
/// A page over [`IndexLimits::max_page_bytes`] is skipped unread. Once the entries or their text
/// reach their limit, the rest of the tree is not read: the index holds what was read before, and a
/// `warn` says so. Neither is an error, for the reason a missing manual is not.
///
/// # Errors
///
/// As [`build`].
pub fn build_with_limits(
    filesystem: &dyn FileSystem,
    root: &DocumentationRoot,
    token: &CancellationToken,
    limits: IndexLimits,
) -> Result<DocumentationIndex> {
    if root.format() != DocumentationFormat::Html {
        return Err(ToolError::Refused {
            path: root.path().clone(),
            reason: crate::error::RefusalReason::NotARegularFile,
        });
    }

    let manuals = root
        .path()
        .join(MANUALS_DIRECTORY)
        .map_err(|_| ToolError::Refused {
            path: root.path().clone(),
            reason: crate::error::RefusalReason::Missing,
        })?;

    let mut index = DocumentationIndex {
        root: root.path().clone(),
        version: root.version(),
        entries: Vec::new(),
        aliases: Vec::new(),
        symbols: BTreeMap::new(),
    };
    // Stub targets are resolved after every entry exists, since a stub may point forward.
    let mut pending: Vec<(String, String, String, Option<String>)> = Vec::new();
    let mut anchors: BTreeMap<String, usize> = BTreeMap::new();

    let mut text_bytes = 0usize;
    'manuals: for manual in INDEXED_MANUALS {
        let Ok(directory) = manuals.join(manual) else {
            continue;
        };
        let Ok(pages) = filesystem.read_dir(&directory) else {
            continue;
        };

        for page in pages {
            token
                .check()
                .map_err(|_| ToolError::Cancelled { path: page.clone() })?;
            let Some(name) = page.file_name() else {
                continue;
            };
            if !is_english_page(name) {
                continue;
            }
            if limit_reached(index.entries.len(), text_bytes, limits) {
                break 'manuals;
            }
            if !within_page_limit(filesystem, &page, limits) {
                continue;
            }
            let Ok(bytes) = filesystem.read(&page) else {
                continue;
            };
            let Ok(html) = std::str::from_utf8(&bytes) else {
                continue;
            };

            let read = texinfo::read(html);
            let relative = format!("{manual}/{name}");

            if let Some(redirect) = read.redirect {
                pending.push((
                    relative,
                    read.title.unwrap_or_default(),
                    format!("{manual}/{}", redirect.page),
                    redirect.anchor,
                ));
                continue;
            }

            for section in read.sections {
                text_bytes += section.text.len();
                let position = index.entries.len();
                anchors.insert(format!("{relative}#{}", section.id), position);
                index.entries.push(DocEntry {
                    manual: manual.to_owned(),
                    page: relative.clone(),
                    anchor: section.id,
                    title: section.heading,
                    level: section.level,
                    text: section.text,
                    terms: section
                        .index_entries
                        .into_iter()
                        .map(|entry| entry.term)
                        .collect(),
                    examples: section.examples,
                    references: section.references,
                });
            }
        }
    }

    index.symbols = symbol_map(&index.entries);
    index.aliases = pending
        .into_iter()
        .map(|(page, title, target_page, anchor)| Alias {
            page,
            title,
            entry: anchor
                .and_then(|anchor| anchors.get(&format!("{target_page}#{anchor}")).copied()),
        })
        .collect();

    Ok(index)
}

/// Whether the index holds as much as `limits` allow, said once with a `warn` when it does.
fn limit_reached(entries: usize, text_bytes: usize, limits: IndexLimits) -> bool {
    let reached = entries >= limits.max_entries || text_bytes >= limits.max_text_bytes;
    if reached {
        tracing::warn!(
            entries,
            text_bytes,
            max_entries = limits.max_entries,
            max_text_bytes = limits.max_text_bytes,
            "the documentation index reached its size limit; the rest of the tree is not indexed"
        );
    }
    reached
}

/// Whether `page` can be measured and is no larger than a page an index reads.
fn within_page_limit(filesystem: &dyn FileSystem, page: &VfsPath, limits: IndexLimits) -> bool {
    match filesystem.metadata(page) {
        Ok(metadata) if metadata.len > limits.max_page_bytes => {
            tracing::warn!(
                page = %page,
                bytes = metadata.len,
                max_bytes = limits.max_page_bytes,
                "skipping a documentation page larger than an index reads"
            );
            false
        }
        Ok(_) => true,
        Err(_) => false,
    }
}

/// The page holding a manual's own table of contents, relative to the manuals directory.
///
/// `texi2any` writes `<manual>/<manual>_toc.html` for every manual that has an `@contents`, which in
/// the 2.26.0 tree is all of them except the Music Glossary; that one's `index.html` is its top
/// node, whose menu is the nearest thing it has. `None` when neither exists — a partial tree, or a
/// manual that was not installed.
///
/// A page the manual wrote rather than a table rebuilt from the index: the index holds sections in
/// the order the directory lists its files, which is not reading order, and the manual's own
/// contents page already is.
#[must_use]
pub fn contents_page(
    filesystem: &dyn FileSystem,
    root: &DocumentationRoot,
    manual: &str,
) -> Option<String> {
    let directory = root
        .path()
        .join(MANUALS_DIRECTORY)
        .ok()?
        .join(manual)
        .ok()?;
    [format!("{manual}_toc.html"), "index.html".to_owned()]
        .into_iter()
        .find(|name| {
            directory
                .join(name)
                .ok()
                .and_then(|page| filesystem.metadata(&page).ok())
                .is_some_and(|metadata| metadata.kind == lilycore::vfs::FileKind::File)
        })
        .map(|name| format!("{manual}/{name}"))
}

/// The term-to-entries map an index searches through, derived from the entries themselves.
pub(crate) fn symbol_map(entries: &[DocEntry]) -> BTreeMap<String, Vec<usize>> {
    let mut symbols: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (position, entry) in entries.iter().enumerate() {
        for term in &entry.terms {
            symbols
                .entry(term.to_lowercase())
                .or_default()
                .push(position);
        }
    }
    symbols
}

/// Whether a file name is an English manual page.
///
/// A translation is `<page>.<lang>.html`, so a page with more than one dot is one. `index.html`,
/// `<manual>_toc.html` and the single-file `<manual>-big-page.html` are pages in their own right
/// and are read like any other; the big page carries the same sections as the split ones, so it is
/// excluded by name to avoid indexing every section twice.
fn is_english_page(name: &str) -> bool {
    std::path::Path::new(name)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("html"))
        && name.matches('.').count() == 1
        && !name.ends_with("-big-page.html")
        && !name.ends_with("_toc.html")
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code; the allowance is an
    // inner attribute on the `#[cfg(test)]` module and nowhere wider.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::io::Write as _;
    use std::sync::Arc;

    use lilycore::vfs::MemoryFileSystem;

    use super::*;
    use crate::docs::{DocumentationDiscovery, DocumentationFormat};
    use crate::identify::Toolchain;

    fn path(text: &str) -> VfsPath {
        VfsPath::new(text).expect("the test path is absolute")
    }

    /// The same filesystem as a `dyn` handle. A function rather than a cast at each call site: the
    /// coercion happens at the return position, where it is not a `trivial_casts` lint.
    fn shared(filesystem: &Arc<MemoryFileSystem>) -> Arc<dyn FileSystem> {
        filesystem.clone()
    }

    /// A content page holding one section and one subsection, and a stub for the subsection —
    /// the exact arrangement the Notation Reference uses.
    fn tree() -> Arc<MemoryFileSystem> {
        let filesystem = MemoryFileSystem::new();
        filesystem.insert_str(path("/prefix/share/doc/lilypond/html/VERSION"), "2.26.0\n");
        filesystem.insert_str(
            path("/prefix/share/doc/lilypond/html/Documentation/notation/writing-pitches.html"),
            r#"<html><head><title>1.1 Writing pitches (LilyPond Notation Reference)</title></head>
<body lang="en" class="notation">
<div class="section" id="writing-pitches">
<h3 class="section">1.1 Writing pitches</h3>
<p>This section discusses how to input pitches.</p>
<div class="subsection" id="absolute-octave-entry">
<h4 class="subsection">1.1.1 Absolute octave entry</h4>
<span id="index-_005cfixed"></span>
<span id="index-octave-changing-mark"></span>
<p>A pitch name is specified using lowercase letters.</p>
<pre class="verbatim">{
  c'4
}
</pre>
<p>Internals Reference: <a href="../internals/relativeoctavemusic.html">RelativeOctaveMusic</a>.</p>
</div>
</div>
</body></html>"#,
        );
        filesystem.insert_str(
            path("/prefix/share/doc/lilypond/html/Documentation/notation/notation_toc.html"),
            "<html><head><title>Table of Contents (LilyPond Notation Reference)</title></head></html>",
        );
        filesystem.insert_str(
            path("/prefix/share/doc/lilypond/html/Documentation/learning/index.html"),
            "<html><head><title>LilyPond Learning Manual</title></head></html>",
        );
        filesystem.insert_str(
            path(
                "/prefix/share/doc/lilypond/html/Documentation/notation/absolute-octave-entry.html",
            ),
            r#"<html><!-- This file redirects to the location of a node or anchor -->
<head><title>Absolute octave entry (LilyPond Notation Reference)</title>
<meta http-equiv="Refresh" content="0; url=writing-pitches.html#absolute-octave-entry"></head>
<body lang="en" class="notation"></body></html>"#,
        );
        filesystem.insert_str(
            path("/prefix/share/doc/lilypond/html/Documentation/learning/tutorial.html"),
            r#"<html><head><title>1 Tutorial (LilyPond Learning Manual)</title></head>
<body lang="en" class="learning">
<div class="chapter" id="tutorial">
<h2 class="chapter">1 Tutorial</h2>
<p>This chapter gives a basic introduction to working with LilyPond.</p>
</div>
</body></html>"#,
        );
        Arc::new(filesystem)
    }

    fn built(filesystem: &Arc<MemoryFileSystem>) -> DocumentationIndex {
        built_with(filesystem, IndexLimits::DEFAULT)
    }

    fn built_with(filesystem: &Arc<MemoryFileSystem>, limits: IndexLimits) -> DocumentationIndex {
        let toolchain = Toolchain::from_parts(
            path("/prefix/bin/lilypond"),
            "2.26.0".parse().expect("a version"),
            path("/prefix/share/lilypond/2.26.0"),
            crate::capability::Capabilities::from_option_help(
                "Options supported by `ly:set-option':\n  crop (#f)  Generate cropped output.\n",
            )
            .expect("the listing is well formed"),
            crate::discovery::DiscoverySource::Path,
        );
        let report = DocumentationDiscovery::new()
            .with_filesystem(shared(filesystem))
            .discover(Some(&toolchain));
        let root = report
            .best_of(DocumentationFormat::Html)
            .expect("the HTML root");
        build_with_limits(filesystem.as_ref(), root, &CancellationToken::new(), limits)
            .expect("a built index")
    }

    #[test]
    fn one_entry_per_section_not_per_file() {
        let index = built(&tree());

        let links: Vec<_> = index.entries().iter().map(DocEntry::link).collect();
        assert_eq!(
            links,
            vec![
                "learning/tutorial.html#tutorial",
                "notation/writing-pitches.html#writing-pitches",
                "notation/writing-pitches.html#absolute-octave-entry",
            ],
            "the subsection is its own entry, and the stub is not one"
        );
        assert_eq!(index.version(), Some("2.26.0".parse().expect("a version")));
    }

    #[test]
    fn a_page_over_the_size_limit_is_skipped_unread() {
        let limits = IndexLimits {
            max_page_bytes: 200,
            ..IndexLimits::DEFAULT
        };
        let links: Vec<_> = built_with(&tree(), limits)
            .entries()
            .iter()
            .map(DocEntry::link)
            .collect();
        assert!(
            !links
                .iter()
                .any(|link| link.starts_with("notation/writing-pitches.html")),
            "the 800-byte content page is over the limit: {links:?}"
        );
    }

    #[test]
    fn indexing_stops_at_the_entry_and_text_limits() {
        let full = built(&tree()).entries().len();
        for limits in [
            IndexLimits {
                max_entries: 1,
                ..IndexLimits::DEFAULT
            },
            IndexLimits {
                max_text_bytes: 1,
                ..IndexLimits::DEFAULT
            },
        ] {
            let held = built_with(&tree(), limits).entries().len();
            assert!(held > 0 && held < full, "{limits:?}: {held} of {full}");
        }
    }

    #[test]
    fn a_stub_becomes_an_alias_pointing_at_the_entry_it_redirects_to() {
        let index = built(&tree());

        let alias = index
            .aliases()
            .iter()
            .find(|alias| alias.page == "notation/absolute-octave-entry.html")
            .expect("the stub is recorded");
        assert_eq!(alias.title, "Absolute octave entry");
        let entry = alias.entry.and_then(|entry| index.entry(entry));
        assert_eq!(
            entry.map(DocEntry::link).as_deref(),
            Some("notation/writing-pitches.html#absolute-octave-entry"),
            "the alias resolves to the section the stub redirects to"
        );
    }

    #[test]
    fn a_symbol_resolves_to_where_the_manual_indexes_it() {
        let index = built(&tree());

        let hits = index.resolve_symbol("\\fixed");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].kind, MatchKind::Symbol);
        assert_eq!(
            index.entry(hits[0].entry).map(DocEntry::link).as_deref(),
            Some("notation/writing-pitches.html#absolute-octave-entry")
        );
        assert!(
            index.resolve_symbol("\\thereisnosuchcommand").is_empty(),
            "an unknown symbol resolves to nothing, not to a guess"
        );
    }

    #[test]
    fn a_symbol_match_outranks_a_title_match_which_outranks_the_text() {
        let index = built(&tree());

        let kinds: Vec<_> = index
            .search(&DocQuery {
                text: "pitch".to_owned(),
                ..DocQuery::default()
            })
            .into_iter()
            .map(|hit| hit.kind)
            .collect();
        assert_eq!(
            kinds,
            vec![MatchKind::TitleSubstring, MatchKind::Text],
            "`Writing pitches` by title, `absolute octave entry` by its text"
        );

        let hits = index.search(&DocQuery {
            text: "octave changing mark".to_owned(),
            ..DocQuery::default()
        });
        assert_eq!(hits.first().map(|hit| hit.kind), Some(MatchKind::Symbol));
        assert_eq!(
            hits.first().and_then(|hit| hit.term.clone()).as_deref(),
            Some("octave changing mark"),
            "the term that matched is reported, so a result can say why it is there"
        );
    }

    #[test]
    fn a_query_can_be_restricted_to_one_manual_and_bounded() {
        let index = built(&tree());

        let everywhere = index.search(&DocQuery {
            text: "lilypond".to_owned(),
            ..DocQuery::default()
        });
        assert_eq!(everywhere.len(), 1, "only the Learning Manual says it");

        let elsewhere = index.search(&DocQuery {
            text: "lilypond".to_owned(),
            manual: Some("notation".to_owned()),
            ..DocQuery::default()
        });
        assert!(elsewhere.is_empty(), "restricted away");

        let bounded = index.search(&DocQuery {
            text: "pitch".to_owned(),
            limit: Some(1),
            ..DocQuery::default()
        });
        assert_eq!(bounded.len(), 1);
    }

    #[test]
    fn examples_and_references_travel_with_their_section() {
        let index = built(&tree());
        let entry = index
            .entries()
            .iter()
            .find(|entry| entry.anchor == "absolute-octave-entry")
            .expect("the subsection");

        assert_eq!(entry.examples, vec!["{\n  c'4\n}".to_owned()]);
        assert_eq!(
            entry.references,
            vec![Reference {
                name: "RelativeOctaveMusic".to_owned(),
                page: "internals/relativeoctavemusic.html".to_owned(),
            }]
        );
        let section = index
            .entries()
            .iter()
            .find(|entry| entry.anchor == "writing-pitches")
            .expect("the section");
        assert!(
            section.examples.is_empty() && section.references.is_empty(),
            "the subsection's example is not its parent's"
        );
    }

    #[test]
    fn a_link_locates_its_section_directly_or_through_its_stub() {
        let index = built(&tree());
        let link =
            |position: Option<usize>| position.and_then(|at| index.entry(at)).map(DocEntry::link);

        assert_eq!(
            link(index.locate("notation/writing-pitches.html", "absolute-octave-entry")).as_deref(),
            Some("notation/writing-pitches.html#absolute-octave-entry")
        );
        assert_eq!(
            link(index.locate("notation/writing-pitches.html", "")).as_deref(),
            Some("notation/writing-pitches.html#writing-pitches"),
            "no anchor is the page's first section"
        );
        assert_eq!(
            link(index.locate("notation/writing-pitches.html", "no-such-anchor")).as_deref(),
            Some("notation/writing-pitches.html#writing-pitches"),
            "an anchor that is not a section — an index anchor, say — is still on that page"
        );
        assert_eq!(
            link(index.locate("notation/absolute-octave-entry.html", "")).as_deref(),
            Some("notation/writing-pitches.html#absolute-octave-entry"),
            "a stub's page is the section it redirects to"
        );
        assert_eq!(
            index.locate("internals/relativeoctavemusic.html", ""),
            None,
            "a page the index does not cover is not guessed at"
        );
    }

    #[test]
    fn find_in_page_is_restricted_to_that_pages_sections() {
        let index = built(&tree());

        let on_page = index.search(&DocQuery {
            text: "lowercase".to_owned(),
            page: Some("notation/writing-pitches.html".to_owned()),
            ..DocQuery::default()
        });
        assert_eq!(on_page.len(), 1);
        assert!(index
            .search(&DocQuery {
                text: "lowercase".to_owned(),
                page: Some("learning/tutorial.html".to_owned()),
                ..DocQuery::default()
            })
            .is_empty());
    }

    #[test]
    fn a_manuals_contents_page_is_its_own_toc_or_its_top_node() {
        let filesystem = tree();
        let root = DocumentationDiscovery::new()
            .with_filesystem(shared(&filesystem))
            .with_configured_root(path("/prefix"))
            .discover(None)
            .best_of(DocumentationFormat::Html)
            .cloned()
            .expect("the HTML root");

        assert_eq!(
            contents_page(filesystem.as_ref(), &root, "notation").as_deref(),
            Some("notation/notation_toc.html")
        );
        assert_eq!(
            contents_page(filesystem.as_ref(), &root, "learning").as_deref(),
            Some("learning/index.html"),
            "the Music Glossary's shape: no _toc page, so the top node"
        );
        assert_eq!(contents_page(filesystem.as_ref(), &root, "usage"), None);
    }

    #[test]
    fn an_empty_query_matches_nothing_rather_than_everything() {
        let index = built(&tree());
        assert!(index
            .search(&DocQuery {
                text: "   ".to_owned(),
                ..DocQuery::default()
            })
            .is_empty());
    }

    #[test]
    fn a_snippet_shows_why_a_section_matched() {
        let index = built(&tree());
        let entry = index
            .entries()
            .iter()
            .find(|entry| entry.anchor == "absolute-octave-entry")
            .expect("the subsection");

        let around = entry.snippet("lowercase", 40);
        assert!(
            around.contains("lowercase"),
            "the excerpt is around the match: {around:?}"
        );
        assert!(around.starts_with("… "), "and says it is not the beginning");

        let start = entry.snippet("", 20);
        assert!(
            start.starts_with("A pitch name"),
            "no needle shows the start of the text, which is what a title match wants: {start:?}"
        );
        assert!(start.ends_with(" …"), "and says there is more");
    }

    #[test]
    fn an_info_tree_is_refused_rather_than_indexed_as_an_empty_html_one() {
        let filesystem = MemoryFileSystem::new();
        filesystem.insert_str(
            path("/prefix/share/info/lilypond-notation.info"),
            "This is lilypond-notation.info",
        );
        let filesystem = Arc::new(filesystem);
        let toolchain = Toolchain::from_parts(
            path("/prefix/bin/lilypond"),
            "2.26.0".parse().expect("a version"),
            path("/prefix/share/lilypond/2.26.0"),
            crate::capability::Capabilities::from_option_help(
                "Options supported by `ly:set-option':\n  crop (#f)  Generate cropped output.\n",
            )
            .expect("the listing is well formed"),
            crate::discovery::DiscoverySource::Path,
        );
        let report = DocumentationDiscovery::new()
            .with_filesystem(shared(&filesystem))
            .discover(Some(&toolchain));
        let root = report
            .best_of(DocumentationFormat::Info)
            .expect("the Info root");

        let error = build(filesystem.as_ref(), root, &CancellationToken::new())
            .expect_err("an Info tree cannot be indexed by this builder");
        assert!(matches!(error, ToolError::Refused { .. }));
    }

    #[test]
    fn a_cancelled_build_stops_and_says_so() {
        let filesystem = tree();
        let token = CancellationToken::new();
        token.cancel();

        let toolchain = Toolchain::from_parts(
            path("/prefix/bin/lilypond"),
            "2.26.0".parse().expect("a version"),
            path("/prefix/share/lilypond/2.26.0"),
            crate::capability::Capabilities::from_option_help(
                "Options supported by `ly:set-option':\n  crop (#f)  Generate cropped output.\n",
            )
            .expect("the listing is well formed"),
            crate::discovery::DiscoverySource::Path,
        );
        let report = DocumentationDiscovery::new()
            .with_filesystem(shared(&filesystem))
            .discover(Some(&toolchain));
        let root = report
            .best_of(DocumentationFormat::Html)
            .expect("the HTML root");

        let error = build(filesystem.as_ref(), root, &token).expect_err("cancelled");
        assert!(matches!(error, ToolError::Cancelled { .. }));
    }

    /// The environment variable naming a real unpacked documentation prefix.
    const REAL_PREFIX_VARIABLE: &str = "LILYFORGE_TEST_DOCUMENTATION_PREFIX";

    #[test]
    fn the_real_corpus_indexes_within_the_prompts_budget() {
        let Some(prefix) = std::env::var_os(REAL_PREFIX_VARIABLE) else {
            let mut stderr = std::io::stderr().lock();
            let _ = writeln!(
                stderr,
                "lilytool: SKIPPING — {REAL_PREFIX_VARIABLE} is not set, so the real-corpus index \
                 test does nothing."
            );
            return;
        };
        let prefix = path(prefix.to_str().expect("valid UTF-8"));
        let toolchain = Toolchain::from_parts(
            prefix.join("bin/lilypond").expect("a valid join"),
            "2.26.0".parse().expect("a version"),
            prefix.join("share/lilypond/2.26.0").expect("a valid join"),
            crate::capability::Capabilities::from_option_help(
                "Options supported by `ly:set-option':\n  crop (#f)  Generate cropped output.\n",
            )
            .expect("the listing is well formed"),
            crate::discovery::DiscoverySource::Path,
        );
        let discovery = DocumentationDiscovery::new();
        let report = discovery.discover(Some(&toolchain));
        let root = report
            .best_of(DocumentationFormat::Html)
            .expect("the real HTML root");

        let started = std::time::Instant::now();
        let index = build(
            &lilycore::vfs::OsFileSystem,
            root,
            &CancellationToken::new(),
        )
        .expect("a built index");
        let build_time = started.elapsed();

        // The route: a command under the cursor.
        let started = std::time::Instant::now();
        let fixed = index.resolve_symbol("\\fixed");
        let symbol_time = started.elapsed();

        // The full-text route, whose target is < 100 ms p95 for initial results.
        let started = std::time::Instant::now();
        let hits = index.search(&DocQuery {
            text: "polyphony".to_owned(),
            limit: Some(50),
            ..DocQuery::default()
        });
        let search_time = started.elapsed();

        let mut stderr = std::io::stderr().lock();
        let _ = writeln!(
            stderr,
            "lilytool: index — {} entries, {} aliases, {} symbols, {} KiB of text, built in \
             {build_time:?}; symbol lookup {symbol_time:?}, full-text {search_time:?} for {} hits",
            index.entries().len(),
            index.aliases().len(),
            index.symbol_count(),
            index.text_bytes() / 1024,
            hits.len()
        );

        assert!(
            !fixed.is_empty(),
            "the Notation Reference indexes \\fixed, and this is the route F1 takes"
        );
        assert!(!hits.is_empty(), "the manuals discuss polyphony");
        assert_eq!(
            index
                .entries()
                .iter()
                .map(|entry| entry.examples.len())
                .sum::<usize>(),
            1682,
            "every verbatim example the reader finds reaches an entry"
        );
        assert_eq!(
            index
                .entries()
                .iter()
                .map(|entry| entry.references.len())
                .sum::<usize>(),
            516,
            "and so does every Internals Reference link"
        );
        assert_eq!(
            index
                .locate("notation/absolute-octave-entry.html", "")
                .and_then(|at| index.entry(at))
                .map(DocEntry::link)
                .as_deref(),
            Some("notation/writing-pitches.html#absolute-octave-entry"),
            "a real stub locates the section it redirects to"
        );
        assert!(
            symbol_time < std::time::Duration::from_millis(50),
            "the warm symbol lookup budget is 50 ms p95: {symbol_time:?}"
        );
        assert!(
            search_time < std::time::Duration::from_millis(100),
            "the full-text budget is 100 ms p95: {search_time:?}"
        );
    }
}
