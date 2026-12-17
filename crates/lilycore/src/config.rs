// SPDX-License-Identifier: MIT OR Apache-2.0

//! Layered, typed configuration in which every value knows where it came from.
//!
//! **Owns**: the layering mechanism — [`ConfigLayer`], [`ConfigSources`], [`resolve`],
//! [`Resolution`], [`Resolved`], [`ConfigHandle`], [`ConfigDiff`] — the platform directory lookup
//! ([`ConfigDirs`]), atomic writes ([`write_atomic`]), JSON Schema generation, and the four settings
//! this crate itself needs ([`CoreConfig`]).
//!
//! **Does not own**: the LilyForge settings schema. That is spread across the crates that have
//! settings — toolchain preferences in `lilytool`, build profiles in `lilybuild`, editor settings
//! in the IDE — and each adds its own typed struct resolved through this machinery.
//! `lilyforge.toml`, the *project* manifest, is `lilyproject`'s and is a different file with a
//! different purpose.
//!
//! # Why every value carries its origin
//!
//! The IDE's Settings dialog shows, next to each setting, which layer supplied it: "inherited from
//! your user configuration", "set by this workspace". A configuration API that returned a bare `T`
//! could not support that, and retrofitting it would mean changing every accessor in every crate.
//! So [`Resolved`] — a value **and** its layer — is the only thing this module hands back. There is
//! deliberately no accessor that returns the value alone.
//!
//! # How resolution works, and why it is done this way
//!
//! Each layer contributes a TOML document; the documents are flattened to **leaves** — one entry per
//! dotted key with a scalar or array value — and merged in ascending precedence, so a later layer
//! overrides a key without discarding its siblings. That is what makes `log.level` in the user file
//! and `log.file` in the workspace file compose instead of one replacing the other wholesale.
//!
//! The merged leaves are then applied to the defaults **one at a time**, in key order, each time
//! attempting to deserialise the whole structure. A leaf that makes deserialisation fail is
//! **rejected**: reported as a problem against its own span, and left out. Resolution therefore
//! always succeeds, and one bad setting costs the user that setting rather than the whole file —
//! which is the difference between an application that starts with a warning and one that does not
//! start.
//!
//! It costs one deserialisation per set leaf. Configuration has a handful of leaves and is resolved
//! when a file changes, so the constant is irrelevant and the property — an exact span for every
//! rejected setting, with no error-message parsing anywhere — is not obtainable any other way.
//!
//! # What a configuration type must provide
//!
//! [`resolve`] requires `T: Default + DeserializeOwned + Validate`, and requires that `T`
//! deserialises from an **empty table**. In practice that means every struct in the tree carries
//! `#[serde(default, deny_unknown_fields)]`: `default` so that an absent key falls back rather than
//! failing, and `deny_unknown_fields` so that a misspelt setting is *reported* instead of silently
//! ignored — which is what turns a typo into a diagnostic with a span on it.

use std::collections::BTreeMap;
use std::fmt;

use camino::{Utf8Path, Utf8PathBuf};
use serde::de::DeserializeOwned;

use crate::diagnostic::{
    CodeProducer, Diagnostic, DiagnosticCode, DiagnosticSource, Severity, SuggestedFix,
};
use crate::error::{CoreError, IoOperation, Result};
use crate::id::FileId;
use crate::span::{Span, TextRange, TextSize};
use crate::text::PositionEncoding;
use crate::vfs::{VfsPath, WatcherConfig};

mod spanned;

use self::spanned::{leaves_of, Leaf as SpannedLeaf, ParseFailure};

/// The file is not valid TOML.
pub const MALFORMED_FILE: DiagnosticCode = DiagnosticCode::new(CodeProducer::LilyCore, 1);
/// A setting could not be applied: the wrong type, or an unrecognised value.
pub const UNUSABLE_VALUE: DiagnosticCode = DiagnosticCode::new(CodeProducer::LilyCore, 2);
/// A setting is not one this version of LilyForge knows.
pub const UNKNOWN_SETTING: DiagnosticCode = DiagnosticCode::new(CodeProducer::LilyCore, 3);
/// A setting's value is well-typed and outside its permitted range.
pub const INVALID_VALUE: DiagnosticCode = DiagnosticCode::new(CodeProducer::LilyCore, 4);
/// A setting the layer it was written in may not supply.
pub const MISPLACED_SETTING: DiagnosticCode = DiagnosticCode::new(CodeProducer::LilyCore, 5);

/// Where a configuration value came from.
///
/// Layers are listed in **ascending precedence**: a value from a later layer overrides the same value
/// from an earlier one. The ordering is explicit — [`ConfigLayer::precedence`] — rather than implied
/// by the order files happen to be loaded in, because load order is easy to change by accident and
/// impossible to notice having changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum ConfigLayer {
    /// The values compiled in. Always present, never absent, never wrong.
    Default,
    /// The user's own configuration, in their platform configuration directory.
    User,
    /// The workspace's, in `.lilyforge/config.toml` at its root. Shared with collaborators.
    Workspace,
    /// The project's, for a project within a workspace.
    Project,
    /// Supplied at run time: a command-line flag, or a setting changed in the running editor.
    Runtime,
}

impl ConfigLayer {
    /// Every layer, in ascending precedence.
    pub const ALL: [Self; 5] = [
        Self::Default,
        Self::User,
        Self::Workspace,
        Self::Project,
        Self::Runtime,
    ];

    /// This layer's precedence: higher wins.
    #[must_use]
    pub const fn precedence(self) -> u8 {
        match self {
            Self::Default => 0,
            Self::User => 1,
            Self::Workspace => 2,
            Self::Project => 3,
            Self::Runtime => 4,
        }
    }

    /// The layer's name, as the Settings interface shows it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::User => "user",
            Self::Workspace => "workspace",
            Self::Project => "project",
            Self::Runtime => "runtime",
        }
    }
}

impl fmt::Display for ConfigLayer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A configuration value together with the layer that supplied it.
///
/// The **only** shape a configuration value is returned in. See the module documentation for why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Resolved<T> {
    /// The value.
    pub value: T,
    /// The layer it came from.
    pub layer: ConfigLayer,
}

impl<T> Resolved<T> {
    /// Pair a value with its layer.
    #[must_use]
    pub const fn new(value: T, layer: ConfigLayer) -> Self {
        Self { value, layer }
    }

    /// Whether this value is the compiled-in default, that is, whether nobody has set it.
    #[must_use]
    pub const fn is_default(&self) -> bool {
        matches!(self.layer, ConfigLayer::Default)
    }

    /// Apply a function to the value, keeping the layer.
    #[must_use]
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Resolved<U> {
        Resolved {
            value: f(self.value),
            layer: self.layer,
        }
    }
}

/// One configuration file, already read.
///
/// The text is supplied rather than read here, because reading it is the caller's — it owns the
/// [`Vfs`](crate::vfs::Vfs) that issued the [`FileId`], it knows whether the file is optional, and it
/// decides what an unreadable file means. The [`FileId`] is what lets a problem in this file carry a
/// real [`Span`], which is the whole point of doing it this way.
#[derive(Debug, Clone)]
pub struct ConfigFile {
    /// Which layer this file supplies.
    pub layer: ConfigLayer,
    /// The file, as interned by the caller's virtual filesystem.
    pub id: FileId,
    /// Its path, for messages.
    pub path: VfsPath,
    /// Its contents.
    pub text: String,
}

/// The inputs to one resolution.
///
/// # A missing file is not an error
///
/// There is no "the user configuration file" slot to leave empty: a caller adds the files that exist
/// and omits the ones that do not. Defaults alone are a valid resolution, and the crate functions
/// with no configuration file anywhere on the machine.
#[derive(Debug, Clone, Default)]
pub struct ConfigSources {
    files: Vec<ConfigFile>,
    runtime: BTreeMap<String, toml::Value>,
    /// The keys the workspace layer may supply; `None` for any.
    workspace_keys: Option<&'static [&'static str]>,
}

impl ConfigSources {
    /// No files and no overrides: resolution will produce the defaults.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a file. Files may be added in any order; precedence comes from their layers.
    ///
    /// A second file for the same layer is permitted and is merged after the first, which is what a
    /// caller that splits a layer across several files wants.
    #[must_use]
    pub fn with_file(mut self, file: ConfigFile) -> Self {
        self.files.push(file);
        self
    }

    /// Override one setting at the [`ConfigLayer::Runtime`] layer, by dotted key.
    ///
    /// The shape a command-line flag has: `--log-level debug` becomes `log.level = "debug"`.
    #[must_use]
    pub fn with_override(mut self, dotted_key: &str, value: impl Into<toml::Value>) -> Self {
        self.runtime.insert(dotted_key.to_owned(), value.into());
        self
    }

    /// Let the [`ConfigLayer::Workspace`] files supply only `keys` and what is below them.
    ///
    /// Those files arrive with a project, which may be somebody else's. Anything else they hold is
    /// left out of the resolution and reported as a [`MISPLACED_SETTING`].
    #[must_use]
    pub fn with_workspace_keys(mut self, keys: &'static [&'static str]) -> Self {
        self.workspace_keys = Some(keys);
        self
    }

    /// Whether `layer` may supply `dotted_key`.
    fn permits(&self, layer: ConfigLayer, dotted_key: &str) -> bool {
        layer != ConfigLayer::Workspace
            || self.workspace_keys.is_none_or(|keys| {
                keys.iter()
                    .any(|permitted| is_or_is_below(dotted_key, permitted))
            })
    }

    /// The files, in the order they were added.
    #[must_use]
    pub fn files(&self) -> &[ConfigFile] {
        &self.files
    }

    /// The run-time overrides, by dotted key.
    #[must_use]
    pub fn overrides(&self) -> &BTreeMap<String, toml::Value> {
        &self.runtime
    }
}

