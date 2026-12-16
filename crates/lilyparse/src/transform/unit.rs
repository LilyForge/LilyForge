// SPDX-License-Identifier: MIT OR Apache-2.0

//! Gathering the documents a transformation reads: the entry document and everything it
//! includes, through callbacks the caller owns — this crate still touches no filesystem.

use std::collections::{BTreeMap, VecDeque};

use serde::{Deserialize, Serialize};

use super::TransformDocument;
use crate::ast::{AstNode, IncludeDirective};
use crate::builtins::{BuiltinDb, BuiltinDbVersion};
use crate::syntax::SyntaxKind;

/// The most documents one unit is followed to.
const MAX_DOCUMENTS: usize = 256;

/// How [`collect_documents`] reaches the caller's storage.
pub struct UnitSource<'a> {
    /// The document's text, or `None` when it cannot be read.
    pub read: &'a dyn Fn(&str) -> Option<String>,
    /// Where an `\include` leads: called with the unit's entry, the document the include is
    /// written in and the path written. [`resolve_include_path`] is the policy every surface uses.
    pub resolve: &'a dyn Fn(&str, &str, &str) -> Option<String>,
    /// Whether the project owns a document.
    pub owned: &'a dyn Fn(&str) -> bool,
}

impl std::fmt::Debug for UnitSource<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("UnitSource").finish_non_exhaustive()
    }
}

/// Every document reachable from `roots` through includes, the roots first and in order. The
/// first root that can be read is the unit's entry, the one includes are also resolved against.
///
/// A root that cannot be read is left out, so the caller can tell by comparing keys; an include
/// that cannot be resolved or read stays unresolved in [`TransformDocument::includes`], and the
/// keys it named that did not exist are in [`TransformDocument::absent_includes`].
#[must_use]
pub fn collect_documents(
    roots: &[&str],
    source: &UnitSource<'_>,
    db: &BuiltinDb,
) -> Vec<TransformDocument> {
    let mut documents: Vec<TransformDocument> = Vec::new();
    let mut index: BTreeMap<String, usize> = BTreeMap::new();
    let mut queue: VecDeque<usize> = VecDeque::new();
    for root in roots {
        if index.contains_key(*root) {
            continue;
        }
        if let Some(text) = (source.read)(root) {
            index.insert((*root).to_owned(), documents.len());
            queue.push_back(documents.len());
            documents.push(TransformDocument {
                key: (*root).to_owned(),
                text,
                project_owned: (source.owned)(root),
                includes: BTreeMap::new(),
                absent_includes: Vec::new(),
            });
        }
    }
    while let Some(current) = queue.pop_front() {
        let parsed = {
            let text = lilycore::text::Text::from_str(&documents[current].text).unwrap_or_default();
            crate::parser::parse_with_builtins(&text, Some(db)).syntax()
        };
        let key = documents[current].key.clone();
        for node in parsed
            .descendants()
            .filter(|node| node.kind() == SyntaxKind::IncludeStmt)
        {
            let Some(path) = IncludeDirective::cast(node.clone())
                .and_then(|directive| directive.path())
                .map(|path| path.value())
            else {
                continue;
            };
            let entry = documents[0].key.clone();
            let Some(target) = (source.resolve)(&entry, &key, &path) else {
                continue;
            };
            // The candidates tried before the one chosen did not exist; were one to appear, the
            // include would lead there instead, so the unit depends on their absence too.
            for shadowing in include_candidates(&key, &path, Some(&entry))
                .into_iter()
                .take_while(|candidate| *candidate != target)
            {
                note_absent(&mut documents[current], shadowing);
            }
            let target_index = if let Some(existing) = index.get(&target) {
                *existing
            } else {
                if documents.len() >= MAX_DOCUMENTS {
                    continue;
                }
                let Some(text) = (source.read)(&target) else {
                    note_absent(&mut documents[current], target);
                    continue;
                };
                let new_index = documents.len();
                index.insert(target.clone(), new_index);
                queue.push_back(new_index);
                documents.push(TransformDocument {
                    project_owned: (source.owned)(&target),
                    key: target,
                    text,
                    includes: BTreeMap::new(),
                    absent_includes: Vec::new(),
                });
                new_index
            };
            documents[current]
                .includes
                .insert(node.text_range().start(), target_index);
        }
    }
    documents
}

fn note_absent(document: &mut TransformDocument, key: String) {
    if !document.absent_includes.contains(&key) {
        document.absent_includes.push(key);
    }
}

