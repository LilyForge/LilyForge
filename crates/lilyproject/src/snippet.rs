// SPDX-License-Identifier: MIT OR Apache-2.0

//! Versioned, scoped LilyPond snippets (`docs/SNIPPETS.md`).
//!
//! Snippets are inert text templates using Monaco's placeholder notation. This module owns their
//! portable JSON format, validation, precedence and atomic persistence. It never evaluates a body
//! and never parses it as Scheme or LilyPond merely to display it.

use std::collections::{BTreeMap, BTreeSet};

use lilycore::config::write_atomic;
use lilycore::vfs::VfsPath;
use lilytool::{LilyPondVersion, VersionRequirement};
use serde::{Deserialize, Serialize};

/// The current portable snippet-file schema.
pub const SNIPPET_SCHEMA_VERSION: u32 = 1;
/// Maximum UTF-8 size of one snippet body.
pub const MAX_SNIPPET_BODY_BYTES: usize = 64 * 1024;
/// Maximum snippets accepted in one scope file.
pub const MAX_SNIPPETS_PER_FILE: usize = 10_000;
const MAX_BROKEN_SIBLINGS: usize = 5;

/// A stable snippet identity. The same id in a higher-precedence scope overrides the lower one.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SnippetId(String);

impl SnippetId {
    /// Construct and validate an id.
    ///
    /// # Errors
    ///
    /// Returns [`SnippetError::InvalidId`] when `value` is empty or contains anything other than
    /// ASCII letters, digits, `.`, `_` or `-`.
    pub fn new(value: impl Into<String>) -> Result<Self, SnippetError> {
        let value = value.into();
        if value.is_empty()
            || !value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        {
            return Err(SnippetError::InvalidId { value });
        }
        Ok(Self(value))
    }

    /// The wire/file spelling.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for SnippetId {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Where a snippet definition lives, in ascending override precedence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SnippetScope {
    /// Shipped with LilyForge and read-only.
    Builtin,
    /// Shared by the current user across projects.
    User,
    /// Shared by projects in one workspace.
    Workspace,
    /// Owned by one project.
    Project,
}

impl SnippetScope {
    /// Higher values override lower values for the same [`SnippetId`].
    #[must_use]
    pub const fn precedence(self) -> u8 {
        match self {
            Self::Builtin => 0,
            Self::User => 1,
            Self::Workspace => 2,
            Self::Project => 3,
        }
    }

    /// Whether the scope is persisted and editable.
    #[must_use]
    pub const fn is_editable(self) -> bool {
        !matches!(self, Self::Builtin)
    }
}

/// A LilyPond lexical/semantic mode in which a snippet is useful.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SnippetMode {
    /// Note and music expressions.
    Music,
    /// `\markup` expressions.
    Markup,
    /// `\lyricmode` expressions.
    Lyrics,
    /// `\chordmode` expressions.
    Chordmode,
    /// Embedded Scheme.
    Scheme,
    /// File-level definitions and blocks.
    TopLevel,
}

/// Task-oriented Quick Insert grouping, carried by data rather than UI callbacks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum QuickInsertGroup {
    /// Articulations and dynamic marks.
    ArticulationsDynamics,
    /// Hairpins, slurs and common spanners.
    Spanners,
    /// Clefs, keys, time signatures and tuplets.
    Structure,
    /// Lyrics, chords and markup scaffolds.
    Text,
    /// Context and voice scaffolds.
    ContextsVoices,
    /// Layout and override scaffolds.
    LayoutOverrides,
}

/// Optional authoring surface to offer beside insertion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SnippetFollowUp {
    /// Open the version-aware grob/property catalogue.
    Catalog,
    /// Open the verified Override Generator after the user selects a grob.
    OverrideGenerator,
}

/// One inert snippet template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Snippet {
    /// Stable identity used for override precedence.
    pub id: SnippetId,
    /// Human-facing title.
    pub title: String,
    /// One-sentence purpose.
    pub description: String,
    /// Search/filter terms.
    #[serde(default)]
    pub tags: BTreeSet<String>,
    /// Monaco-compatible snippet body.
    pub body: String,
    /// Modes in which the snippet applies. Empty is invalid.
    pub modes: BTreeSet<SnippetMode>,
    /// Optional `newest`, exact or minimum LilyPond release requirement.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub lilypond_version: Option<String>,
    /// A disabled higher-scope entry still overrides the lower definition without deleting it.
    #[serde(default = "enabled_by_default")]
    pub enabled: bool,
    /// Task-oriented Quick Insert groups.
    #[serde(default)]
    pub quick_insert: BTreeSet<QuickInsertGroup>,
    /// Optional catalogue/override handoff.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub follow_up: Option<SnippetFollowUp>,
}

const fn enabled_by_default() -> bool {
    true
}

/// One portable, human-readable snippet file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SnippetFile {
    /// Format version. Only [`SNIPPET_SCHEMA_VERSION`] is accepted.
    pub schema_version: u32,
    /// Definitions in stable display order.
    pub snippets: Vec<Snippet>,
}

impl Default for SnippetFile {
    fn default() -> Self {
        Self {
            schema_version: SNIPPET_SCHEMA_VERSION,
            snippets: Vec::new(),
        }
    }
}

/// One validation problem with an actionable field and optional byte offset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct SnippetProblem {
    /// The snippet involved, if the problem is not file-wide.
    pub snippet_id: Option<String>,
    /// JSON/model field that is invalid.
    pub field: String,
    /// UTF-8 byte offset inside the field, when applicable.
    pub offset: Option<usize>,
    /// Explanation and next step.
    pub message: String,
}