/// A setting that was supplied and could not be used, and why.
///
/// # Why this is not simply a [`Diagnostic`]
///
/// A [`Diagnostic`] must carry a [`Span`], and a span names a file. A rejected **run-time** override —
/// a mistyped command-line flag — has no file to point into. Rather than invent a span for it, or
/// silently drop the report, every problem is represented here and
/// [`to_diagnostic`](Self::to_diagnostic) produces a `Diagnostic` for the ones that have somewhere to
/// point. A command-line flag's own error belongs to the command line, which reports it as a usage
/// error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigProblem {
    /// The dotted key, or the empty string for a problem with the file as a whole.
    pub key: String,
    /// Which layer supplied the offending value.
    pub layer: ConfigLayer,
    /// Which class of problem it is.
    pub code: DiagnosticCode,
    /// How bad it is: an unusable value is a warning, because the setting falls back to its default
    /// and the application still starts.
    pub severity: Severity,
    /// What to tell the user.
    pub message: String,
    /// Where in which file, when the value came from one.
    pub span: Option<Span>,
}

impl ConfigProblem {
    /// This problem as a [`Diagnostic`], or `None` if it has no file to point into.
    #[must_use]
    pub fn to_diagnostic(&self) -> Option<Diagnostic> {
        Some(Diagnostic {
            severity: self.severity,
            code: self.code,
            message: self.message.clone(),
            primary: self.span?,
            related: Vec::new(),
            source: DiagnosticSource::LilyCore,
            fixes: Vec::<SuggestedFix>::new(),
            tags: Vec::new(),
        })
    }
}

/// A fully resolved configuration: the value, where each of its settings came from, and what was
/// rejected getting there.
#[derive(Debug, Clone)]
pub struct Resolution<T> {
    value: T,
    /// The winning layer for each dotted key that anybody set. Keys nobody set are absent, and
    /// [`Resolution::origin`] reports [`ConfigLayer::Default`] for them.
    origins: BTreeMap<String, ConfigLayer>,
    problems: Vec<ConfigProblem>,
}

impl<T> Resolution<T> {
    /// The layer that supplied `dotted_key`, or [`ConfigLayer::Default`] if nobody did.
    #[must_use]
    pub fn origin(&self, dotted_key: &str) -> ConfigLayer {
        self.origins
            .get(dotted_key)
            .copied()
            .unwrap_or(ConfigLayer::Default)
    }

    /// Every setting anybody set, with its winning layer, in key order.
    pub fn origins(&self) -> impl Iterator<Item = (&str, ConfigLayer)> + '_ {
        self.origins
            .iter()
            .map(|(key, &layer)| (key.as_str(), layer))
    }

    /// Project one setting out of the value, together with the layer that supplied it.
    ///
    /// The dotted key and the projection have to agree, which a unit test asserts for each accessor
    /// on [`Resolution<CoreConfig>`]. The alternative — a derive macro that generates one accessor
    /// per field — is a lot of machinery for a crate that has four settings, and the IDE's Settings
    /// dialog is built from the JSON Schema and the [`origins`](Self::origins) list rather than
    /// from typed accessors anyway.
    #[must_use]
    pub fn get<U>(&self, dotted_key: &str, project: impl FnOnce(&T) -> U) -> Resolved<U> {
        Resolved {
            value: project(&self.value),
            layer: self.origin(dotted_key),
        }
    }

    /// The whole configuration, with the highest layer that contributed anything to it.
    ///
    /// For passing a settings struct on wholesale — [`obs::init`](crate::obs::init) takes one — while
    /// still saying where it came from.
    #[must_use]
    pub fn all(&self) -> Resolved<&T> {
        let layer = self
            .origins
            .values()
            .copied()
            .max_by_key(|layer| layer.precedence())
            .unwrap_or(ConfigLayer::Default);
        Resolved {
            value: &self.value,
            layer,
        }
    }

    /// Everything that was supplied and could not be used.
    #[must_use]
    pub fn problems(&self) -> &[ConfigProblem] {
        &self.problems
    }

    /// The subset of [`problems`](Self::problems) that can be shown against a position in a file.
    ///
    /// Users edit these files by hand, so a problem in one is reported the same way a problem in a
    /// score is: as a [`Diagnostic`] with a span, which the Problems panel and any LSP client already
    /// know how to display.
    pub fn diagnostics(&self) -> impl Iterator<Item = Diagnostic> + '_ {
        self.problems
            .iter()
            .filter_map(ConfigProblem::to_diagnostic)
    }
}

/// Semantic validation, separate from parsing.
///
/// Parsing establishes that `debounce_ms` is an integer. Validation establishes that it is a *usable*
/// one. The two are separate because they fail differently and are reported differently: a parse
/// failure rejects the leaf and falls back to the default, while a validation failure is a complaint
/// about a value the type system was happy with.
pub trait Validate {
    /// Append an issue for every value that is well-typed and unusable.
    ///
    /// Each issue's key is a dotted key, so that the resolver can find the span of the leaf that set
    /// it. A key nothing set — a default that is somehow invalid — yields a problem with no span.
    fn validate(&self, issues: &mut Vec<ValidationIssue>);
}

/// One thing [`Validate`] found wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationIssue {
    /// The dotted key of the offending setting.
    pub key: String,
    /// What is wrong with it, and what would be right. Lower-case, no trailing full stop, per the
    /// house style in [`crate::error`].
    pub message: String,
}

impl ValidationIssue {
    /// An issue about `key`.
    #[must_use]
    pub fn new(key: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            message: message.into(),
        }
    }
}

/// One merged leaf: a value, the layer that won it, and where it was written.
#[derive(Debug, Clone)]
struct MergedLeaf {
    value: toml::Value,
    layer: ConfigLayer,
    span: Option<Span>,
}

/// Resolve `sources` into a value of type `T`.
///
/// Never fails. A file that is not valid TOML contributes nothing and yields a problem; a setting that
/// cannot be applied is rejected and yields a problem; everything else resolves. See the module
/// documentation for the algorithm and for what `T` must provide.
///
/// # Examples
///
/// ```
/// use lilycore::config::{ConfigFile, ConfigLayer, ConfigSources, CoreConfig, resolve};
/// use lilycore::id::FileId;
/// use lilycore::vfs::VfsPath;
///
/// let sources = ConfigSources::new()
///     .with_file(ConfigFile {
///         layer: ConfigLayer::User,
///         id: FileId::from_raw(0),
///         path: VfsPath::new("/home/mus/.config/lilyforge/config.toml")?,
///         text: "[log]\nlevel = \"debug\"\n".to_owned(),
///     })
///     .with_override("log.level", "trace");
///
/// let resolution = resolve::<CoreConfig>(&sources);
/// let level = resolution.log_level();
/// assert_eq!(level.layer, ConfigLayer::Runtime);
/// assert!(resolution.problems().is_empty());
/// # Ok::<_, lilycore::error::CoreError>(())
/// ```
#[must_use]
pub fn resolve<T: Default + DeserializeOwned + Validate>(sources: &ConfigSources) -> Resolution<T> {
    let mut problems = Vec::new();
    let mut merged: BTreeMap<String, MergedLeaf> = BTreeMap::new();

    // Files first, in ascending precedence, then the run-time overrides above all of them. Two files
    // for the same layer merge in the order they were added.
    let mut files: Vec<&ConfigFile> = sources.files.iter().collect();
    files.sort_by_key(|file| file.layer.precedence());

    for file in files {
        let span = tracing::debug_span!("config file", path = %file.path, layer = %file.layer);
        let _entered = span.enter();

        match leaves_of(&file.text) {
            Ok(leaves) => {
                for SpannedLeaf { key, value, span } in leaves {
                    if !sources.permits(file.layer, &key) {
                        tracing::warn!(key = %key, layer = %file.layer, "ignored a setting");
                        problems.push(misplaced(file, key, span));
                        continue;
                    }
                    insert_leaf(
                        &mut merged,
                        key,
                        MergedLeaf {
                            value,
                            layer: file.layer,
                            span: Some(Span::new(file.id, span)),
                        },
                    );
                }
            }
            Err(error) => {
                tracing::warn!(path = %file.path, message = %error.message, "unusable config file");
                problems.push(malformed(file, &error));
            }
        }
    }

    for (key, value) in &sources.runtime {
        insert_leaf(
            &mut merged,
            key.clone(),
            MergedLeaf {
                value: value.clone(),
                layer: ConfigLayer::Runtime,
                span: None,
            },
        );
    }

    // Apply the leaves one at a time, so that a leaf which breaks deserialisation is rejected on its
    // own and the rest survive.
    let mut accepted = toml::Table::new();
    let mut origins = BTreeMap::new();

    for (key, leaf) in &merged {
        let mut candidate = accepted.clone();
        set_dotted(&mut candidate, key, leaf.value.clone());

        match deserialise::<T>(candidate.clone()) {
            Ok(_) => {
                accepted = candidate;
                origins.insert(key.clone(), leaf.layer);
            }
            Err(message) => {
                let unknown = message.contains("unknown field");
                tracing::warn!(key = %key, layer = %leaf.layer, %message, "rejected a setting");
                problems.push(ConfigProblem {
                    key: key.clone(),
                    layer: leaf.layer,
                    code: if unknown {
                        UNKNOWN_SETTING
                    } else {
                        UNUSABLE_VALUE
                    },
                    severity: Severity::Warning,
                    message: if unknown {
                        format!("`{key}` is not a LilyForge setting")
                    } else {
                        format!("`{key}` cannot be used: {message}")
                    },
                    span: leaf.span,
                });
            }
        }
    }

    // Everything accepted, so this cannot fail; the fallback keeps the promise that resolution
    // always produces a value.
    let value = deserialise::<T>(accepted).unwrap_or_default();

    let mut issues = Vec::new();
    value.validate(&mut issues);
    for issue in issues {
        let leaf = merged.get(&issue.key);
        problems.push(ConfigProblem {
            key: issue.key.clone(),
            layer: leaf.map_or(ConfigLayer::Default, |leaf| leaf.layer),
            code: INVALID_VALUE,
            severity: Severity::Warning,
            message: format!("`{}` {}", issue.key, issue.message),
            span: leaf.and_then(|leaf| leaf.span),
        });
    }

    Resolution {
        value,
        origins,
        problems,
    }
}