/// The compilation unit a transformation of `target` reads: the unit of the first candidate
/// entry point that includes `target`, or `target`'s own when none does. Returns the documents,
/// the entry's index among them (always `0`) and `target`'s index; `None` when `target` cannot be
/// read.
///
/// Every surface — the CLI, the bridge, the language server — gathers a unit through this, so
/// they agree on which file a transformation's durations, note-name language and LilyPond version
/// come from. A file included by `main.ly` is read as part of `main.ly`'s unit, not as a document
/// of its own.
#[must_use]
pub fn collect_unit(
    candidates: &[&str],
    target: &str,
    source: &UnitSource<'_>,
    db: &BuiltinDb,
) -> Option<(Vec<TransformDocument>, usize)> {
    candidates
        .iter()
        .filter(|candidate| **candidate != target)
        .map(|candidate| collect_documents(&[candidate], source, db))
        .chain(std::iter::once_with(|| {
            collect_documents(&[target], source, db)
        }))
        .find_map(|documents| {
            let index = documents
                .iter()
                .position(|document| document.key == target)?;
            Some((documents, index))
        })
}

/// Where `\include "include"`, written in the document `from`, may lead, in the order
/// [`resolve_include_path`] tries them: beside `from`, then beside the unit's `entry` (the
/// directory LilyPond is run from). Empty when the keys are not absolute paths.
#[must_use]
pub fn include_candidates(from: &str, include: &str, entry: Option<&str>) -> Vec<String> {
    let beside = |document: &str| -> Option<String> {
        let directory = lilycore::vfs::VfsPath::new(document).ok()?.parent()?;
        Some(directory.join(include).ok()?.as_str().to_owned())
    };
    let mut candidates: Vec<String> = beside(from).into_iter().collect();
    if let Some(from_entry) = entry.and_then(beside) {
        if !candidates.contains(&from_entry) {
            candidates.push(from_entry);
        }
    }
    candidates
}

/// Where `\include "include"`, written in the document `from`, leads: beside `from` when a file
/// is there, else beside the unit's `entry` (the directory LilyPond is run from), else beside
/// `from` — the path a new include would be created at. `exists` answers for the caller's
/// storage, including buffers not yet saved. Keys are absolute paths.
#[must_use]
pub fn resolve_include_path(
    from: &str,
    include: &str,
    entry: Option<&str>,
    exists: &dyn Fn(&str) -> bool,
) -> Option<String> {
    let candidates = include_candidates(from, include, entry);
    candidates
        .iter()
        .find(|candidate| exists(candidate))
        .or_else(|| candidates.first())
        .cloned()
}

/// Where a transformation's LilyPond version came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DatabaseSource {
    /// The `\version` of the compilation unit's entry document.
    EntryDirective,
    /// The entry has no `\version`; the LilyPond installation that would build it.
    Toolchain,
    /// Neither is known; the newest release this build embeds.
    NewestEmbedded,
}

/// The builtin database a transformation is planned with, and how it was chosen.
#[derive(Debug, Clone, Copy)]
pub struct DatabaseSelection {
    /// The database.
    pub db: &'static BuiltinDb,
    /// Where the wanted version came from.
    pub source: DatabaseSource,
    /// The version wanted, when one was named.
    pub requested: Option<BuiltinDbVersion>,
}

impl DatabaseSelection {
    /// Whether the database is exactly the release wanted. `false` means the nearest embedded
    /// release answers instead — an approximation to show, not to hide.
    #[must_use]
    pub fn exact(&self) -> bool {
        self.requested
            .is_none_or(|requested| requested == self.db.version())
    }

    /// The serialisable account of this selection.
    #[must_use]
    pub fn report(&self) -> DatabaseReport {
        DatabaseReport {
            version: self.db.version().to_string(),
            requested: self.requested.map(|version| version.to_string()),
            source: self.source,
            exact: self.exact(),
        }
    }
}

/// Which LilyPond release a plan's semantics are read against, as reported with every plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseReport {
    /// The embedded release used.
    pub version: String,
    /// The release wanted, when one was named.
    pub requested: Option<String>,
    /// Where the wanted release came from.
    pub source: DatabaseSource,
    /// Whether the release used is the release wanted.
    pub exact: bool,
}

/// The `\version` a document declares, when it declares one this crate can read.
#[must_use]
pub fn declared_version(text: &str) -> Option<BuiltinDbVersion> {
    let newest = newest_embedded();
    let text = lilycore::text::Text::from_str(text).ok()?;
    let parsed = crate::parser::parse_with_builtins(&text, newest);
    crate::directives::scan_directives(&parsed)
        .version
        .and_then(|directive| BuiltinDbVersion::parse(directive.version.as_str()))
}

/// The newest release this build embeds.
#[must_use]
pub fn newest_embedded() -> Option<&'static BuiltinDb> {
    BuiltinDb::for_version(BuiltinDbVersion::new(u16::MAX, u16::MAX, u16::MAX))
}