/// Failures that prevent a snippet operation.
#[derive(Debug, thiserror::Error)]
pub enum SnippetError {
    /// A stable id is syntactically invalid.
    #[error("`{value}` is not a snippet id; use ASCII letters, digits, `.`, `_` or `-`")]
    InvalidId {
        /// The refused spelling.
        value: String,
    },
    /// The JSON is malformed.
    #[error("invalid snippet JSON at line {line}, column {column}: {message}")]
    MalformedJson {
        /// One-based line.
        line: usize,
        /// One-based column.
        column: usize,
        /// Parser explanation.
        message: String,
    },
    /// The document parsed but violates the snippet contract.
    #[error("the snippet document has {count} validation problem(s)")]
    InvalidDocument {
        /// Every problem, so one repair pass can fix the whole file.
        problems: Vec<SnippetProblem>,
        /// Cached count for concise display and structured matching.
        count: usize,
    },
    /// A create/import would collide inside one target scope.
    #[error("snippet conflict in {scope:?}: {message}")]
    Conflict {
        /// Target scope.
        scope: SnippetScope,
        /// Whether the conflict is by id or title and which value collided.
        message: String,
    },
    /// A builtin snippet was targeted by a mutating operation.
    #[error("builtin snippets are read-only; copy the snippet to an editable scope first")]
    BuiltinReadOnly,
    /// A snippet id was not present in the requested scope.
    #[error("no snippet named `{id}` exists in {scope:?}")]
    NotFound {
        /// Requested id.
        id: SnippetId,
        /// Requested scope.
        scope: SnippetScope,
    },
    /// The scope file was written by a newer LilyForge. It is left exactly as it is.
    #[error(
        "{path} was written by a newer LilyForge (format {found}; this one reads {supported}), so it \
         is neither read nor changed; update LilyForge to use it"
    )]
    NewerFormat {
        /// File involved.
        path: VfsPath,
        /// The version the file names.
        found: u64,
        /// The version this build reads.
        supported: u32,
    },
    /// The scope file could not be read or written.
    #[error("cannot {operation} the snippet file at {path}: {source}")]
    Io {
        /// `read`, `write`, `rename`, or `create directory`.
        operation: &'static str,
        /// File involved.
        path: VfsPath,
        /// Operating-system error.
        #[source]
        source: std::io::Error,
    },
}

/// Result of loading one editable scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedSnippetFile {
    /// Valid content, or an empty file after recovery.
    pub file: SnippetFile,
    /// Where the invalid original was preserved, if recovery was necessary; for a file of a newer
    /// LilyForge, where it still is.
    pub recovered_from: Option<VfsPath>,
    /// Exact reason the original could not be used.
    pub recovery_problem: Option<String>,
}

/// One tab stop found while previewing a body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct SnippetTabstop {
    /// Monaco tab-stop index. Zero is the final cursor.
    pub index: u32,
    /// Default text or first choice, if the placeholder carries one.
    pub default: Option<String>,
    /// Number of occurrences in the body.
    pub occurrences: usize,
}

/// Exact text produced by rendering a snippet plus its navigation order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct SnippetPreview {
    /// Text after defaults/values are substituted and snippet escapes are resolved.
    pub text: String,
    /// Tab stops sorted with `$0` last.
    pub tabstops: Vec<SnippetTabstop>,
}

/// One definition with its precedence state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnippetDefinition {
    /// Definition.
    pub snippet: Snippet,
    /// Owning scope.
    pub scope: SnippetScope,
    /// Whether this is the highest-precedence definition of its id.
    pub effective: bool,
    /// Higher scope that shadows it, when it is not effective.
    pub shadowed_by: Option<SnippetScope>,
}

/// Resolved snippet collection over all four scopes.
#[derive(Debug, Clone, Default)]
pub struct SnippetRegistry {
    definitions: Vec<SnippetDefinition>,
}

/// Search/filter request over effective snippets.
#[derive(Debug, Clone, Default)]
pub struct SnippetQuery {
    /// Case-insensitive text over title, description, id and tags.
    pub text: Option<String>,
    /// Required tag.
    pub tag: Option<String>,
    /// Required mode.
    pub mode: Option<SnippetMode>,
    /// Required owning scope.
    pub scope: Option<SnippetScope>,
    /// Active LilyPond release for compatibility filtering.
    pub lilypond_version: Option<LilyPondVersion>,
    /// Include disabled effective definitions.
    pub include_disabled: bool,
    /// Include shadowed definitions as well as effective ones.
    pub include_shadowed: bool,
}

impl SnippetFile {
    /// Parse and validate portable JSON without mutating any file.
    ///
    /// # Errors
    ///
    /// [`SnippetError::MalformedJson`] or [`SnippetError::InvalidDocument`].
    pub fn parse(text: &str) -> Result<Self, SnippetError> {
        let file: Self =
            serde_json::from_str(text).map_err(|error| SnippetError::MalformedJson {
                line: error.line(),
                column: error.column(),
                message: error.to_string(),
            })?;
        file.validate()?;
        Ok(file)
    }

    /// Validate schema, fields, conflicts, version requirements and placeholders.
    ///
    /// # Errors
    ///
    /// [`SnippetError::InvalidDocument`] carrying every problem.
    pub fn validate(&self) -> Result<(), SnippetError> {
        let mut problems = Vec::new();
        if self.schema_version != SNIPPET_SCHEMA_VERSION {
            problems.push(problem(
                None,
                "schema-version",
                None,
                format!(
                    "schema version {} is unsupported; this LilyForge accepts {}",
                    self.schema_version, SNIPPET_SCHEMA_VERSION
                ),
            ));
        }
        if self.snippets.len() > MAX_SNIPPETS_PER_FILE {
            problems.push(problem(
                None,
                "snippets",
                None,
                format!("at most {MAX_SNIPPETS_PER_FILE} snippets are accepted in one file"),
            ));
        }

        let mut ids = BTreeSet::new();
        let mut titles = BTreeSet::new();
        for snippet in &self.snippets {
            let id = snippet.id.as_str();
            if !ids.insert(id.to_owned()) {
                problems.push(problem(
                    Some(id),
                    "id",
                    None,
                    format!("duplicate id `{id}` in the same scope"),
                ));
            }
            let title_key = snippet.title.trim().to_lowercase();
            if !title_key.is_empty() && !titles.insert(title_key) {
                problems.push(problem(
                    Some(id),
                    "title",
                    None,
                    format!(
                        "duplicate title `{}` in the same scope",
                        snippet.title.trim()
                    ),
                ));
            }
            validate_snippet(snippet, &mut problems);
        }

        if problems.is_empty() {
            Ok(())
        } else {
            let count = problems.len();
            Err(SnippetError::InvalidDocument { problems, count })
        }
    }

    /// Render this file as stable, pretty portable JSON.
    ///
    /// # Errors
    ///
    /// Propagates validation problems. Serialisation cannot fail for this data model.
    pub fn to_portable_json(&self) -> Result<String, SnippetError> {
        self.validate()?;
        Ok(serde_json::to_string_pretty(self).unwrap_or_else(|_| {
            format!("{{\n  \"schema-version\": {SNIPPET_SCHEMA_VERSION},\n  \"snippets\": []\n}}")
        }))
    }

    /// Insert a new definition, refusing id and title conflicts.
    ///
    /// # Errors
    ///
    /// [`SnippetError::Conflict`] or validation errors.
    pub fn create(&mut self, scope: SnippetScope, snippet: Snippet) -> Result<(), SnippetError> {
        ensure_editable(scope)?;
        detect_conflict(&self.snippets, &snippet, None, scope)?;
        let mut candidate = self.clone();
        candidate.snippets.push(snippet);
        candidate.validate()?;
        *self = candidate;
        Ok(())
    }