/// The problem with a file that is not TOML.
fn malformed(file: &ConfigFile, error: &ParseFailure) -> ConfigProblem {
    let span = error
        .span
        .clone()
        .and_then(|range| text_range(range.start, range.end))
        .map(|range| Span::new(file.id, range));
    ConfigProblem {
        key: String::new(),
        layer: file.layer,
        code: MALFORMED_FILE,
        severity: Severity::Error,
        message: format!("{} is not valid TOML: {}", file.path, error.message),
        // Point at the first byte when the parser gave no span, so that the problem is still
        // attributable to the file rather than to nowhere.
        span: span.or(Some(Span::empty(file.id, TextSize::ZERO))),
    }
}

/// The problem with a setting `file`'s layer may not supply.
fn misplaced(file: &ConfigFile, key: String, span: TextRange) -> ConfigProblem {
    ConfigProblem {
        message: format!("`{key}` has no effect in a project's configuration; set it in your own"),
        key,
        layer: file.layer,
        code: MISPLACED_SETTING,
        severity: Severity::Warning,
        span: Some(Span::new(file.id, span)),
    }
}

/// Deserialise a table, returning the error's message rather than the error.
///
/// The message is used only to tell the user what was wrong with their value; nothing branches on it
/// except the `unknown field` check, which distinguishes a misspelt setting from a mistyped one for
/// the sake of a better message and falls back to the general case when it does not match.
fn deserialise<T: DeserializeOwned>(table: toml::Table) -> std::result::Result<T, String> {
    toml::Value::Table(table)
        .try_into::<T>()
        .map_err(|error| error.message().to_owned())
}

/// Insert a leaf, evicting any leaf whose key is a prefix of this one or vice versa.
///
/// `log = "debug"` and `log.level = "debug"` cannot both be leaves of one document; when two layers
/// disagree about whether a key is a table, the higher layer decides. Since layers are processed in
/// ascending order, "the one being inserted" is always the higher.
fn insert_leaf(merged: &mut BTreeMap<String, MergedLeaf>, key: String, leaf: MergedLeaf) {
    merged.retain(|existing, _| !overlaps(existing, &key));
    merged.insert(key, leaf);
}

/// Whether one dotted key is the other, or an ancestor of it.
fn overlaps(left: &str, right: &str) -> bool {
    is_or_is_below(left, right) || is_or_is_below(right, left)
}

/// Whether `key` is `ancestor`, or below it.
#[must_use]
pub fn is_or_is_below(key: &str, ancestor: &str) -> bool {
    key.strip_prefix(ancestor)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

/// `parent` and one more `part`, as one dotted key. A part that is not a bare TOML key, such as a file
/// name with its dot, is quoted as TOML quotes it, so that [`key_parts`] can tell it from two.
#[must_use]
pub fn join_key(parent: &str, part: &str) -> String {
    let bare = !part.is_empty()
        && part
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
    let part = if bare {
        part.to_owned()
    } else {
        format!("\"{}\"", part.replace('\\', "\\\\").replace('"', "\\\""))
    };
    if parent.is_empty() {
        part
    } else {
        format!("{parent}.{part}")
    }
}

/// The parts of a dotted key: the inverse of [`join_key`].
#[must_use]
pub fn key_parts(dotted_key: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut part = String::new();
    let mut quoted = false;
    let mut characters = dotted_key.chars();
    while let Some(character) = characters.next() {
        match character {
            '"' => quoted = !quoted,
            '\\' if quoted => part.extend(characters.next()),
            '.' if !quoted => parts.push(std::mem::take(&mut part)),
            _ => part.push(character),
        }
    }
    parts.push(part);
    parts
}

/// Set a dotted key in a table, creating intermediate tables and replacing non-tables in the way.
fn set_dotted(table: &mut toml::Table, dotted_key: &str, value: toml::Value) {
    let mut parts = key_parts(dotted_key).into_iter().peekable();
    let mut current = table;

    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            current.insert(part, value);
            return;
        }
        let entry = current
            .entry(part)
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
        if !entry.is_table() {
            *entry = toml::Value::Table(toml::Table::new());
        }
        match entry.as_table_mut() {
            Some(next) => current = next,
            // Unreachable: the two lines above guarantee a table.
            None => return,
        }
    }
}

/// A [`TextRange`] from two `usize` byte offsets, or `None` if they do not fit or are inverted.
fn text_range(start: usize, end: usize) -> Option<TextRange> {
    TextRange::new(TextSize::from_usize(start)?, TextSize::from_usize(end)?).ok()
}

/// A resolution that can be recomputed when its files change.
///
/// # Hot reload
///
/// [`reload`](Self::reload) takes freshly read sources and returns a [`ConfigDiff`] naming exactly
/// which settings moved. Consumers react selectively — a changed `log.level` reconfigures the filter,
/// a changed `watcher.debounce_ms` restarts the watcher — instead of tearing everything down because
/// something, somewhere, in a file changed.
#[derive(Debug, Clone)]
pub struct ConfigHandle<T> {
    sources: ConfigSources,
    resolution: Resolution<T>,
}

impl<T: Default + DeserializeOwned + Validate> ConfigHandle<T> {
    /// Resolve `sources` and keep them, so that a reload can be compared against them.
    #[must_use]
    pub fn load(sources: ConfigSources) -> Self {
        let resolution = resolve(&sources);
        Self {
            sources,
            resolution,
        }
    }

    /// The current resolution.
    #[must_use]
    pub fn current(&self) -> &Resolution<T> {
        &self.resolution
    }

    /// The sources the current resolution came from.
    #[must_use]
    pub fn sources(&self) -> &ConfigSources {
        &self.sources
    }

    /// Re-resolve from `sources`, returning what changed.
    ///
    /// The caller re-reads the files — it owns the filesystem — and hands them over. A file that has
    /// vanished is simply absent from the new sources, and its settings fall back.
    pub fn reload(&mut self, sources: ConfigSources) -> ConfigDiff {
        let resolution = resolve::<T>(&sources);
        let diff = ConfigDiff::between(&self.resolution, &resolution, &self.sources, &sources);
        self.sources = sources;
        self.resolution = resolution;
        diff
    }
}

/// One setting that changed across a reload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedSetting {
    /// The dotted key.
    pub key: String,
    /// The layer that supplied it before, and `None` if nobody did.
    pub before: Option<ConfigLayer>,
    /// The layer that supplies it now, and `None` if nobody does.
    pub after: Option<ConfigLayer>,
}

/// What changed between two resolutions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConfigDiff {
    changed: Vec<ChangedSetting>,
}

impl ConfigDiff {
    /// Whether nothing changed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.changed.is_empty()
    }

    /// The settings that changed, in key order.
    #[must_use]
    pub fn changed(&self) -> &[ChangedSetting] {
        &self.changed
    }

    /// Whether `dotted_key`, or anything below it, changed.
    ///
    /// The question a consumer asks: "did anything under `log` move?"
    #[must_use]
    pub fn touches(&self, dotted_key: &str) -> bool {
        self.changed
            .iter()
            .any(|change| overlaps(&change.key, dotted_key))
    }

    /// Compare two resolutions, using the sources to compare the values as well as the layers.
    fn between<T>(
        before: &Resolution<T>,
        after: &Resolution<T>,
        before_sources: &ConfigSources,
        after_sources: &ConfigSources,
    ) -> Self {
        let before_values = effective_values(before_sources);
        let after_values = effective_values(after_sources);

        let mut keys: Vec<&String> = before_values.keys().chain(after_values.keys()).collect();
        keys.sort_unstable();
        keys.dedup();

        let changed = keys
            .into_iter()
            .filter(|key| {
                before_values.get(*key) != after_values.get(*key)
                    || before.origins.get(*key) != after.origins.get(*key)
            })
            .map(|key| ChangedSetting {
                key: key.clone(),
                before: before.origins.get(key).copied(),
                after: after.origins.get(key).copied(),
            })
            .collect();

        Self { changed }
    }
}

/// The merged leaf values of `sources`, for comparing two resolutions.
///
/// A file that does not parse contributes nothing here, which is right: its settings are not in
/// effect either.
fn effective_values(sources: &ConfigSources) -> BTreeMap<String, toml::Value> {
    let mut merged: BTreeMap<String, MergedLeaf> = BTreeMap::new();
    let mut files: Vec<&ConfigFile> = sources.files.iter().collect();
    files.sort_by_key(|file| file.layer.precedence());

    for file in files {
        if let Ok(leaves) = leaves_of(&file.text) {
            for SpannedLeaf { key, value, .. } in leaves {
                insert_leaf(
                    &mut merged,
                    key,
                    MergedLeaf {
                        value,
                        layer: file.layer,
                        span: None,
                    },
                );
            }
        }
    }
    for (key, value) in &sources.runtime {
        insert_leaf(
            &mut merged,
            key.clone(),
            MergedLeaf {
                value: value.clone(),
                layer: ConfigLayer::Runtime,
                span: None,
            },
        );
    }

    merged
        .into_iter()
        .map(|(key, leaf)| (key, leaf.value))
        .collect()
}