/// Choose the database for a compilation unit whose entry document's text is `entry_text`:
/// its `\version`; else `toolchain`, asked only then, for the version of the LilyPond that would
/// build it; else the newest embedded release. `None` only when this build embeds no database.
///
/// The one policy the CLI, the bridge and the language server share, so a transformation's
/// semantics never depend on which surface asked for it — and never on whether the *edited* file,
/// as opposed to its unit's entry, happens to declare a version.
#[must_use]
pub fn select_database(
    entry_text: &str,
    toolchain: &dyn Fn() -> Option<BuiltinDbVersion>,
) -> Option<DatabaseSelection> {
    let (requested, source) = match declared_version(entry_text) {
        Some(version) => (Some(version), DatabaseSource::EntryDirective),
        None => match toolchain() {
            Some(version) => (Some(version), DatabaseSource::Toolchain),
            None => (None, DatabaseSource::NewestEmbedded),
        },
    };
    let db = match requested {
        Some(version) => BuiltinDb::for_version(version)?,
        None => newest_embedded()?,
    };
    Some(DatabaseSelection {
        db,
        source,
        requested,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::builtins::BuiltinDbVersion;

    #[test]
    fn includes_are_followed_once_and_recorded_where_they_are_written() {
        let files: BTreeMap<&str, &str> = [
            (
                "main.ly",
                "\\include \"a.ily\"\n\\include \"missing.ily\"\n{ \\a }\n",
            ),
            ("a.ily", "\\include \"b.ily\"\na = { c }\n"),
            ("b.ily", "\\include \"a.ily\"\nb = { d }\n"),
        ]
        .into_iter()
        .collect();
        let read = |key: &str| files.get(key).map(|text| (*text).to_owned());
        let resolve = |_: &str, _: &str, path: &str| Some(path.to_owned());
        let owned = |key: &str| key != "b.ily";
        let db = BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).unwrap();
        let documents = collect_documents(
            &["main.ly"],
            &UnitSource {
                read: &read,
                resolve: &resolve,
                owned: &owned,
            },
            db,
        );
        let keys: Vec<&str> = documents
            .iter()
            .map(|document| document.key.as_str())
            .collect();
        assert_eq!(keys, ["main.ly", "a.ily", "b.ily"]);
        assert_eq!(
            documents[0].includes.len(),
            1,
            "the missing include stays unresolved"
        );
        assert_eq!(
            documents[0].absent_includes,
            ["missing.ily"],
            "and the unit records that it depends on its absence"
        );
        assert_eq!(
            documents[0].includes.values().copied().collect::<Vec<_>>(),
            [1]
        );
        assert_eq!(
            documents[2].includes.values().copied().collect::<Vec<_>>(),
            [1],
            "a cycle points back, it does not duplicate"
        );
        assert!(documents[1].project_owned);
        assert!(!documents[2].project_owned);
    }

    #[test]
    fn an_included_file_is_read_in_its_entrys_unit_and_version() {
        let files: BTreeMap<&str, &str> = [
            (
                "main.ly",
                "\\version \"2.24.4\"\n\\include \"violin.ily\"\n",
            ),
            ("other.ly", "\\version \"2.26.0\"\n{ c }\n"),
            ("violin.ily", "violin = { c'4 d' e' f' }\n"),
        ]
        .into_iter()
        .collect();
        let read = |key: &str| files.get(key).map(|text| (*text).to_owned());
        let resolve = |_: &str, _: &str, path: &str| Some(path.to_owned());
        let owned = |_: &str| true;
        let source = UnitSource {
            read: &read,
            resolve: &resolve,
            owned: &owned,
        };
        let db = newest_embedded().unwrap();
        let (documents, target) =
            collect_unit(&["other.ly", "main.ly"], "violin.ily", &source, db).unwrap();
        assert_eq!(
            documents[0].key, "main.ly",
            "the first entry that reaches it"
        );
        assert_eq!(documents[target].key, "violin.ily");

        let asked = std::cell::Cell::new(false);
        let toolchain = || {
            asked.set(true);
            Some(BuiltinDbVersion::new(2, 26, 0))
        };
        let selection = select_database(&documents[0].text, &toolchain).unwrap();
        assert_eq!(selection.source, DatabaseSource::EntryDirective);
        assert_eq!(selection.db.version(), BuiltinDbVersion::new(2, 24, 4));
        assert!(selection.exact());
        assert!(
            !asked.get(),
            "the toolchain is not consulted when the entry names a version"
        );

        // The file alone has no `\version`: the toolchain is next, then the newest embedded.
        let (alone, _) = collect_unit(&[], "violin.ily", &source, db).unwrap();
        assert_eq!(alone[0].key, "violin.ily");
        let selection = select_database(&alone[0].text, &toolchain).unwrap();
        assert_eq!(selection.source, DatabaseSource::Toolchain);
        let selection = select_database(&alone[0].text, &|| None).unwrap();
        assert_eq!(selection.source, DatabaseSource::NewestEmbedded);
        assert_eq!(selection.db.version(), db.version());
    }

    #[test]
    fn a_version_no_database_matches_is_an_approximation_that_says_so() {
        let selection = select_database("\\version \"2.20.0\"\n{ c }\n", &|| None).unwrap();
        assert_eq!(selection.source, DatabaseSource::EntryDirective);
        assert!(!selection.exact());
        let report = selection.report();
        assert_eq!(report.requested.as_deref(), Some("2.20.0"));
        assert_ne!(report.version, "2.20.0");
        assert!(!report.exact);
    }
}