    /// Replace one definition without changing its list position.
    ///
    /// # Errors
    ///
    /// [`SnippetError::NotFound`], [`SnippetError::Conflict`] or validation errors.
    pub fn update(
        &mut self,
        scope: SnippetScope,
        original: &SnippetId,
        snippet: Snippet,
    ) -> Result<(), SnippetError> {
        ensure_editable(scope)?;
        let index = self
            .snippets
            .iter()
            .position(|candidate| &candidate.id == original)
            .ok_or_else(|| SnippetError::NotFound {
                id: original.clone(),
                scope,
            })?;
        detect_conflict(&self.snippets, &snippet, Some(index), scope)?;
        let mut candidate = self.clone();
        candidate.snippets[index] = snippet;
        candidate.validate()?;
        *self = candidate;
        Ok(())
    }

    /// Delete one editable definition.
    ///
    /// # Errors
    ///
    /// [`SnippetError::NotFound`] or [`SnippetError::BuiltinReadOnly`].
    pub fn delete(&mut self, scope: SnippetScope, id: &SnippetId) -> Result<Snippet, SnippetError> {
        ensure_editable(scope)?;
        let index = self
            .snippets
            .iter()
            .position(|candidate| &candidate.id == id)
            .ok_or_else(|| SnippetError::NotFound {
                id: id.clone(),
                scope,
            })?;
        Ok(self.snippets.remove(index))
    }

    /// Merge portable snippets into this scope.
    ///
    /// `replace` is explicit: without it any id or title collision refuses the whole operation and
    /// leaves `self` unchanged. With it, an id collision replaces that id, while a title collision
    /// belonging to a different id remains an error.
    ///
    /// # Errors
    ///
    /// Conflict or validation failure; `self` is unchanged.
    pub fn import(
        &mut self,
        scope: SnippetScope,
        incoming: &SnippetFile,
        replace: bool,
    ) -> Result<usize, SnippetError> {
        ensure_editable(scope)?;
        incoming.validate()?;
        let mut candidate = self.clone();
        for snippet in &incoming.snippets {
            if let Some(index) = candidate
                .snippets
                .iter()
                .position(|current| current.id == snippet.id)
            {
                if !replace {
                    return Err(SnippetError::Conflict {
                        scope,
                        message: format!("id `{}` already exists", snippet.id),
                    });
                }
                detect_conflict(&candidate.snippets, snippet, Some(index), scope)?;
                candidate.snippets[index] = snippet.clone();
            } else {
                detect_conflict(&candidate.snippets, snippet, None, scope)?;
                candidate.snippets.push(snippet.clone());
            }
        }
        candidate.validate()?;
        *self = candidate;
        Ok(incoming.snippets.len())
    }

    /// Select definitions for portable export.
    ///
    /// An empty `ids` set exports all definitions.
    #[must_use]
    pub fn export(&self, ids: &BTreeSet<SnippetId>) -> Self {
        Self {
            schema_version: SNIPPET_SCHEMA_VERSION,
            snippets: self
                .snippets
                .iter()
                .filter(|snippet| ids.is_empty() || ids.contains(&snippet.id))
                .cloned()
                .collect(),
        }
    }
}

impl SnippetRegistry {
    /// Resolve four scope files, always including LilyForge's builtins.
    #[must_use]
    pub fn resolve(user: SnippetFile, workspace: SnippetFile, project: SnippetFile) -> Self {
        let layers = [
            (SnippetScope::Builtin, builtin_snippets()),
            (SnippetScope::User, user),
            (SnippetScope::Workspace, workspace),
            (SnippetScope::Project, project),
        ];
        let mut winner = BTreeMap::<SnippetId, SnippetScope>::new();
        for (scope, file) in &layers {
            for snippet in &file.snippets {
                winner.insert(snippet.id.clone(), *scope);
            }
        }
        let mut definitions = Vec::new();
        for (scope, file) in layers {
            for snippet in file.snippets {
                let shadowed_by = winner
                    .get(&snippet.id)
                    .copied()
                    .filter(|winner_scope| *winner_scope != scope);
                definitions.push(SnippetDefinition {
                    snippet,
                    scope,
                    effective: shadowed_by.is_none(),
                    shadowed_by,
                });
            }
        }
        Self { definitions }
    }

    /// Every definition, including shadowed and disabled ones.
    #[must_use]
    pub fn definitions(&self) -> &[SnippetDefinition] {
        &self.definitions
    }

    /// Effective definitions matching `query`, in stable scope/file order.
    #[must_use]
    pub fn search(&self, query: &SnippetQuery) -> Vec<&SnippetDefinition> {
        let needle = query
            .text
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_lowercase);
        self.definitions
            .iter()
            .filter(|definition| query.include_shadowed || definition.effective)
            .filter(|definition| query.include_disabled || definition.snippet.enabled)
            .filter(|definition| query.scope.is_none_or(|scope| definition.scope == scope))
            .filter(|definition| {
                query
                    .mode
                    .is_none_or(|mode| definition.snippet.modes.contains(&mode))
            })
            .filter(|definition| {
                query.tag.as_ref().is_none_or(|tag| {
                    definition
                        .snippet
                        .tags
                        .iter()
                        .any(|candidate| candidate.eq_ignore_ascii_case(tag))
                })
            })
            .filter(|definition| {
                query.lilypond_version.is_none_or(|version| {
                    definition
                        .snippet
                        .lilypond_version
                        .as_deref()
                        .and_then(|requirement| requirement.parse::<VersionRequirement>().ok())
                        .is_none_or(|requirement| requirement.is_satisfied_by(version))
                })
            })
            .filter(|definition| {
                needle.as_ref().is_none_or(|needle| {
                    let snippet = &definition.snippet;
                    snippet.id.as_str().to_lowercase().contains(needle)
                        || snippet.title.to_lowercase().contains(needle)
                        || snippet.description.to_lowercase().contains(needle)
                        || snippet
                            .tags
                            .iter()
                            .any(|tag| tag.to_lowercase().contains(needle))
                })
            })
            .collect()
    }

    /// Effective definition of `id`, including a disabled override.
    #[must_use]
    pub fn effective(&self, id: &SnippetId) -> Option<&SnippetDefinition> {
        self.definitions
            .iter()
            .find(|definition| definition.effective && &definition.snippet.id == id)
    }
}