/// How much to log.
///
/// Its own enum rather than `tracing`'s `LevelFilter`, because it is a *setting*: it is parsed from a
/// configuration file, appears in the generated JSON Schema, and must keep its spelling across
/// releases regardless of what `tracing` does with its own types.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum LogLevel {
    /// Log nothing.
    Off,
    /// Failures needing the user's attention.
    Error,
    /// Recoverable anomalies.
    Warn,
    /// Lifecycle events. The default: enough to reconstruct what the user did, and not so much that
    /// the file is unreadable.
    #[default]
    Info,
    /// Developer-facing flow.
    Debug,
    /// High-volume detail.
    Trace,
}

impl LogLevel {
    /// The `tracing` filter directive this level corresponds to.
    #[must_use]
    pub const fn as_directive(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
            Self::Debug => "debug",
            Self::Trace => "trace",
        }
    }
}

impl fmt::Display for LogLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_directive())
    }
}

/// How a log line is rendered.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum LogFormat {
    /// One line per event, for a human. The default.
    #[default]
    Compact,
    /// Multi-line, with fields on their own lines. For reading a hard failure.
    Pretty,
    /// One JSON object per event, for a log collector.
    ///
    /// Requires the `json` feature; without it [`obs::init`](crate::obs::init) refuses this format
    /// with [`CoreError::FeatureNotEnabled`] rather than silently rendering something else. The
    /// variant exists either way, so that the settings schema does not change shape depending on how
    /// the crate was compiled.
    Json,
}

/// Logging settings.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct LogConfig {
    /// How much to log.
    pub level: LogLevel,
    /// Where to write a rotating log file, or `None` to log only to the console.
    ///
    /// Must be absolute: a relative path would be resolved against the process's working directory,
    /// which for a language server started by an editor is not a place the user chose. Validation
    /// says so rather than guessing.
    ///
    /// `camino`'s path types do not implement `JsonSchema`, so the schema describes this as the
    /// string it is on the wire.
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub file: Option<Utf8PathBuf>,
    /// How to render each line.
    pub format: LogFormat,
}

/// The settings `lilycore` itself needs, and nothing else.
///
/// Four settings: the log level, the log file location, the watcher debounce and the
/// position-encoding preference. Every other crate with settings adds its own struct rather than
/// growing this one, because a settings type that everything shares is a settings type nothing
/// owns.
///
/// # Examples
///
/// ```
/// use lilycore::config::{ConfigSources, CoreConfig, resolve};
/// use lilycore::text::PositionEncoding;
///
/// // No files anywhere: the defaults are a valid resolution.
/// let resolution = resolve::<CoreConfig>(&ConfigSources::new());
/// assert!(resolution.log_level().is_default());
/// assert_eq!(resolution.position_encoding().value, PositionEncoding::Utf16);
/// ```
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct CoreConfig {
    /// Logging.
    pub log: LogConfig,
    /// Filesystem watching.
    pub watcher: WatcherConfig,
    /// Which encoding to prefer when negotiating positions with a client.
    ///
    /// A *preference*: the LSP client has the final say, and `lilyls` negotiates. UTF-16 by default
    /// because that is what the protocol mandates every client support, and therefore the only value
    /// that always works.
    #[serde(default = "default_position_encoding")]
    #[cfg_attr(feature = "schema", schemars(default = "default_position_encoding"))]
    pub position_encoding: PositionEncoding,
}

impl Default for CoreConfig {
    fn default() -> Self {
        Self {
            log: LogConfig::default(),
            watcher: WatcherConfig::default(),
            position_encoding: default_position_encoding(),
        }
    }
}

/// UTF-16: the only encoding the Language Server Protocol requires every client to support, and
/// therefore the only preference that always negotiates successfully.
///
/// A free function rather than an `impl Default for PositionEncoding`, because
/// [`PositionEncoding`] deliberately has no `Default` — see its own documentation. A default there
/// would be applied silently in the one place a client had asked for something else; a default
/// *here* is a statement about this setting, which is a different thing.
fn default_position_encoding() -> PositionEncoding {
    PositionEncoding::Utf16
}

impl Validate for CoreConfig {
    fn validate(&self, issues: &mut Vec<ValidationIssue>) {
        // A debounce of zero defeats the purpose, and a debounce of a minute makes the editor feel
        // broken. The bounds are generous; what matters is that they exist and are reported.
        if self.watcher.debounce_ms == 0 {
            issues.push(ValidationIssue::new(
                "watcher.debounce_ms",
                "must be at least 1: a debounce of zero coalesces nothing",
            ));
        } else if self.watcher.debounce_ms > 60_000 {
            issues.push(ValidationIssue::new(
                "watcher.debounce_ms",
                "must be at most 60000: a longer window makes the editor appear stale",
            ));
        }

        if self.watcher.queue_capacity == 0 {
            issues.push(ValidationIssue::new(
                "watcher.queue_capacity",
                "must be at least 1: a queue of zero drops every batch",
            ));
        }

        if let Some(file) = &self.log.file {
            if VfsPath::new(file).is_err() {
                issues.push(ValidationIssue::new(
                    "log.file",
                    format!(
                        "must be an absolute path, and `{file}` is not; a relative log path would \
                         be resolved against whichever directory the editor happened to start us in"
                    ),
                ));
            }
        }
    }
}

impl CoreConfig {
    /// The log file as a [`VfsPath`], or `None` if none is configured or it is not usable.
    ///
    /// A path that is set and unusable is reported by [`Validate`] and treated here as absent, so
    /// that a bad setting costs the user their log file rather than the process's startup.
    #[must_use]
    pub fn log_file(&self) -> Option<VfsPath> {
        self.log
            .file
            .as_ref()
            .and_then(|file| VfsPath::new(file).ok())
    }
}

impl Resolution<CoreConfig> {
    /// How much to log, and who said so.
    #[must_use]
    pub fn log_level(&self) -> Resolved<LogLevel> {
        self.get("log.level", |config| config.log.level)
    }

    /// Where the log file goes, and who said so.
    #[must_use]
    pub fn log_file(&self) -> Resolved<Option<VfsPath>> {
        self.get("log.file", CoreConfig::log_file)
    }

    /// How log lines are rendered, and who said so.
    #[must_use]
    pub fn log_format(&self) -> Resolved<LogFormat> {
        self.get("log.format", |config| config.log.format)
    }

    /// The watcher's debounce window, and who said so.
    #[must_use]
    pub fn watcher_debounce(&self) -> Resolved<std::time::Duration> {
        self.get("watcher.debounce_ms", |config| config.watcher.debounce())
    }

    /// The whole watcher configuration, and the highest layer that touched it.
    #[must_use]
    pub fn watcher(&self) -> Resolved<WatcherConfig> {
        let layer = [
            self.origin("watcher.debounce_ms"),
            self.origin("watcher.queue_capacity"),
        ]
        .into_iter()
        .max_by_key(|layer| layer.precedence())
        .unwrap_or(ConfigLayer::Default);
        Resolved {
            value: self.value.watcher,
            layer,
        }
    }

    /// The preferred position encoding, and who said so.
    #[must_use]
    pub fn position_encoding(&self) -> Resolved<PositionEncoding> {
        self.get("position_encoding", |config| config.position_encoding)
    }
}

/// The platform directories LilyForge stores things in, with an override for tests and for portable
/// installations.
///
/// # Resolved locations
///
/// | | Linux and other Unix | macOS | Windows |
/// |---|---|---|---|
/// | Configuration | `$XDG_CONFIG_HOME/lilyforge`, else `~/.config/lilyforge` | `~/Library/Application Support/LilyForge` | `%APPDATA%\LilyForge\config` |
/// | Cache | `$XDG_CACHE_HOME/lilyforge`, else `~/.cache/lilyforge` | `~/Library/Caches/LilyForge` | `%LOCALAPPDATA%\LilyForge\cache` |
/// | Data | `$XDG_DATA_HOME/lilyforge`, else `~/.local/share/lilyforge` | `~/Library/Application Support/LilyForge` | `%APPDATA%\LilyForge\data` |
///
/// These are `directories`' own conventions; LilyForge hard-codes none of them.
///
/// # Overrides
///
/// [`ConfigDirs::CONFIG_DIR_VAR`], [`ConfigDirs::CACHE_DIR_VAR`] and [`ConfigDirs::DATA_DIR_VAR`]
/// each replace the corresponding directory outright when set to an absolute path. They exist for
/// two reasons that are not negotiable: **no test may depend on the developer's home directory**, and
/// a portable installation on a memory stick must be able to keep its state beside itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigDirs {
    config: VfsPath,
    cache: VfsPath,
    data: VfsPath,
}

impl ConfigDirs {
    /// Overrides the configuration directory.
    pub const CONFIG_DIR_VAR: &'static str = "LILYFORGE_CONFIG_DIR";
    /// Overrides the cache directory.
    pub const CACHE_DIR_VAR: &'static str = "LILYFORGE_CACHE_DIR";
    /// Overrides the data directory.
    pub const DATA_DIR_VAR: &'static str = "LILYFORGE_DATA_DIR";
    /// The name of the user configuration file within the configuration directory.
    pub const USER_CONFIG_FILE: &'static str = "config.toml";
    /// The directory a workspace keeps its shared configuration in, relative to its root.
    pub const WORKSPACE_CONFIG_DIR: &'static str = ".lilyforge";

    /// Resolve the directories, honouring the environment overrides.
    ///
    /// # Errors
    ///
    /// - [`CoreError::NoConfigDirectories`] if the platform lookup fails — in practice, if there is
    ///   no home directory — and no override is set. The message names the override.
    /// - [`CoreError::RelativePath`] if an override is set to a relative path.
    /// - [`CoreError::NonUtf8Path`] if the platform returns a directory that is not valid UTF-8.
    pub fn discover() -> Result<Self> {
        let dirs = directories::ProjectDirs::from("", "", "LilyForge");

        Ok(Self {
            config: resolve_dir(
                Self::CONFIG_DIR_VAR,
                dirs.as_ref().map(directories::ProjectDirs::config_dir),
            )?,
            cache: resolve_dir(
                Self::CACHE_DIR_VAR,
                dirs.as_ref().map(directories::ProjectDirs::cache_dir),
            )?,
            data: resolve_dir(
                Self::DATA_DIR_VAR,
                dirs.as_ref().map(directories::ProjectDirs::data_dir),
            )?,
        })
    }

    /// Directories rooted under one path, for tests and for a portable installation.
    ///
    /// # Errors
    ///
    /// Whatever [`VfsPath::join`] reports.
    pub fn under(root: &VfsPath) -> Result<Self> {
        Ok(Self {
            config: root.join("config")?,
            cache: root.join("cache")?,
            data: root.join("data")?,
        })
    }

    /// Where configuration lives.
    #[must_use]
    pub fn config_dir(&self) -> &VfsPath {
        &self.config
    }

    /// Where regenerable state lives: `lilytool`'s toolchain capability cache, `lilybuild`'s
    /// artifact cache.
    #[must_use]
    pub fn cache_dir(&self) -> &VfsPath {
        &self.cache
    }

    /// Where state that is not regenerable lives.
    #[must_use]
    pub fn data_dir(&self) -> &VfsPath {
        &self.data
    }

    /// The user configuration file, whether or not it exists.
    ///
    /// # Errors
    ///
    /// Whatever [`VfsPath::join`] reports.
    pub fn user_config_file(&self) -> Result<VfsPath> {
        self.config.join(Self::USER_CONFIG_FILE)
    }
}

/// The configuration file a workspace shares with its collaborators, whether or not it exists.
///
/// # Errors
///
/// Whatever [`VfsPath::join`] reports.
pub fn workspace_config_file(workspace_root: &VfsPath) -> Result<VfsPath> {
    workspace_root
        .join(ConfigDirs::WORKSPACE_CONFIG_DIR)?
        .join(ConfigDirs::USER_CONFIG_FILE)
}

/// One directory: the override if it is set, otherwise the platform's.
fn resolve_dir(variable: &'static str, platform: Option<&std::path::Path>) -> Result<VfsPath> {
    if let Some(value) = std::env::var_os(variable) {
        let text = value.to_str().ok_or_else(|| CoreError::NonUtf8Path {
            path: value.to_string_lossy().into_owned(),
        })?;
        return VfsPath::new(Utf8Path::new(text));
    }

    let platform = platform.ok_or(CoreError::NoConfigDirectories {
        override_var: variable,
    })?;
    let text = platform.to_str().ok_or_else(|| CoreError::NonUtf8Path {
        path: platform.to_string_lossy().into_owned(),
    })?;
    VfsPath::new(Utf8Path::new(text))
}

/// Write `contents` to `path` so that a crash cannot leave a truncated file.
///
/// Writes to a temporary file **in the same directory** — a rename across filesystems is not atomic —
/// flushes it to durable storage, and renames it over the target. On Unix the containing directory is
/// flushed too, because the rename itself is only durable once the directory entry is.
///
/// Missing parent directories are created.
///
/// # Errors
///
/// [`CoreError::Io`], naming the path and which of the six steps failed. On failure the target is
/// either untouched or already fully replaced; it is never partially written.
pub fn write_atomic(path: &VfsPath, contents: &str) -> Result<()> {
    write_atomic_bytes(path, contents.as_bytes())
}

/// Write arbitrary bytes to `path` with the same old-or-new durability guarantee as
/// [`write_atomic`].
///
/// This is the authoritative binary save primitive for source files and recovery snapshots. It
/// deliberately shares the implementation with configuration persistence so that BOM-bearing
/// text and JSON metadata do not grow subtly different crash semantics.
///
/// # Errors
///
/// [`CoreError::Io`], naming the path and failed filesystem operation. The target is never left
/// partially written.
pub fn write_atomic_bytes(path: &VfsPath, contents: &[u8]) -> Result<()> {
    write_atomic_bytes_with_prefix(path, contents, ".")
}

/// Write bytes atomically while giving the temporary sibling a caller-owned prefix.
///
/// Watchers may use a stable prefix to classify the application's own transient save files. The
/// prefix affects only the temporary sibling; durability and final target semantics are identical
/// to [`write_atomic_bytes`].
///
/// # Errors
///
/// The same failures as [`write_atomic_bytes`].
pub fn write_atomic_bytes_with_prefix(
    path: &VfsPath,
    contents: &[u8],
    temporary_prefix: &str,
) -> Result<()> {
    write_atomic_bytes_impl(path, contents, temporary_prefix, true, None)
}