/// Load an editable scope file, quarantining malformed/invalid content and recovering empty.
///
/// A missing file is an ordinary empty scope. The invalid original is renamed beside the target
/// and never overwritten, bounded to five preserved siblings.
///
/// # Errors
///
/// An I/O failure reading or quarantining the file, or [`SnippetError::NewerFormat`] for a file of a
/// newer LilyForge: that one is not damaged, and whoever is about to write must not replace it.
pub fn load_scope_file(path: &VfsPath) -> Result<LoadedSnippetFile, SnippetError> {
    if !path.as_std_path().exists() {
        return Ok(LoadedSnippetFile {
            file: SnippetFile::default(),
            recovered_from: None,
            recovery_problem: None,
        });
    }
    let text = std::fs::read_to_string(path.as_std_path()).map_err(|source| SnippetError::Io {
        operation: "read",
        path: path.clone(),
        source,
    })?;
    if let Some(found) = newer_format(&text) {
        return Err(SnippetError::NewerFormat {
            path: path.clone(),
            found,
            supported: SNIPPET_SCHEMA_VERSION,
        });
    }
    match SnippetFile::parse(&text) {
        Ok(file) => Ok(LoadedSnippetFile {
            file,
            recovered_from: None,
            recovery_problem: None,
        }),
        Err(error) => {
            let preserved = quarantine(path)?;
            tracing::warn!(
                path = %lilycore::obs::redact_path(path, None),
                preserved = %lilycore::obs::redact_path(&preserved, None),
                %error,
                "snippet file was invalid and was quarantined"
            );
            Ok(LoadedSnippetFile {
                file: SnippetFile::default(),
                recovered_from: Some(preserved),
                recovery_problem: Some(error.to_string()),
            })
        }
    }
}

/// [`load_scope_file`] for showing a scope rather than changing it: a file of a newer LilyForge counts
/// as empty, and is reported in the same place as a damaged one, so that the other scopes still show.
///
/// # Errors
///
/// An I/O failure reading or quarantining the file.
pub fn read_scope_file(path: &VfsPath) -> Result<LoadedSnippetFile, SnippetError> {
    match load_scope_file(path) {
        Err(error @ SnippetError::NewerFormat { .. }) => Ok(LoadedSnippetFile {
            file: SnippetFile::default(),
            recovered_from: Some(path.clone()),
            recovery_problem: Some(error.to_string()),
        }),
        loaded => loaded,
    }
}

/// The format version `text` names, when it is later than this build's.
fn newer_format(text: &str) -> Option<u64> {
    serde_json::from_str::<serde_json::Value>(text)
        .ok()?
        .get("schema-version")?
        .as_u64()
        .filter(|version| *version > u64::from(SNIPPET_SCHEMA_VERSION))
}

/// Persist an editable scope file atomically.
///
/// # Errors
///
/// Validation or I/O failure. The previous file remains intact if the atomic write fails.
pub fn save_scope_file(path: &VfsPath, file: &SnippetFile) -> Result<(), SnippetError> {
    let json = file.to_portable_json()?;
    write_atomic(path, &format!("{json}\n")).map_err(|source| SnippetError::Io {
        operation: "write",
        path: path.clone(),
        source: std::io::Error::other(source.to_string()),
    })
}

/// Render a Monaco snippet using supplied tab-stop values, defaults and first choices.
///
/// Values are keyed by placeholder index. Missing values use their declared default, the first
/// declared choice, or the empty string. Escaped `\$`, `\}` and `\\` become literal characters.
///
/// # Errors
///
/// Placeholder syntax errors with exact byte offsets.
pub fn render_body(
    body: &str,
    values: &BTreeMap<u32, String>,
) -> Result<SnippetPreview, SnippetError> {
    let parsed = parse_body(body).map_err(|problem| invalid_document(vec![problem]))?;
    let mut text = String::new();
    let mut tabstops = BTreeMap::<u32, (Option<String>, usize)>::new();
    let mut resolved = BTreeMap::<u32, String>::new();
    render_parts(parsed, values, &mut resolved, &mut text, &mut tabstops)?;
    let mut tabstops: Vec<_> = tabstops
        .into_iter()
        .map(|(index, (default, occurrences))| SnippetTabstop {
            index,
            default,
            occurrences,
        })
        .collect();
    tabstops.sort_by_key(|tabstop| (tabstop.index == 0, tabstop.index));
    Ok(SnippetPreview { text, tabstops })
}

fn render_parts(
    parts: Vec<BodyPart>,
    values: &BTreeMap<u32, String>,
    resolved: &mut BTreeMap<u32, String>,
    text: &mut String,
    tabstops: &mut BTreeMap<u32, (Option<String>, usize)>,
) -> Result<(), SnippetError> {
    for part in parts {
        match part {
            BodyPart::Text(value) => text.push_str(&value),
            BodyPart::Placeholder {
                index,
                default,
                raw_default,
                nested_default,
            } => {
                let entry = tabstops.entry(index).or_insert((default.clone(), 0));
                entry.1 += 1;
                let replacement = if let Some(value) = values.get(&index) {
                    value.clone()
                } else if let Some(value) = resolved.get(&index) {
                    value.clone()
                } else if let Some(raw_default) = raw_default {
                    if nested_default {
                        let nested = parse_body(&raw_default)
                            .map_err(|problem| invalid_document(vec![problem]))?;
                        let mut rendered = String::new();
                        render_parts(nested, values, resolved, &mut rendered, tabstops)?;
                        rendered
                    } else {
                        raw_default
                    }
                } else {
                    String::new()
                };
                resolved.insert(index, replacement.clone());
                text.push_str(&replacement);
            }
        }
    }
    Ok(())
}

/// The `midi-dynamics` builtin: a `\midi` block with a wide dynamic range and no per-instrument
/// compression. Measured on a violin with LilyPond 2.26: `\pp` 31, `\p` 48, `\f` 96, `\ff` 111,
/// against the defaults' 81, 101 and 106 for `\p`, `\f` and `\ff`.
pub const MIDI_DYNAMICS_BODY: &str = "\\midi {\n  \\context {\n    \\Score\n    dynamicAbsoluteVolumeFunction =\n      #(lambda (dynamic)\n         (assoc-get dynamic '((\"ppp\" . 0.15) (\"pp\" . 0.25) (\"p\" . 0.38) (\"mp\" . 0.50)\n                              (\"mf\" . 0.62) (\"f\" . 0.76) (\"ff\" . 0.88) (\"fff\" . 1.00))))\n    instrumentEqualizer = #(lambda (instrument) '(0 . 1))\n  }\n}$0";