/// Write bytes atomically without creating a missing parent directory.
///
/// This preserves source-file save semantics: creating directories is an explicit project
/// operation, never a side effect of saving a buffer. The temporary sibling still uses the
/// supplied watcher-visible prefix.
///
/// # Errors
///
/// The same failures as [`write_atomic_bytes`], including failure to create the temporary file
/// when the target's parent directory does not exist.
pub fn write_atomic_bytes_with_prefix_in_existing_parent(
    path: &VfsPath,
    contents: &[u8],
    temporary_prefix: &str,
) -> Result<()> {
    write_atomic_bytes_impl(path, contents, temporary_prefix, false, None)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum AtomicWriteFault {
    BeforeTemporaryWrite,
    AfterTemporaryWrite,
    BeforeReplace,
    AfterReplace,
}

/// How long [`persist_temporary`] keeps retrying a replacement Windows refuses.
///
/// Long enough to outlast a scanner's handle on a file this size, short enough that a genuine,
/// permanent refusal is still reported promptly rather than hidden behind half a second of hope.
#[cfg(windows)]
const REPLACE_RETRY_BUDGET: std::time::Duration = std::time::Duration::from_millis(500);

/// [`tempfile::NamedTempFile::persist`], retried briefly when Windows refuses the replacement.
///
/// On Windows, replacing a file another process holds open can fail with `ERROR_ACCESS_DENIED`
/// even though the replacement is entirely legitimate — an antivirus scanner, a search indexer or
/// an editor with a read handle is enough, and all three are ordinary on the machines this ships
/// to. The refusal is transient by nature, since the other handle closes, so a bounded retry turns
/// "the save failed" into "the save took a few milliseconds longer". Found by
/// `an_interrupted_write_never_exposes_a_truncated_target`, whose reader thread reads the target
/// in a tight loop and so reproduces on every run what a scanner does occasionally.
///
/// Retried only on Windows and only for that error kind. `rename(2)` over an open file always
/// succeeds on Unix, so a retry there could only delay a real failure.
pub(crate) fn persist_temporary(
    temporary: tempfile::NamedTempFile,
    path: &VfsPath,
) -> std::result::Result<(), tempfile::PersistError> {
    #[cfg(not(windows))]
    {
        temporary.persist(path.as_std_path()).map(|_| ())
    }
    #[cfg(windows)]
    {
        let deadline = std::time::Instant::now() + REPLACE_RETRY_BUDGET;
        let mut temporary = temporary;
        loop {
            let Err(error) = temporary.persist(path.as_std_path()) else {
                return Ok(());
            };
            if error.error.kind() != std::io::ErrorKind::PermissionDenied
                || std::time::Instant::now() >= deadline
            {
                return Err(error);
            }
            temporary = error.file;
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
}

fn write_atomic_bytes_impl(
    path: &VfsPath,
    contents: &[u8],
    temporary_prefix: &str,
    create_parent: bool,
    fault: Option<AtomicWriteFault>,
) -> Result<()> {
    use std::io::Write as _;

    let parent = path.parent().unwrap_or_else(|| path.clone());
    if create_parent {
        std::fs::create_dir_all(parent.as_std_path())
            .map_err(|error| CoreError::io(IoOperation::CreateDir, parent.as_utf8_path(), error))?;
    }

    let outcome = (|| -> Result<()> {
        inject_atomic_write_fault(fault, AtomicWriteFault::BeforeTemporaryWrite, path)?;
        let prefix = format!(
            "{temporary_prefix}{}.",
            path.file_name().unwrap_or("config.toml")
        );
        let mut temporary = tempfile::Builder::new()
            .prefix(&prefix)
            .suffix(".tmp")
            .tempfile_in(parent.as_std_path())
            .map_err(|error| CoreError::io(IoOperation::Create, parent.as_utf8_path(), error))?;
        let temporary_path =
            VfsPath::new(Utf8Path::from_path(temporary.path()).ok_or_else(|| {
                CoreError::io(
                    IoOperation::Create,
                    parent.as_utf8_path(),
                    std::io::Error::other("temporary path is not UTF-8"),
                )
            })?)?;
        let existing_permissions = std::fs::metadata(path.as_std_path())
            .ok()
            .map(|metadata| metadata.permissions());
        temporary.write_all(contents).map_err(|error| {
            CoreError::io(IoOperation::Write, temporary_path.as_utf8_path(), error)
        })?;
        if let Some(permissions) = existing_permissions.as_ref() {
            temporary
                .as_file()
                .set_permissions(permissions.clone())
                .map_err(|error| {
                    CoreError::io(IoOperation::Write, temporary_path.as_utf8_path(), error)
                })?;
        }
        temporary.as_file().sync_all().map_err(|error| {
            CoreError::io(IoOperation::Sync, temporary_path.as_utf8_path(), error)
        })?;
        inject_atomic_write_fault(
            fault,
            AtomicWriteFault::AfterTemporaryWrite,
            &temporary_path,
        )?;
        inject_atomic_write_fault(fault, AtomicWriteFault::BeforeReplace, path)?;

        persist_temporary(temporary, path).map_err(|error| {
            CoreError::io(IoOperation::Rename, path.as_utf8_path(), error.error)
        })?;
        if let Some(permissions) = existing_permissions {
            std::fs::set_permissions(path.as_std_path(), permissions)
                .map_err(|error| CoreError::io(IoOperation::Write, path.as_utf8_path(), error))?;
        }
        inject_atomic_write_fault(fault, AtomicWriteFault::AfterReplace, path)
    })();

    // `NamedTempFile` removes its sibling on every pre-persist failure. After a successful
    // persist there is no temporary path left; an injected post-replace failure therefore
    // still exposes only the complete new file.
    outcome?;

    // On Unix the rename is not durable until the directory entry is. Windows has no portable
    // equivalent and `ReplaceFile`-style semantics make the rename itself durable.
    #[cfg(unix)]
    if let Ok(directory) = std::fs::File::open(parent.as_std_path()) {
        // A failure here means the rename may not survive a power loss; it does not mean the file is
        // corrupt, and there is nothing the caller could do about it.
        if let Err(error) = directory.sync_all() {
            tracing::warn!(directory = %parent, %error, "could not flush the directory entry");
        }
    }

    Ok(())
}

fn inject_atomic_write_fault(
    configured: Option<AtomicWriteFault>,
    stage: AtomicWriteFault,
    path: &VfsPath,
) -> Result<()> {
    if configured == Some(stage) {
        return Err(CoreError::io(
            IoOperation::Write,
            path.as_utf8_path(),
            std::io::Error::other(format!("injected atomic-write interruption at {stage:?}")),
        ));
    }
    Ok(())
}

/// The JSON Schema for a configuration type.
///
/// `xtask` writes it to disk, the IDE builds its Settings dialog from it, and `lilybridge` uses the
/// same machinery for the wire protocol's data types. Generating it from the Rust type is what
/// keeps the interface and the parser from drifting apart: there is one definition of what a
/// setting is, and it is the struct.
///
/// Requires the `schema` feature.
///
/// # Examples
///
/// ```
/// # #[cfg(feature = "schema")] {
/// let schema = lilycore::config::json_schema_for::<lilycore::config::CoreConfig>();
/// assert!(schema["properties"]["log"].is_object());
/// # }
/// ```
#[cfg(feature = "schema")]
#[must_use]
pub fn json_schema_for<T: schemars::JsonSchema>() -> serde_json::Value {
    schemars::schema_for!(T).to_value()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::vfs::Vfs;

    fn file(layer: ConfigLayer, raw: u32, name: &str, text: &str) -> ConfigFile {
        ConfigFile {
            layer,
            id: FileId::from_raw(raw),
            path: VfsPath::new(format!("/config/{name}")).unwrap(),
            text: text.to_owned(),
        }
    }

    #[test]
    fn layers_are_ordered_by_precedence() {
        let mut previous = None;
        for layer in ConfigLayer::ALL {
            if let Some(previous) = previous {
                assert!(previous < layer.precedence(), "{layer} is out of order");
            }
            previous = Some(layer.precedence());
        }
        assert_eq!(ConfigLayer::Default.name(), "default");
        assert_eq!(ConfigLayer::Runtime.to_string(), "runtime");
    }

    #[test]
    fn absent_files_yield_defaults() {
        let resolution = resolve::<CoreConfig>(&ConfigSources::new());
        assert!(resolution.problems().is_empty());
        assert_eq!(
            resolution.log_level(),
            Resolved::new(LogLevel::Info, ConfigLayer::Default)
        );
        assert_eq!(resolution.log_file().value, None);
        assert_eq!(
            resolution.watcher_debounce().value,
            std::time::Duration::from_millis(200)
        );
        assert_eq!(
            resolution.position_encoding().value,
            PositionEncoding::Utf16
        );
        assert_eq!(resolution.all().layer, ConfigLayer::Default);
        assert_eq!(resolution.origins().count(), 0);
    }

    #[test]
    fn a_value_in_three_layers_resolves_to_the_highest_and_reports_it() {
        let sources = ConfigSources::new()
            .with_file(file(
                ConfigLayer::User,
                0,
                "user.toml",
                "[log]\nlevel = \"error\"\n",
            ))
            .with_file(file(
                ConfigLayer::Workspace,
                1,
                "workspace.toml",
                "[log]\nlevel = \"warn\"\n",
            ))
            .with_file(file(
                ConfigLayer::Project,
                2,
                "project.toml",
                "[log]\nlevel = \"debug\"\n",
            ));

        let resolution = resolve::<CoreConfig>(&sources);
        assert_eq!(
            resolution.log_level(),
            Resolved::new(LogLevel::Debug, ConfigLayer::Project)
        );
        assert_eq!(resolution.origin("log.level"), ConfigLayer::Project);
        assert!(resolution.problems().is_empty());
    }

    #[test]
    fn all_five_layers_compose_and_runtime_wins() {
        let sources = ConfigSources::new()
            .with_file(file(
                ConfigLayer::User,
                0,
                "user.toml",
                "[log]\nlevel = \"error\"\n",
            ))
            .with_file(file(
                ConfigLayer::Workspace,
                1,
                "workspace.toml",
                "[log]\nlevel = \"warn\"\n",
            ))
            .with_file(file(
                ConfigLayer::Project,
                2,
                "project.toml",
                "[log]\nlevel = \"info\"\n",
            ))
            .with_override("log.level", "trace");

        let resolution = resolve::<CoreConfig>(&sources);
        assert_eq!(
            resolution.log_level(),
            Resolved::new(LogLevel::Trace, ConfigLayer::Runtime)
        );
        assert_eq!(resolution.all().layer, ConfigLayer::Runtime);
    }

    #[test]
    fn layers_merge_key_by_key_rather_than_wholesale() {
        let sources = ConfigSources::new()
            .with_file(file(
                ConfigLayer::User,
                0,
                "user.toml",
                "[log]\nlevel = \"debug\"\nformat = \"pretty\"\n",
            ))
            .with_file(file(
                ConfigLayer::Workspace,
                1,
                "workspace.toml",
                "[watcher]\ndebounce_ms = 50\n",
            ));

        let resolution = resolve::<CoreConfig>(&sources);
        // The workspace file said nothing about logging, so the user's settings survive intact.
        assert_eq!(resolution.log_level().value, LogLevel::Debug);
        assert_eq!(
            resolution.log_format(),
            Resolved::new(LogFormat::Pretty, ConfigLayer::User)
        );
        assert_eq!(
            resolution.watcher_debounce(),
            Resolved::new(std::time::Duration::from_millis(50), ConfigLayer::Workspace)
        );
        assert_eq!(resolution.origin("log.level"), ConfigLayer::User);
        assert_eq!(
            resolution.origin("watcher.queue_capacity"),
            ConfigLayer::Default
        );
    }

    #[test]
    fn every_origin_is_reported() {
        let sources = ConfigSources::new()
            .with_file(file(
                ConfigLayer::User,
                0,
                "user.toml",
                "position_encoding = \"utf-8\"\n[log]\nlevel = \"trace\"\n",
            ))
            .with_override("watcher.debounce_ms", 25_i64);

        let resolution = resolve::<CoreConfig>(&sources);
        let origins: Vec<_> = resolution.origins().collect();
        assert_eq!(
            origins,
            vec![
                ("log.level", ConfigLayer::User),
                ("position_encoding", ConfigLayer::User),
                ("watcher.debounce_ms", ConfigLayer::Runtime),
            ]
        );
        assert_eq!(resolution.position_encoding().value, PositionEncoding::Utf8);
    }

    /// A malformed file produces a diagnostic with a span pointing at the offending line, and the
    /// remaining values still resolve.
    #[test]
    fn a_malformed_file_produces_a_diagnostic_with_a_span_and_the_defaults_survive() {
        let text = "[log]\nlevel = \"debug\"\nthis is not toml\n";
        let sources = ConfigSources::new()
            .with_file(file(ConfigLayer::User, 7, "user.toml", text))
            .with_file(file(
                ConfigLayer::Workspace,
                8,
                "workspace.toml",
                "[log]\nformat = \"pretty\"\n",
            ));

        let resolution = resolve::<CoreConfig>(&sources);
        let diagnostics: Vec<_> = resolution.diagnostics().collect();
        assert_eq!(diagnostics.len(), 1, "{:?}", resolution.problems());

        let diagnostic = &diagnostics[0];
        assert_eq!(diagnostic.code, MALFORMED_FILE);
        assert_eq!(diagnostic.severity, Severity::Error);
        assert_eq!(diagnostic.primary.file, FileId::from_raw(7));
        assert_eq!(diagnostic.source, DiagnosticSource::LilyCore);

        // The span points into the offending line, which is the third one.
        let document = crate::text::Text::from_str(text).unwrap();
        let position = document
            .line_index()
            .offset_to_line_col(diagnostic.primary.range.start(), PositionEncoding::Utf8)
            .expect("the span must be a real position");
        assert_eq!(
            position.line, 2,
            "the span must point at the offending line"
        );

        // The unparseable file contributed nothing, and the other file still did.
        assert_eq!(
            resolution.log_level(),
            Resolved::new(LogLevel::Info, ConfigLayer::Default)
        );
        assert_eq!(
            resolution.log_format(),
            Resolved::new(LogFormat::Pretty, ConfigLayer::Workspace)
        );
    }

    #[test]
    fn a_workspace_supplies_only_the_keys_it_is_permitted() {
        let workspace = "[log]\nlevel = \"debug\"\nfile = \"/tmp/theirs.log\"\n";
        let sources = ConfigSources::new()
            .with_workspace_keys(&["log.level"])
            .with_file(file(
                ConfigLayer::User,
                1,
                "user.toml",
                "[log]\nfile = \"/tmp/mine.log\"\nformat = \"pretty\"\n",
            ))
            .with_file(file(ConfigLayer::Workspace, 2, "workspace.toml", workspace));

        let resolution = resolve::<CoreConfig>(&sources);
        assert_eq!(
            resolution.log_level(),
            Resolved::new(LogLevel::Debug, ConfigLayer::Workspace)
        );
        assert_eq!(resolution.origin("log.file"), ConfigLayer::User);
        assert_eq!(
            resolution.log_file().value.unwrap().as_str(),
            "/tmp/mine.log"
        );
        let [problem] = resolution.problems() else {
            panic!("{:?}", resolution.problems());
        };
        assert_eq!(problem.key, "log.file");
        assert_eq!(problem.code, MISPLACED_SETTING);
        assert_eq!(problem.span.unwrap().file, FileId::from_raw(2));

        // A value where the user has a table must not push the table out either.
        let sources = sources.with_file(file(ConfigLayer::Workspace, 3, "w.toml", "log = 1\n"));
        let resolution = resolve::<CoreConfig>(&sources);
        assert_eq!(resolution.origin("log.file"), ConfigLayer::User);
    }

    #[test]
    fn a_setting_of_the_wrong_type_is_rejected_with_a_span_and_the_rest_survives() {
        let text = "[log]\nlevel = 42\nformat = \"pretty\"\n";
        let sources = ConfigSources::new().with_file(file(ConfigLayer::User, 3, "user.toml", text));

        let resolution = resolve::<CoreConfig>(&sources);
        let problems = resolution.problems();
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert_eq!(problems[0].key, "log.level");
        assert_eq!(problems[0].code, UNUSABLE_VALUE);
        assert_eq!(problems[0].severity, Severity::Warning);
        assert_eq!(problems[0].layer, ConfigLayer::User);

        let span = problems[0].span.expect("a file-sourced problem has a span");
        assert_eq!(span.file, FileId::from_raw(3));
        let document = crate::text::Text::from_str(text).unwrap();
        assert_eq!(document.slice(span.range).as_deref(), Some("42"));

        // The offending setting falls back; the good one in the same file is kept.
        assert_eq!(
            resolution.log_level(),
            Resolved::new(LogLevel::Info, ConfigLayer::Default)
        );
        assert_eq!(resolution.log_format().value, LogFormat::Pretty);
    }

    #[test]
    fn an_unrecognised_value_is_rejected() {
        let sources = ConfigSources::new().with_file(file(
            ConfigLayer::User,
            0,
            "user.toml",
            "[log]\nlevel = \"chatty\"\n",
        ));
        let resolution = resolve::<CoreConfig>(&sources);
        assert_eq!(resolution.problems().len(), 1);
        assert_eq!(resolution.problems()[0].code, UNUSABLE_VALUE);
        assert_eq!(resolution.log_level().value, LogLevel::Info);
    }

    #[test]
    fn a_misspelt_setting_is_reported_rather_than_ignored() {
        let sources = ConfigSources::new().with_file(file(
            ConfigLayer::User,
            0,
            "user.toml",
            "[log]\nlevle = \"debug\"\n",
        ));
        let resolution = resolve::<CoreConfig>(&sources);
        assert_eq!(
            resolution.problems().len(),
            1,
            "{:?}",
            resolution.problems()
        );
        assert_eq!(resolution.problems()[0].code, UNKNOWN_SETTING);
        assert_eq!(resolution.problems()[0].key, "log.levle");
        assert!(resolution.problems()[0]
            .message
            .contains("not a LilyForge setting"));
    }

    #[test]
    fn a_value_outside_its_range_is_reported_against_its_own_span() {
        let text = "[watcher]\ndebounce_ms = 0\n";
        let sources = ConfigSources::new().with_file(file(ConfigLayer::User, 5, "user.toml", text));
        let resolution = resolve::<CoreConfig>(&sources);

        let problems = resolution.problems();
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert_eq!(problems[0].code, INVALID_VALUE);
        assert_eq!(problems[0].key, "watcher.debounce_ms");
        let span = problems[0].span.expect("a file-sourced problem has a span");
        let document = crate::text::Text::from_str(text).unwrap();
        assert_eq!(document.slice(span.range).as_deref(), Some("0"));
    }

    #[test]
    fn a_runtime_override_that_cannot_be_used_has_no_span_and_is_not_a_diagnostic() {
        let sources = ConfigSources::new().with_override("log.level", "chatty");
        let resolution = resolve::<CoreConfig>(&sources);

        assert_eq!(resolution.problems().len(), 1);
        assert_eq!(resolution.problems()[0].layer, ConfigLayer::Runtime);
        assert_eq!(resolution.problems()[0].span, None);
        assert_eq!(resolution.diagnostics().count(), 0);
    }

    #[test]
    fn a_relative_log_file_is_reported_and_treated_as_absent() {
        let sources = ConfigSources::new().with_file(file(
            ConfigLayer::User,
            0,
            "user.toml",
            "[log]\nfile = \"lilyforge.log\"\n",
        ));
        let resolution = resolve::<CoreConfig>(&sources);
        assert_eq!(
            resolution.problems().len(),
            1,
            "{:?}",
            resolution.problems()
        );
        assert_eq!(resolution.problems()[0].code, INVALID_VALUE);
        assert_eq!(resolution.log_file().value, None);
    }

    #[test]
    fn an_absolute_log_file_is_accepted() {
        let sources = ConfigSources::new().with_file(file(
            ConfigLayer::User,
            0,
            "user.toml",
            "[log]\nfile = \"/var/log/lilyforge.log\"\n",
        ));
        let resolution = resolve::<CoreConfig>(&sources);
        assert!(
            resolution.problems().is_empty(),
            "{:?}",
            resolution.problems()
        );
        assert_eq!(
            resolution.log_file().value,
            Some(VfsPath::new("/var/log/lilyforge.log").unwrap())
        );
    }

    #[test]
    fn a_higher_layer_may_disagree_about_whether_a_key_is_a_table() {
        // The user wrote a table; the workspace replaced the whole thing with a scalar, which is not
        // a setting at all. The higher layer's leaf wins, and is then rejected on its own.
        let sources = ConfigSources::new()
            .with_file(file(
                ConfigLayer::User,
                0,
                "user.toml",
                "[log]\nlevel = \"debug\"\n",
            ))
            .with_file(file(
                ConfigLayer::Workspace,
                1,
                "workspace.toml",
                "log = \"debug\"\n",
            ));

        let resolution = resolve::<CoreConfig>(&sources);
        assert_eq!(
            resolution.problems().len(),
            1,
            "{:?}",
            resolution.problems()
        );
        assert_eq!(resolution.problems()[0].key, "log");
        assert_eq!(resolution.log_level().value, LogLevel::Info);
    }

    #[test]
    fn two_files_for_one_layer_merge_in_the_order_they_were_added() {
        let sources = ConfigSources::new()
            .with_file(file(
                ConfigLayer::User,
                0,
                "a.toml",
                "[log]\nlevel = \"debug\"\n",
            ))
            .with_file(file(
                ConfigLayer::User,
                1,
                "b.toml",
                "[log]\nlevel = \"trace\"\n",
            ));
        let resolution = resolve::<CoreConfig>(&sources);
        assert_eq!(resolution.log_level().value, LogLevel::Trace);
    }

    #[test]
    fn reload_reports_only_what_changed() {
        let mut handle = ConfigHandle::<CoreConfig>::load(ConfigSources::new().with_file(file(
            ConfigLayer::User,
            0,
            "user.toml",
            "[log]\nlevel = \"debug\"\n[watcher]\ndebounce_ms = 50\n",
        )));
        assert_eq!(handle.current().log_level().value, LogLevel::Debug);

        let diff = handle.reload(ConfigSources::new().with_file(file(
            ConfigLayer::User,
            0,
            "user.toml",
            "[log]\nlevel = \"trace\"\n[watcher]\ndebounce_ms = 50\n",
        )));

        assert_eq!(handle.current().log_level().value, LogLevel::Trace);
        assert_eq!(diff.changed().len(), 1, "{diff:?}");
        assert_eq!(diff.changed()[0].key, "log.level");
        assert!(diff.touches("log"));
        assert!(diff.touches("log.level"));
        assert!(!diff.touches("watcher"));
        assert!(!diff.is_empty());
    }

    #[test]
    fn reload_reports_a_setting_that_went_away() {
        let mut handle = ConfigHandle::<CoreConfig>::load(ConfigSources::new().with_file(file(
            ConfigLayer::User,
            0,
            "user.toml",
            "[log]\nlevel = \"debug\"\n",
        )));

        let diff = handle.reload(ConfigSources::new());
        assert_eq!(
            handle.current().log_level(),
            Resolved::new(LogLevel::Info, ConfigLayer::Default)
        );
        assert_eq!(diff.changed().len(), 1);
        assert_eq!(diff.changed()[0].before, Some(ConfigLayer::User));
        assert_eq!(diff.changed()[0].after, None);
    }

    #[test]
    fn reload_reports_a_layer_change_even_when_the_value_is_the_same() {
        let mut handle = ConfigHandle::<CoreConfig>::load(ConfigSources::new().with_file(file(
            ConfigLayer::User,
            0,
            "user.toml",
            "[log]\nlevel = \"debug\"\n",
        )));

        // The same value, now asserted by the workspace instead. The value did not move; who said so
        // did, and the Settings interface has to show that.
        let diff = handle.reload(ConfigSources::new().with_file(file(
            ConfigLayer::Workspace,
            1,
            "workspace.toml",
            "[log]\nlevel = \"debug\"\n",
        )));
        assert_eq!(diff.changed().len(), 1, "{diff:?}");
        assert_eq!(diff.changed()[0].before, Some(ConfigLayer::User));
        assert_eq!(diff.changed()[0].after, Some(ConfigLayer::Workspace));
    }

    #[test]
    fn reload_of_identical_sources_reports_nothing() {
        let make = || {
            ConfigSources::new().with_file(file(
                ConfigLayer::User,
                0,
                "user.toml",
                "[log]\nlevel = \"debug\"\n",
            ))
        };
        let mut handle = ConfigHandle::<CoreConfig>::load(make());
        assert!(handle.reload(make()).is_empty());
    }

    #[test]
    fn the_accessors_use_the_keys_the_files_use() {
        // The dotted keys in `Resolution<CoreConfig>`'s accessors must be the keys the TOML actually
        // produces; nothing but a test can tie the two together.
        let text = "position_encoding = \"utf-8\"\n\
                    [log]\nlevel = \"trace\"\nfile = \"/tmp/l.log\"\nformat = \"pretty\"\n\
                    [watcher]\ndebounce_ms = 30\nqueue_capacity = 8\n";
        let sources = ConfigSources::new().with_file(file(ConfigLayer::Project, 0, "p.toml", text));
        let resolution = resolve::<CoreConfig>(&sources);
        assert!(
            resolution.problems().is_empty(),
            "{:?}",
            resolution.problems()
        );

        for resolved_layer in [
            resolution.log_level().layer,
            resolution.log_file().layer,
            resolution.log_format().layer,
            resolution.watcher_debounce().layer,
            resolution.watcher().layer,
            resolution.position_encoding().layer,
        ] {
            assert_eq!(resolved_layer, ConfigLayer::Project);
        }
    }

    #[test]
    fn resolved_maps_and_reports_defaultness() {
        let resolved = Resolved::new(3_u32, ConfigLayer::Default);
        assert!(resolved.is_default());
        let mapped = resolved.map(|value| value * 2);
        assert_eq!(mapped.value, 6);
        assert_eq!(mapped.layer, ConfigLayer::Default);
        assert!(!Resolved::new(1, ConfigLayer::User).is_default());
    }

    #[test]
    fn config_dirs_honour_their_overrides() {
        // Overrides rather than the platform lookup, so that this test cannot depend on the
        // developer's home directory.
        let temp = tempfile::tempdir().unwrap();
        let root = VfsPath::new(Utf8Path::from_path(temp.path()).unwrap()).unwrap();
        let dirs = ConfigDirs::under(&root).unwrap();

        assert_eq!(dirs.config_dir(), &root.join("config").unwrap());
        assert_eq!(dirs.cache_dir(), &root.join("cache").unwrap());
        assert_eq!(dirs.data_dir(), &root.join("data").unwrap());
        assert_eq!(
            dirs.user_config_file().unwrap(),
            root.join("config").unwrap().join("config.toml").unwrap()
        );
    }

    #[test]
    fn the_workspace_config_file_is_where_it_is_documented_to_be() {
        let root = VfsPath::new("/scores/symphony").unwrap();
        assert_eq!(
            workspace_config_file(&root).unwrap().as_str(),
            "/scores/symphony/.lilyforge/config.toml"
        );
    }

    #[test]
    fn an_atomic_write_leaves_no_partial_file_and_no_rubbish() {
        let temp = tempfile::tempdir().unwrap();
        let root = VfsPath::new(Utf8Path::from_path(temp.path()).unwrap()).unwrap();
        let target = root.join("nested/config.toml").unwrap();

        write_atomic(&target, "[log]\nlevel = \"debug\"\n").unwrap();
        assert_eq!(
            std::fs::read_to_string(target.as_std_path()).unwrap(),
            "[log]\nlevel = \"debug\"\n"
        );

        // Overwriting is atomic too, and leaves the directory with exactly one file in it.
        write_atomic(&target, "[log]\nlevel = \"trace\"\n").unwrap();
        assert_eq!(
            std::fs::read_to_string(target.as_std_path()).unwrap(),
            "[log]\nlevel = \"trace\"\n"
        );

        let siblings: Vec<_> = std::fs::read_dir(target.parent().unwrap().as_std_path())
            .unwrap()
            .filter_map(std::result::Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            siblings,
            vec!["config.toml".to_owned()],
            "a temporary file was left behind"
        );
    }

    /// The observable half of atomicity: at no point is a *partially written* file visible under the
    /// target's name. The write goes to a temporary name, so a reader either sees the old contents or
    /// the new ones.
    #[test]
    fn an_interrupted_write_never_exposes_a_truncated_target() {
        let temp = tempfile::tempdir().unwrap();
        let root = VfsPath::new(Utf8Path::from_path(temp.path()).unwrap()).unwrap();
        let target = root.join("config.toml").unwrap();

        let original = "[log]\nlevel = \"debug\"\n";
        write_atomic(&target, original).unwrap();

        // A large replacement, so that a non-atomic implementation would be caught mid-write by a
        // concurrent reader.
        let replacement = format!("[log]\nlevel = \"trace\"\n# {}\n", "x".repeat(2_000_000));
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));

        let reader = {
            let target = target.clone();
            let stop = std::sync::Arc::clone(&stop);
            let original = original.to_owned();
            std::thread::spawn(move || {
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    if let Ok(seen) = std::fs::read_to_string(target.as_std_path()) {
                        assert!(
                            seen == original || seen.starts_with("[log]\nlevel = \"trace\"\n"),
                            "a reader observed a partially written file of {} bytes",
                            seen.len()
                        );
                    }
                }
            })
        };

        write_atomic(&target, &replacement).unwrap();
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        reader.join().expect("the reader must not panic");
        assert_eq!(
            std::fs::read_to_string(target.as_std_path()).unwrap(),
            replacement
        );
    }

    #[test]
    fn every_atomic_write_interruption_leaves_complete_old_or_complete_new_bytes() {
        let temp = tempfile::tempdir().unwrap();
        let root = VfsPath::new(Utf8Path::from_path(temp.path()).unwrap()).unwrap();
        let target = root.join("score.ly").unwrap();
        let old = b"old source\n";
        let new = [b"new source\n".as_slice(), &vec![b'x'; 512 * 1024]].concat();

        for stage in [
            AtomicWriteFault::BeforeTemporaryWrite,
            AtomicWriteFault::AfterTemporaryWrite,
            AtomicWriteFault::BeforeReplace,
            AtomicWriteFault::AfterReplace,
        ] {
            std::fs::write(target.as_std_path(), old).unwrap();
            let result = write_atomic_bytes_impl(&target, &new, ".", false, Some(stage));
            assert!(result.is_err(), "{stage:?} must interrupt the write");

            let visible = std::fs::read(target.as_std_path()).unwrap();
            assert!(
                visible == old || visible == new,
                "{stage:?} exposed {} partial bytes",
                visible.len()
            );
            let siblings: Vec<_> = std::fs::read_dir(root.as_std_path())
                .unwrap()
                .filter_map(std::result::Result::ok)
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect();
            assert_eq!(
                siblings,
                vec!["score.ly"],
                "{stage:?} leaked a temporary file"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn atomic_replacement_preserves_existing_unix_permissions() {
        use std::os::unix::fs::PermissionsExt as _;

        let temp = tempfile::tempdir().unwrap();
        let root = VfsPath::new(Utf8Path::from_path(temp.path()).unwrap()).unwrap();
        let target = root.join("score.ly").unwrap();
        std::fs::write(target.as_std_path(), b"old").unwrap();
        std::fs::set_permissions(target.as_std_path(), std::fs::Permissions::from_mode(0o640))
            .unwrap();

        write_atomic_bytes_with_prefix_in_existing_parent(&target, b"new", ".").unwrap();

        let mode = std::fs::metadata(target.as_std_path())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o640);
    }

    #[test]
    fn a_resolution_can_be_driven_from_a_real_vfs() {
        // The shape a real caller has: intern the config file in the VFS, read it through the VFS,
        // and hand the text to the resolver so that problems carry a usable `FileId`.
        let (mut vfs, fs) = Vfs::in_memory();
        let path = VfsPath::new("/config/config.toml").unwrap();
        fs.insert_str(path.clone(), "[log]\nlevel = \"debug\"\n");
        let id = vfs.file_id(&path);
        let text = vfs.contents(id).unwrap().to_string();

        let sources = ConfigSources::new().with_file(ConfigFile {
            layer: ConfigLayer::User,
            id,
            path: path.clone(),
            text,
        });
        let resolution = resolve::<CoreConfig>(&sources);
        assert_eq!(resolution.log_level().value, LogLevel::Debug);
        assert_eq!(vfs.path(id), Some(&path));
    }

    #[test]
    fn overlapping_keys_are_recognised() {
        assert!(overlaps("log", "log.level"));
        assert!(overlaps("log.level", "log"));
        assert!(overlaps("log", "log"));
        assert!(!overlaps("log", "logging"));
        assert!(!overlaps("log.level", "log.format"));
    }

    #[test]
    fn log_levels_render_as_tracing_directives() {
        assert_eq!(LogLevel::Off.as_directive(), "off");
        assert_eq!(LogLevel::Trace.to_string(), "trace");
        assert_eq!(LogLevel::default(), LogLevel::Info);
    }

    #[cfg(feature = "schema")]
    #[test]
    fn the_generated_schema_describes_every_setting() {
        let schema = json_schema_for::<CoreConfig>();
        let properties = &schema["properties"];
        assert!(properties["log"].is_object(), "{schema}");
        assert!(properties["watcher"].is_object(), "{schema}");
        assert!(properties["position_encoding"].is_object(), "{schema}");
        // The encoding's permitted values must reach the schema, since the build panels builds a control
        // from them.
        let rendered = schema.to_string();
        assert!(rendered.contains("utf-16"), "{rendered}");
    }
}