/// LilyForge's original builtin snippet set.
#[must_use]
pub fn builtin_snippets() -> SnippetFile {
    use QuickInsertGroup as Group;
    use SnippetFollowUp as FollowUp;
    use SnippetMode as Mode;

    type Definition = (
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static [&'static str],
        &'static [SnippetMode],
        &'static [QuickInsertGroup],
        Option<SnippetFollowUp>,
    );
    let definitions: [Definition; 22] = [
        ("articulation", "Articulation", "Attach an articulation to a note", "${1:c4}-${2|\\staccato,\\accent,\\tenuto,\\marcato|}$0", &["articulation"], &[Mode::Music], &[Group::ArticulationsDynamics], None),
        ("dynamic", "Dynamic", "Attach a dynamic mark to a note", "${1:c4}\\\\${2|pp,p,mp,mf,f,ff|}$0", &["dynamic"], &[Mode::Music], &[Group::ArticulationsDynamics], None),
        ("hairpin", "Hairpin", "Write a crescendo or diminuendo with an explicit end", "${1:c4}\\\\${2|<,>|} ${3:c4 c4} ${4:c4}\\!$0", &["hairpin", "spanner"], &[Mode::Music], &[Group::Spanners], None),
        ("slur", "Slur", "Wrap a phrase in a slur", "${1:c4}( ${2:d e} ${3:f})$0", &["slur", "spanner"], &[Mode::Music], &[Group::Spanners], None),
        ("phrasing-slur", "Phrasing slur", "Wrap a phrase in a phrasing slur", "${1:c4}\\( ${2:d e} ${3:f}\\)$0", &["slur", "spanner"], &[Mode::Music], &[Group::Spanners], None),
        ("text-spanner", "Text spanner", "Start and stop a text spanner", "${1:c4}\\startTextSpan ${2:d4 e4} ${3:f4}\\stopTextSpan$0", &["spanner", "text"], &[Mode::Music], &[Group::Spanners], None),
        ("clef", "Clef", "Change clef", "\\clef \"${1|treble,bass,alto,tenor,percussion|}\"$0", &["clef"], &[Mode::Music, Mode::TopLevel], &[Group::Structure], None),
        ("key-signature", "Key signature", "Set tonic and mode", "\\key ${1:c} \\\\${2|major,minor|}$0", &["key"], &[Mode::Music, Mode::TopLevel], &[Group::Structure], None),
        ("time-signature", "Time signature", "Set a time signature", "\\time ${1:4}/${2:4}$0", &["time", "meter"], &[Mode::Music, Mode::TopLevel], &[Group::Structure], None),
        ("tuplet", "Tuplet", "Create a tuplet with ratio and music", "\\tuplet ${1:3}/${2:2} { ${3:c8 d e} }$0", &["tuplet", "rhythm"], &[Mode::Music], &[Group::Structure], None),
        ("lyrics", "Lyrics scaffold", "Create a lyric mode block", "\\lyricmode {\n  ${1:Text -- un -- der -- lay}\n}$0", &["lyrics", "text"], &[Mode::TopLevel, Mode::Lyrics], &[Group::Text], None),
        ("chords", "Chord mode scaffold", "Create a chord mode block", "\\chordmode {\n  ${1:c1:maj7 f:7}\n}$0", &["chords"], &[Mode::TopLevel, Mode::Chordmode], &[Group::Text], None),
        ("markup", "Markup scaffold", "Create a markup expression", "\\markup { ${1:Text} }$0", &["markup", "text"], &[Mode::Music, Mode::TopLevel, Mode::Markup], &[Group::Text], None),
        ("parallel-voices", "Parallel voices", "Create two simultaneous voices", "<<\n  \\new Voice = \"${1:upper}\" { ${2:c'4 d e f} }\n  \\new Voice = \"${3:lower}\" { ${4:c4 b a g} }\n>>$0", &["voice", "context"], &[Mode::Music, Mode::TopLevel], &[Group::ContextsVoices], None),
        ("staff-context", "Staff context", "Create a named staff context", "\\new Staff = \"${1:staff}\" \\with {\n  ${2:% settings}\n} {\n  ${3:c'4 d e f}\n}$0", &["staff", "context"], &[Mode::TopLevel, Mode::Music], &[Group::ContextsVoices], None),
        ("ossia-staff", "Ossia staff", "Create a smaller staff for an alternative reading", "<<\n  { ${1:% main music} }\n  \\new Staff \\with {\n    \\magnifyStaff #(magstep -3)\n    \\remove \"Time_signature_engraver\"\n  } {\n    \\startStaff\n    ${2:% ossia music}\n    \\stopStaff\n  }\n>>$0", &["ossia", "staff", "context"], &[Mode::Music, Mode::TopLevel], &[Group::ContextsVoices], None),
        ("cue-notes", "Cue notes", "Quote cue notes from another part", "\\cueDuring #\"${1:partName}\" #${2|UP,DOWN|} { ${3:R1} }$0", &["cue", "voice", "part"], &[Mode::Music], &[Group::ContextsVoices], None),
        ("layout-block", "Layout block", "Create a layout block", "\\layout {\n  ${1:% layout settings}\n}$0", &["layout"], &[Mode::TopLevel], &[Group::LayoutOverrides], Some(FollowUp::Catalog)),
        ("override", "Override scaffold", "Create a grob property override", "\\override ${1:Grob}.${2:property} = #${3:value}$0", &["override", "property", "grob"], &[Mode::Music, Mode::TopLevel], &[Group::LayoutOverrides], Some(FollowUp::OverrideGenerator)),
        ("chord-voicing", "Chord voicing", "Write a chord with a duration", "<${1:c} ${2:e} ${3:g}>${4:4}$0", &["chord", "music"], &[Mode::Music], &[], None),
        ("grace-notes", "Grace notes", "Write a grace-note ornament", "\\grace { ${1:c16}[ ${2:d16}] } ${3:c4}$0", &["grace", "ornament"], &[Mode::Music], &[], None),
        // LilyPond's default MIDI dynamics span barely 25 velocity steps from `\p` to `\ff`, and an
        // unmarked note already sounds between `mf` and `f`: `\f` is heard as +1 dB. This block,
        // inside a `\score`, spreads the dynamics over the whole range and removes the per-instrument
        // compression. It changes the MIDI file only, never the engraving.
        ("midi-dynamics", "MIDI: wider dynamics", "A \\midi block whose dynamics are clearly audible when played back", MIDI_DYNAMICS_BODY, &["midi", "dynamics", "playback", "volume"], &[Mode::TopLevel], &[], None),
    ];

    let snippets = definitions
        .into_iter()
        .map(
            |(id, title, description, body, tags, modes, groups, follow_up)| Snippet {
                id: SnippetId::new(id).unwrap_or_else(|_| SnippetId(id.to_owned())),
                title: title.to_owned(),
                description: description.to_owned(),
                tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
                body: body.to_owned(),
                modes: modes.iter().copied().collect(),
                lilypond_version: Some(">=2.24".to_owned()),
                enabled: true,
                quick_insert: groups.iter().copied().collect(),
                follow_up,
            },
        )
        .collect();
    SnippetFile {
        schema_version: SNIPPET_SCHEMA_VERSION,
        snippets,
    }
}

fn validate_snippet(snippet: &Snippet, problems: &mut Vec<SnippetProblem>) {
    let id = snippet.id.as_str();
    if SnippetId::new(id).is_err() {
        problems.push(problem(
            Some(id),
            "id",
            None,
            "use ASCII letters, digits, `.`, `_` or `-`",
        ));
    }
    if snippet.title.trim().is_empty() {
        problems.push(problem(Some(id), "title", None, "title must not be empty"));
    }
    if snippet.description.trim().is_empty() {
        problems.push(problem(
            Some(id),
            "description",
            None,
            "description must not be empty",
        ));
    }
    for tag in &snippet.tags {
        if tag.trim().is_empty() {
            problems.push(problem(
                Some(id),
                "tags",
                None,
                "tags must not be empty or whitespace",
            ));
        }
    }
    if snippet.modes.is_empty() {
        problems.push(problem(
            Some(id),
            "modes",
            None,
            "select at least one applicable mode",
        ));
    }
    if snippet.body.len() > MAX_SNIPPET_BODY_BYTES {
        problems.push(problem(
            Some(id),
            "body",
            None,
            format!("body exceeds the {MAX_SNIPPET_BODY_BYTES}-byte limit"),
        ));
    }
    if let Some(requirement) = &snippet.lilypond_version {
        if requirement.parse::<VersionRequirement>().is_err() {
            problems.push(problem(
                Some(id),
                "lilypond-version",
                None,
                "expected `newest`, an exact release such as `2.26.0`, or a minimum such as `>=2.24`",
            ));
        }
    }
    if let Err(problem_value) = parse_body(&snippet.body) {
        problems.push(SnippetProblem {
            snippet_id: Some(id.to_owned()),
            ..problem_value
        });
    }
}

fn ensure_editable(scope: SnippetScope) -> Result<(), SnippetError> {
    if scope.is_editable() {
        Ok(())
    } else {
        Err(SnippetError::BuiltinReadOnly)
    }
}

fn detect_conflict(
    snippets: &[Snippet],
    incoming: &Snippet,
    ignore_index: Option<usize>,
    scope: SnippetScope,
) -> Result<(), SnippetError> {
    for (index, current) in snippets.iter().enumerate() {
        if Some(index) == ignore_index {
            continue;
        }
        if current.id == incoming.id {
            return Err(SnippetError::Conflict {
                scope,
                message: format!("id `{}` already exists", incoming.id),
            });
        }
        if current
            .title
            .trim()
            .eq_ignore_ascii_case(incoming.title.trim())
        {
            return Err(SnippetError::Conflict {
                scope,
                message: format!(
                    "title `{}` already belongs to `{}`",
                    incoming.title, current.id
                ),
            });
        }
    }
    Ok(())
}

fn problem(
    snippet_id: Option<&str>,
    field: &str,
    offset: Option<usize>,
    message: impl Into<String>,
) -> SnippetProblem {
    SnippetProblem {
        snippet_id: snippet_id.map(ToOwned::to_owned),
        field: field.to_owned(),
        offset,
        message: message.into(),
    }
}

fn invalid_document(problems: Vec<SnippetProblem>) -> SnippetError {
    SnippetError::InvalidDocument {
        count: problems.len(),
        problems,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum BodyPart {
    Text(String),
    Placeholder {
        index: u32,
        default: Option<String>,
        raw_default: Option<String>,
        nested_default: bool,
    },
}

fn parse_body(body: &str) -> Result<Vec<BodyPart>, SnippetProblem> {
    let bytes = body.as_bytes();
    let mut parts = Vec::new();
    let mut text = String::new();
    let mut cursor = 0;
    while cursor < bytes.len() {
        match bytes[cursor] {
            b'\\'
                if cursor + 1 < bytes.len() && matches!(bytes[cursor + 1], b'$' | b'}' | b'\\') =>
            {
                text.push(bytes[cursor + 1] as char);
                cursor += 2;
            }
            b'$' => {
                if !text.is_empty() {
                    parts.push(BodyPart::Text(std::mem::take(&mut text)));
                }
                let start = cursor;
                cursor += 1;
                if cursor >= bytes.len() {
                    return Err(problem(
                        None,
                        "body",
                        Some(start),
                        "`$` must be followed by a tab-stop index",
                    ));
                }
                if bytes[cursor] == b'{' {
                    let (part, next) = parse_braced_placeholder(body, cursor + 1, start)?;
                    parts.push(part);
                    cursor = next;
                } else if bytes[cursor].is_ascii_digit() {
                    let digits_start = cursor;
                    while cursor < bytes.len() && bytes[cursor].is_ascii_digit() {
                        cursor += 1;
                    }
                    let index = parse_index(&body[digits_start..cursor], start)?;
                    parts.push(BodyPart::Placeholder {
                        index,
                        default: None,
                        raw_default: None,
                        nested_default: false,
                    });
                } else {
                    return Err(problem(
                        None,
                        "body",
                        Some(start),
                        "`$` must be escaped or followed by a tab-stop index",
                    ));
                }
            }
            _ => {
                let character = body[cursor..].chars().next().ok_or_else(|| {
                    problem(None, "body", Some(cursor), "body contains invalid UTF-8")
                })?;
                text.push(character);
                cursor += character.len_utf8();
            }
        }
    }
    if !text.is_empty() {
        parts.push(BodyPart::Text(text));
    }
    Ok(parts)
}

fn parse_braced_placeholder(
    body: &str,
    mut cursor: usize,
    start: usize,
) -> Result<(BodyPart, usize), SnippetProblem> {
    let bytes = body.as_bytes();
    let digits_start = cursor;
    while cursor < bytes.len() && bytes[cursor].is_ascii_digit() {
        cursor += 1;
    }
    if cursor == digits_start {
        return Err(problem(
            None,
            "body",
            Some(start),
            "a braced placeholder must start with a numeric tab-stop index",
        ));
    }
    let index = parse_index(&body[digits_start..cursor], start)?;
    if cursor >= bytes.len() {
        return Err(problem(None, "body", Some(start), "unclosed placeholder"));
    }
    match bytes[cursor] {
        b'}' => Ok((
            BodyPart::Placeholder {
                index,
                default: None,
                raw_default: None,
                nested_default: false,
            },
            cursor + 1,
        )),
        b':' => {
            let end = find_placeholder_end(body, cursor + 1, start)?;
            let source = &body[cursor + 1..end];
            parse_body(source).map_err(|mut problem| {
                problem.offset = problem.offset.map(|offset| offset + cursor + 1);
                problem
            })?;
            let raw = unescape_default(source);
            Ok((
                BodyPart::Placeholder {
                    index,
                    default: Some(raw.clone()),
                    raw_default: Some(raw),
                    nested_default: true,
                },
                end + 1,
            ))
        }
        b'|' => {
            let end = find_choice_end(body, cursor + 1, start)?;
            let choices = split_choices(&body[cursor + 1..end]);
            if choices.is_empty() || choices.iter().any(String::is_empty) {
                return Err(problem(
                    None,
                    "body",
                    Some(cursor),
                    "a choice placeholder needs non-empty comma-separated choices",
                ));
            }
            if bytes.get(end + 1) != Some(&b'}') {
                return Err(problem(
                    None,
                    "body",
                    Some(end),
                    "a choice placeholder must end with `|}`",
                ));
            }
            let first = choices.first().cloned();
            Ok((
                BodyPart::Placeholder {
                    index,
                    default: first.clone(),
                    raw_default: first,
                    nested_default: false,
                },
                end + 2,
            ))
        }
        _ => Err(problem(
            None,
            "body",
            Some(cursor),
            "expected `}`, `:default}` or `|choice,...|}` after the tab-stop index",
        )),
    }
}

fn parse_index(text: &str, offset: usize) -> Result<u32, SnippetProblem> {
    text.parse::<u32>()
        .map_err(|_| problem(None, "body", Some(offset), "tab-stop index is too large"))
}

fn find_placeholder_end(
    body: &str,
    mut cursor: usize,
    start: usize,
) -> Result<usize, SnippetProblem> {
    let bytes = body.as_bytes();
    let mut nested = 0_u32;
    while cursor < bytes.len() {
        if bytes[cursor] == b'\\' && cursor + 1 < bytes.len() {
            cursor += 2;
            continue;
        }
        if bytes[cursor] == b'$' && bytes.get(cursor + 1) == Some(&b'{') {
            nested += 1;
            cursor += 2;
            continue;
        }
        if bytes[cursor] == b'}' {
            if nested == 0 {
                return Ok(cursor);
            }
            nested -= 1;
        }
        cursor += 1;
    }
    Err(problem(None, "body", Some(start), "unclosed placeholder"))
}

fn find_choice_end(body: &str, mut cursor: usize, start: usize) -> Result<usize, SnippetProblem> {
    let bytes = body.as_bytes();
    while cursor < bytes.len() {
        if bytes[cursor] == b'\\' && cursor + 1 < bytes.len() {
            cursor += 2;
            continue;
        }
        if bytes[cursor] == b'|' {
            return Ok(cursor);
        }
        cursor += 1;
    }
    Err(problem(
        None,
        "body",
        Some(start),
        "unclosed choice placeholder",
    ))
}

fn split_choices(text: &str) -> Vec<String> {
    let mut choices = Vec::new();
    let mut choice = String::new();
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        if character == '\\'
            && characters
                .peek()
                .is_some_and(|next| matches!(next, '\\' | ',' | '|' | '$'))
        {
            choice.push(characters.next().unwrap_or('\\'));
        } else if character == ',' {
            choices.push(std::mem::take(&mut choice));
        } else {
            choice.push(character);
        }
    }
    choices.push(choice);
    choices
}

fn unescape_default(text: &str) -> String {
    let mut result = String::new();
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        if character == '\\'
            && characters
                .peek()
                .is_some_and(|next| matches!(next, '\\' | '$' | '}'))
        {
            result.push(characters.next().unwrap_or('\\'));
        } else {
            result.push(character);
        }
    }
    result
}

fn quarantine(path: &VfsPath) -> Result<VfsPath, SnippetError> {
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis());
    let file_name = path.file_name().unwrap_or("snippets.json");
    let preserved = path
        .parent()
        .and_then(|parent| parent.join(format!("{file_name}.broken-{timestamp}")).ok())
        .ok_or_else(|| SnippetError::Io {
            operation: "rename",
            path: path.clone(),
            source: std::io::Error::other("the snippet file has no usable parent"),
        })?;
    std::fs::rename(path.as_std_path(), preserved.as_std_path()).map_err(|source| {
        SnippetError::Io {
            operation: "rename",
            path: path.clone(),
            source,
        }
    })?;
    prune_broken_siblings(path);
    Ok(preserved)
}

fn prune_broken_siblings(path: &VfsPath) {
    let Some(parent) = path.parent() else { return };
    let prefix = format!("{}.broken-", path.file_name().unwrap_or("snippets.json"));
    let Ok(directory) = std::fs::read_dir(parent.as_std_path()) else {
        return;
    };
    let mut broken: Vec<_> = directory
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(&prefix))
        .collect();
    broken.sort_by_key(std::fs::DirEntry::file_name);
    let excess = broken.len().saturating_sub(MAX_BROKEN_SIBLINGS);
    for entry in broken.into_iter().take(excess) {
        let _ = std::fs::remove_file(entry.path());
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn snippet(id: &str, title: &str, body: &str) -> Snippet {
        Snippet {
            id: SnippetId::new(id).unwrap(),
            title: title.to_owned(),
            description: "A test snippet".to_owned(),
            tags: BTreeSet::from(["test".to_owned()]),
            body: body.to_owned(),
            modes: BTreeSet::from([SnippetMode::Music]),
            lilypond_version: None,
            enabled: true,
            quick_insert: BTreeSet::new(),
            follow_up: None,
        }
    }

    #[test]
    fn builtins_cover_every_quick_insert_group_and_validate() {
        let file = builtin_snippets();
        file.validate().unwrap();
        assert_eq!(file.snippets.len(), 22);
        let groups: BTreeSet<_> = file
            .snippets
            .iter()
            .flat_map(|snippet| snippet.quick_insert.iter().copied())
            .collect();
        assert_eq!(groups.len(), 6);

        let rendered = file
            .snippets
            .iter()
            .filter(|snippet| {
                matches!(snippet.id.as_str(), "dynamic" | "hairpin" | "key-signature")
            })
            .map(|snippet| {
                (
                    snippet.id.as_str(),
                    render_body(&snippet.body, &BTreeMap::new()).unwrap().text,
                )
            })
            .collect::<BTreeMap<_, _>>();
        assert_eq!(rendered["dynamic"], "c4\\pp");
        assert_eq!(rendered["hairpin"], "c4\\< c4 c4 c4\\!");
        assert_eq!(rendered["key-signature"], "\\key c \\major");
    }

    #[test]
    fn placeholders_render_defaults_choices_values_and_final_cursor_order() {
        let preview = render_body(
            r"${1:c4}\\${2|p,f|} $1 ${3:tail} $0",
            &BTreeMap::from([(1, "d8".to_owned())]),
        )
        .unwrap();
        assert_eq!(preview.text, "d8\\p d8 tail ");
        assert_eq!(
            preview
                .tabstops
                .iter()
                .map(|tabstop| (tabstop.index, tabstop.occurrences))
                .collect::<Vec<_>>(),
            vec![(1, 2), (2, 1), (3, 1), (0, 1)]
        );
    }

    #[test]
    fn malformed_placeholder_reports_its_byte_offset() {
        let error = render_body("c4 ${name}", &BTreeMap::new()).unwrap_err();
        let SnippetError::InvalidDocument { problems, .. } = error else {
            panic!("wrong error");
        };
        assert_eq!(problems[0].field, "body");
        assert_eq!(problems[0].offset, Some(3));
    }

    #[test]
    fn higher_disabled_definition_hides_without_destroying_builtin() {
        let mut project = SnippetFile::default();
        let mut override_snippet = snippet("hairpin", "My hairpin", "$0");
        override_snippet.enabled = false;
        project.snippets.push(override_snippet);
        let registry =
            SnippetRegistry::resolve(SnippetFile::default(), SnippetFile::default(), project);
        let id = SnippetId::new("hairpin").unwrap();
        let winner = registry.effective(&id).unwrap();
        assert_eq!(winner.scope, SnippetScope::Project);
        assert!(!winner.snippet.enabled);
        assert_eq!(
            registry
                .definitions()
                .iter()
                .find(|definition| definition.scope == SnippetScope::Builtin
                    && definition.snippet.id == id)
                .unwrap()
                .shadowed_by,
            Some(SnippetScope::Project)
        );
    }

    #[test]
    fn import_conflicts_are_atomic_and_replace_is_explicit() {
        let mut target = SnippetFile {
            schema_version: SNIPPET_SCHEMA_VERSION,
            snippets: vec![snippet("one", "One", "$0")],
        };
        let incoming = SnippetFile {
            schema_version: SNIPPET_SCHEMA_VERSION,
            snippets: vec![snippet("one", "Replacement", "${1:x}$0")],
        };
        assert!(target
            .import(SnippetScope::Project, &incoming, false)
            .is_err());
        assert_eq!(target.snippets[0].title, "One");
        assert_eq!(
            target
                .import(SnippetScope::Project, &incoming, true)
                .unwrap(),
            1
        );
        assert_eq!(target.snippets[0].title, "Replacement");
    }

    #[test]
    fn create_and_update_leave_the_original_unchanged_when_validation_fails() {
        let mut file = SnippetFile {
            schema_version: SNIPPET_SCHEMA_VERSION,
            snippets: vec![snippet("one", "One", "$0")],
        };
        let original = file.clone();
        let invalid = snippet("two", "Two", "dangling $");
        assert!(file.create(SnippetScope::Project, invalid).is_err());
        assert_eq!(file, original);

        let invalid = snippet("renamed", "Renamed", "${name}");
        assert!(file
            .update(
                SnippetScope::Project,
                &SnippetId::new("one").unwrap(),
                invalid,
            )
            .is_err());
        assert_eq!(file, original);
    }

    #[test]
    fn lilypond_backslashes_survive_defaults_and_choices() {
        let preview = render_body(
            r"${1:\\staccato} ${2|\\accent,\\tenuto|}$0",
            &BTreeMap::new(),
        )
        .unwrap();
        assert_eq!(preview.text, "\\staccato \\accent");
    }

    #[test]
    fn defaults_feed_mirrors_and_nested_placeholders() {
        let preview = render_body("${1:c4} $1 ${2:outer ${3:inner}}$0", &BTreeMap::new()).unwrap();
        assert_eq!(preview.text, "c4 c4 outer inner");
        assert_eq!(
            preview
                .tabstops
                .iter()
                .map(|tabstop| tabstop.index)
                .collect::<Vec<_>>(),
            vec![1, 2, 3, 0]
        );
    }

    #[test]
    fn invalid_file_is_preserved_and_recovers_empty() {
        let directory = tempfile::tempdir().unwrap();
        let path = VfsPath::new(
            camino::Utf8PathBuf::from_path_buf(directory.path().join("snippets.json")).unwrap(),
        )
        .unwrap();
        std::fs::write(path.as_std_path(), "{ not json").unwrap();
        let loaded = load_scope_file(&path).unwrap();
        assert!(loaded.file.snippets.is_empty());
        let preserved = loaded.recovered_from.unwrap();
        assert!(preserved.as_std_path().exists());
        assert!(!path.as_std_path().exists());
    }

    #[test]
    fn a_file_of_a_newer_version_is_shown_as_empty_and_never_moved_or_replaced() {
        let directory = tempfile::tempdir().unwrap();
        let path = VfsPath::new(
            camino::Utf8PathBuf::from_path_buf(directory.path().join("snippets.json")).unwrap(),
        )
        .unwrap();
        let text = r#"{ "schema-version": 2, "snippets": [], "a-later-field": true }"#;
        std::fs::write(path.as_std_path(), text).unwrap();

        // What a caller about to write gets.
        assert!(matches!(
            load_scope_file(&path),
            Err(SnippetError::NewerFormat { found: 2, .. })
        ));
        let shown = read_scope_file(&path).unwrap();
        assert!(shown.file.snippets.is_empty());
        assert_eq!(shown.recovered_from.as_ref(), Some(&path));
        assert!(shown.recovery_problem.unwrap().contains("newer LilyForge"));
        assert_eq!(std::fs::read_to_string(path.as_std_path()).unwrap(), text);
    }

    #[test]
    fn save_and_load_round_trip_atomically() {
        let directory = tempfile::tempdir().unwrap();
        let path = VfsPath::new(
            camino::Utf8PathBuf::from_path_buf(directory.path().join("nested/snippets.json"))
                .unwrap(),
        )
        .unwrap();
        let file = SnippetFile {
            schema_version: SNIPPET_SCHEMA_VERSION,
            snippets: vec![snippet("one", "One", "${1:c4}$0")],
        };
        save_scope_file(&path, &file).unwrap();
        assert_eq!(load_scope_file(&path).unwrap().file, file);
    }

    #[test]
    fn search_filters_mode_tag_version_and_disabled_entries() {
        let mut user = SnippetFile::default();
        let mut current = snippet("current", "Current", "$0");
        current.lilypond_version = Some(">=2.26".to_owned());
        current.tags.insert("proofreading".to_owned());
        user.snippets.push(current);
        let registry =
            SnippetRegistry::resolve(user, SnippetFile::default(), SnippetFile::default());
        let hits = registry.search(&SnippetQuery {
            tag: Some("Proofreading".to_owned()),
            mode: Some(SnippetMode::Music),
            lilypond_version: Some("2.26.0".parse().unwrap()),
            ..SnippetQuery::default()
        });
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].snippet.id.as_str(), "current");
    }
}
