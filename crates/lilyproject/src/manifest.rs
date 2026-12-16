// SPDX-License-Identifier: MIT OR Apache-2.0

//! `lilyforge.toml`: tolerant parsing, positional diagnostics, comment-preserving writing.
//!
//! Full key-by-key reference: `docs/PROJECTS.md`. Two things worth knowing before reading the
//! code: **a manifest with a defect still parses.** The only hard failure is TOML that is not
//! syntactically valid at all; everything else — an unknown key, a key of the wrong type, a
//! missing `project.name` — becomes a diagnostic in the `LF1xxx` range and the field takes its
//! default, because a project whose manifest was written for a later LilyForge, or has one typo,
//! must stay usable. And **`lilyforge.toml` is not `lilycore::config`'s business**: that module's
//! own documentation says so, so the tolerant walk and the comment-preserving writer here are
//! built directly over [`toml_edit`], not over `lilycore::config`'s layering.

use std::collections::BTreeMap;

use camino::Utf8PathBuf;
use lilycore::diagnostic::{CodeProducer, Diagnostic, DiagnosticCode, DiagnosticSource, Severity};
use lilycore::id::FileId;
use lilycore::span::{Span, TextRange, TextSize};
use lilycore::text::Text;
use lilycore::vfs::{Vfs, VfsPath};
use lilytool::registry::VersionRequirement;

use crate::error::{ProjectError, Result};

/// The manifest file's name at a project root.
pub const MANIFEST_FILE_NAME: &str = "lilyforge.toml";

/// The project a path belongs to: the nearest directory at or above `start` that holds a
/// `lilyforge.toml`, or `None` when no ancestor does.
///
/// This is how a command given only a file finds the project the IDE would have open for it — a
/// file in `parts/` belongs to the project whose manifest is beside `main.ly`, not to `parts/`.
#[must_use]
pub fn find_manifest_root(
    start: &VfsPath,
    filesystem: &dyn lilycore::vfs::FileSystem,
) -> Option<VfsPath> {
    let mut directory = Some(start.clone());
    while let Some(candidate) = directory {
        if candidate
            .join(MANIFEST_FILE_NAME)
            .is_ok_and(|manifest| filesystem.exists(&manifest))
        {
            return Some(candidate);
        }
        directory = candidate.parent();
    }
    None
}

/// `LF1001` — a key this build does not recognise.
pub const UNKNOWN_KEY: DiagnosticCode = DiagnosticCode::new(CodeProducer::LilyProject, 1001);
/// `LF1002` — a required key is missing.
pub const MISSING_REQUIRED_KEY: DiagnosticCode =
    DiagnosticCode::new(CodeProducer::LilyProject, 1002);
/// `LF1003` — a known key holds a value of the wrong type.
pub const WRONG_TYPE: DiagnosticCode = DiagnosticCode::new(CodeProducer::LilyProject, 1003);
/// `LF1004` — `manifest_version` is absent.
pub const MISSING_MANIFEST_VERSION: DiagnosticCode =
    DiagnosticCode::new(CodeProducer::LilyProject, 1004);
/// `LF1005` — `manifest_version` names a version newer than this build understands.
pub const FUTURE_MANIFEST_VERSION: DiagnosticCode =
    DiagnosticCode::new(CodeProducer::LilyProject, 1005);
/// `LF1006` — the document is not syntactically valid TOML at all.
pub const UNPARSEABLE: DiagnosticCode = DiagnosticCode::new(CodeProducer::LilyProject, 1006);
/// `LF1007` — an `[[entry]]` table is missing its required `path`.
pub const ENTRY_MISSING_PATH: DiagnosticCode = DiagnosticCode::new(CodeProducer::LilyProject, 1007);

/// The manifest version this build defines. See [versioning in `docs/PROJECTS.md`][fr3].
///
/// [fr3]: https://github.com/LilyForge/LilyForge/blob/main/docs/PROJECTS.md
pub const CURRENT_VERSION: u32 = 2;

/// The version at which `[[entry]].role` was introduced.
///
/// # Why the version is raised lazily rather than on every write
///
/// A manifest is only ever written back at the version it actually needs — see
/// [`Manifest::required_version`]. A project that declares no role keeps `manifest_version = 1`
/// through any number of structured edits, so an older LilyForge goes on reading it with no
/// `LF1001 unknown key` diagnostic and no degraded mode. Only a project that uses the new key
/// pays the version bump, which is the point at which an older build genuinely cannot represent
/// what the file says.
pub const ROLE_KEY_VERSION: u32 = 2;

const KNOWN_TOP_LEVEL: &[&str] = &[
    "manifest_version",
    "project",
    "lilypond",
    "entry",
    "include",
    "build",
    "files",
];
const KNOWN_PROJECT_KEYS: &[&str] = &["name", "title", "composer", "description", "tags"];
const KNOWN_LILYPOND_KEYS: &[&str] = &["version"];
const KNOWN_ENTRY_KEYS: &[&str] = &["path", "name", "default", "role"];
const KNOWN_INCLUDE_KEYS: &[&str] = &["paths"];
const KNOWN_BUILD_KEYS: &[&str] = &["output-dir", "default-profile", "profiles"];
const KNOWN_PROFILE_KEYS: &[&str] = &["formats", "backend", "options"];
const KNOWN_FILES_KEYS: &[&str] = &["exclude", "include-hidden"];

const DEFAULT_OUTPUT_DIR: &str = "out";

/// What kind of output an entry point produces.
///
/// # Why this is modelled at all
///
/// Without a role the software could tell two entry points apart but could not say what kind of
/// output either one was, so "the full score" and "the second violin part" would be the same sort
/// of thing to every surface that has to group, label or choose between them. The Preview, the
/// build-target selector and the Artifact Manager all need that distinction, and inferring it from
/// a file name is a guess that is wrong for every project that does not use English.
///
/// # Why `Other` carries a string
///
/// Engraving practice has more output kinds than a closed enum can honestly fix — a *Klavierauszug*,
/// a conductor's cue score, a rehearsal reduction. An unrecognised role is preserved verbatim and
/// shown as written rather than coerced into the nearest known one or dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum TargetRole {
    /// The complete score, with every part.
    Score,
    /// One extracted part.
    Part,
    /// A reduced or study-sized rendering of the whole.
    StudyScore,
    /// Anything else the project names.
    Other(String),
}

impl TargetRole {
    /// The spelling this role has in `lilyforge.toml` and in `--json`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Score => "score",
            Self::Part => "part",
            Self::StudyScore => "study-score",
            Self::Other(name) => name,
        }
    }

    /// Parse a manifest spelling. Anything unrecognised becomes [`TargetRole::Other`] rather than
    /// a diagnostic: a role LilyForge does not know is a role the *project* knows.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        match text {
            "score" => Self::Score,
            "part" => Self::Part,
            "study-score" => Self::StudyScore,
            other => Self::Other(other.to_owned()),
        }
    }
}

impl std::fmt::Display for TargetRole {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One `[[entry]]` table.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub struct ManifestEntry {
    /// Where the entry file is, relative to the project root.
    pub path: Utf8PathBuf,
    /// Its display name, when the manifest gives one.
    pub name: Option<String>,
    /// Whether this is `Project::default_entry_point`.
    pub default: bool,
    /// What kind of output this entry produces, when the manifest says. `None` is the ordinary
    /// case for a version-1 manifest and means "nobody said"; it is never guessed at here.
    ///
    /// A **version-2** key. See [`ROLE_KEY_VERSION`].
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub role: Option<TargetRole>,
}

/// One `[build.profiles.<name>]` table.
///
/// This is the **manifest representation** of a build profile: strings, booleans, a map of
/// options, carried but never validated — `lilyproject` does not know what the installed LilyPond
/// supports, and validating a profile requires knowing that. `lilybuild::BuildProfile` is the
/// checked form; see that crate's documentation for the relationship.
#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ProfileSpec {
    /// Output formats requested, e.g. `["svg"]`.
    pub formats: Vec<String>,
    /// The backend name, when the manifest names one explicitly.
    pub backend: Option<String>,
    /// `-d` style options, keyed by name, valued as the TOML value the manifest wrote — a bare
    /// boolean, string or number — carried as a small self-contained value type rather than
    /// `toml_edit`'s so that this type does not leak an editing library into the public API.
    pub options: BTreeMap<String, ManifestValue>,
}

/// A scalar carried from the manifest without interpretation, for [`ProfileSpec::options`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum ManifestValue {
    /// A TOML string.
    String(String),
    /// A TOML integer.
    Integer(i64),
    /// A TOML float.
    Float(f64),
    /// A TOML boolean.
    Boolean(bool),
}

/// The resolved `lilyforge.toml`, real or synthesised.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub struct Manifest {
    synthetic: bool,
    /// The manifest's declared or assumed version number.
    version: u32,
    /// `true` once `manifest_version` names a release newer than [`CURRENT_VERSION`]: known keys
    /// are honoured, unknown ones preserved verbatim on write — the degraded mode of
    /// `docs/PROJECTS.md` §2.3.
    degraded: bool,
    name: String,
    title: Option<String>,
    composer: Option<String>,
    description: Option<String>,
    tags: Vec<String>,
    lilypond_requirement: Option<VersionRequirement>,
    entries: Vec<ManifestEntry>,
    include_paths: Vec<Utf8PathBuf>,
    output_dir: Utf8PathBuf,
    default_profile: Option<String>,
    profiles: BTreeMap<String, ProfileSpec>,
    exclude: Vec<String>,
    include_hidden: bool,
}

impl Manifest {
    /// The manifest version this build defines.
    pub const CURRENT_VERSION: u32 = CURRENT_VERSION;

    /// A manifest synthesised for a directory with no `lilyforge.toml` (`docs/PROJECTS.md` §2.4).
    ///
    /// `project.name` is `dir_name`; there are no declared entries, so every entry point will be
    /// inferred; `include.paths` is empty; the output directory defaults to `"out"`. Marked
    /// [`Manifest::is_synthetic`] and never written to disk unless the caller asks for that
    /// explicitly (`lilyforge project init`).
    #[must_use]
    pub fn synthesise(dir_name: &str) -> Self {
        Self {
            synthetic: true,
            // The oldest format, raised to whatever the content actually needs when it is written
            // — see `Manifest::required_version`.
            version: 1,
            degraded: false,
            name: dir_name.to_owned(),
            title: None,
            composer: None,
            description: None,
            tags: Vec::new(),
            lilypond_requirement: None,
            entries: Vec::new(),
            include_paths: Vec::new(),
            output_dir: Utf8PathBuf::from(DEFAULT_OUTPUT_DIR),
            default_profile: None,
            profiles: BTreeMap::new(),
            exclude: Vec::new(),
            include_hidden: false,
        }
    }

    /// Parse `text` as `lilyforge.toml`, tolerantly.
    ///
    /// Always returns a usable [`Manifest`]: a defect becomes a diagnostic and the affected field
    /// takes its default, rather than failing the whole parse. The one exception the diagnostics
    /// list still reports precisely is text that is not syntactically valid TOML at all — there is
    /// no document to walk, so the result is [`Manifest::synthesise`]'s shape with a placeholder
    /// name (the caller, which knows the project's directory name, is expected to apply it; see
    /// [`Manifest::name`]'s documentation) plus one [`UNPARSEABLE`] diagnostic carrying the
    /// parser's own position.
    #[must_use]
    pub fn parse(text: &Text, file: FileId) -> (Self, Vec<Diagnostic>) {
        let mut diagnostics = Vec::new();
        let raw = text.slice(full_range(text)).unwrap_or_default();

        let document = match toml_edit::Document::<String>::parse(raw) {
            Ok(document) => document,
            Err(error) => {
                let offset = error
                    .span()
                    .and_then(|span| TextSize::from_usize(span.start))
                    .unwrap_or(TextSize::ZERO);
                diagnostics.push(diagnostic(
                    UNPARSEABLE,
                    Severity::Error,
                    format!("`lilyforge.toml` is not valid TOML: {error}"),
                    Span::empty(file, offset),
                ));
                let mut manifest = Self::synthesise("");
                manifest.synthetic = false;
                return (manifest, diagnostics);
            }
        };

        let mut manifest = Self::synthesise("");
        manifest.synthetic = false;
        let root = document.as_table();

        manifest.version = read_manifest_version(root, file, &mut diagnostics);
        manifest.degraded = manifest.version > CURRENT_VERSION;

        warn_unknown_keys(root, KNOWN_TOP_LEVEL, file, &mut diagnostics);

        if let Some(project) = get_table(root, "project", file, &mut diagnostics) {
            warn_unknown_keys(project, KNOWN_PROJECT_KEYS, file, &mut diagnostics);
            manifest.name =
                get_required_string(project, "name", file, &mut diagnostics).unwrap_or_default();
            manifest.title = get_optional_string(project, "title", file, &mut diagnostics);
            manifest.composer = get_optional_string(project, "composer", file, &mut diagnostics);
            manifest.description =
                get_optional_string(project, "description", file, &mut diagnostics);
            manifest.tags = get_string_array(project, "tags", file, &mut diagnostics);
        } else {
            diagnostics.push(diagnostic(
                MISSING_REQUIRED_KEY,
                Severity::Error,
                "missing required table `[project]`".to_owned(),
                whole_document_span(file),
            ));
        }

        if let Some(lilypond) = get_table(root, "lilypond", file, &mut diagnostics) {
            warn_unknown_keys(lilypond, KNOWN_LILYPOND_KEYS, file, &mut diagnostics);
            if let Some(spelling) = get_optional_string(lilypond, "version", file, &mut diagnostics)
            {
                match spelling.parse::<VersionRequirement>() {
                    Ok(requirement) => manifest.lilypond_requirement = Some(requirement),
                    Err(_) => diagnostics.push(diagnostic(
                        WRONG_TYPE,
                        Severity::Error,
                        format!("`{spelling}` is not a LilyPond version requirement"),
                        key_span(lilypond, "version", file),
                    )),
                }
            }
        }

        manifest.entries = read_entries(root, file, &mut diagnostics);

        if let Some(include) = get_table(root, "include", file, &mut diagnostics) {
            warn_unknown_keys(include, KNOWN_INCLUDE_KEYS, file, &mut diagnostics);
            manifest.include_paths = get_string_array(include, "paths", file, &mut diagnostics)
                .into_iter()
                .map(Utf8PathBuf::from)
                .collect();
        }

        if let Some(build) = get_table(root, "build", file, &mut diagnostics) {
            warn_unknown_keys(build, KNOWN_BUILD_KEYS, file, &mut diagnostics);
            if let Some(dir) = get_optional_string(build, "output-dir", file, &mut diagnostics) {
                manifest.output_dir = Utf8PathBuf::from(dir);
            }
            manifest.default_profile =
                get_optional_string(build, "default-profile", file, &mut diagnostics);
            manifest.profiles = read_profiles(build, file, &mut diagnostics);
        }

        if let Some(files) = get_table(root, "files", file, &mut diagnostics) {
            warn_unknown_keys(files, KNOWN_FILES_KEYS, file, &mut diagnostics);
            manifest.exclude = get_string_array(files, "exclude", file, &mut diagnostics);
            manifest.include_hidden =
                get_optional_bool(files, "include-hidden", file, &mut diagnostics).unwrap_or(false);
        }

        (manifest, diagnostics)
    }

    /// Serialise this manifest to `lilyforge.toml` text.
    ///
    /// When `existing` is `Some`, the result is a **round-trip**: every key this type understands
    /// is written with its current value, and everything else in `existing` — comments, key
    /// order, keys from a newer manifest version this build does not model — survives unchanged.
    /// When `existing` is `None`, a fresh document is produced in the order `docs/PROJECTS.md`
    /// documents.
    ///
    /// # Errors
    ///
    /// [`ProjectError::ManifestUnparseable`] if `existing` is given and is not valid TOML.
    ///
    /// # Panics
    ///
    /// Never, in practice: the placeholder path attached to that error is built from a fixed,
    /// valid absolute string literal (`write` itself is given text, not a path, so it has no real
    /// one to attach).
    pub fn write(&self, existing: Option<&Text>) -> Result<String> {
        let mut document = match existing {
            Some(text) => {
                let raw = text.slice(full_range(text)).unwrap_or_default();
                raw.parse::<toml_edit::DocumentMut>().map_err(|error| {
                    ProjectError::ManifestUnparseable {
                        path: placeholder_manifest_path(),
                        reason: error.to_string(),
                    }
                })?
            }
            None => toml_edit::DocumentMut::new(),
        };

        // Only where it belongs. Writing it unconditionally put `manifest_version = 1` at the top
        // of every hand-written manifest that had never declared one — a key the user did not
        // write, appearing because they opened a form. A fresh document gets it (there is nothing
        // to preserve), a document that already declares it keeps it current, and a version-2 key
        // forces it; otherwise the file is left as it is. The migration notes
        // state the same rule for version 2, and this is that rule applied to version 1.
        let required = self.required_version();
        if existing.is_none() || document.contains_key("manifest_version") || required > 1 {
            set_integer(&mut document, &["manifest_version"], i64::from(required));
        }

        set_string(&mut document, &["project", "name"], &self.name);
        set_optional_string(&mut document, &["project", "title"], self.title.as_deref());
        set_optional_string(
            &mut document,
            &["project", "composer"],
            self.composer.as_deref(),
        );
        set_optional_string(
            &mut document,
            &["project", "description"],
            self.description.as_deref(),
        );
        if !self.tags.is_empty() {
            set_string_array(&mut document, &["project", "tags"], &self.tags);
        }

        if let Some(requirement) = &self.lilypond_requirement {
            set_string(
                &mut document,
                &["lilypond", "version"],
                &requirement.to_string(),
            );
        }

        if !self.include_paths.is_empty() {
            let paths: Vec<String> = self.include_paths.iter().map(ToString::to_string).collect();
            set_string_array(&mut document, &["include", "paths"], &paths);
        }

        set_string(
            &mut document,
            &["build", "output-dir"],
            self.output_dir.as_str(),
        );
        set_optional_string(
            &mut document,
            &["build", "default-profile"],
            self.default_profile.as_deref(),
        );

        write_entries(&mut document, &self.entries);
        write_profiles(&mut document, &self.profiles);

        if !self.exclude.is_empty() {
            set_string_array(&mut document, &["files", "exclude"], &self.exclude);
        }
        if self.include_hidden {
            set_value(
                &mut document,
                &["files", "include-hidden"],
                toml_edit::Value::from(true),
            );
        }

        Ok(document.to_string())
    }

    /// The lowest manifest version that can express what this manifest actually says.
    ///
    /// `1` unless a version-2 key is in use, so an ordinary project is never silently upgraded by
    /// a structured edit that did not need the newer format. A manifest that already declares a
    /// version at or above what its content needs keeps it — including one from a *future* release
    /// this build reads in degraded mode, whose declared version must survive a round-trip
    /// untouched or the unknown keys preserved alongside it would start to lie about their format.
    #[must_use]
    pub fn required_version(&self) -> u32 {
        let needed = if self.entries.iter().any(|entry| entry.role.is_some()) {
            ROLE_KEY_VERSION
        } else {
            1
        };
        if self.synthetic {
            needed
        } else {
            self.version.max(needed)
        }
    }

    /// Replace `project.name`.
    ///
    /// # The setters below, and why they are setters
    ///
    /// The IDE's structured manifest editor needs a way to change one field and write the document
    /// back. The alternative — a builder or a whole-manifest constructor — would let a caller
    /// *replace* a manifest, and replacing is exactly what must not happen: [`Manifest::write`]
    /// merges into the user's existing text, and a caller that could only supply a complete value
    /// would inevitably supply one built from a reduced form. Each setter changes one field and
    /// nothing else, so the rest of the document, including keys this build does not model, is
    /// untouched by construction.
    pub fn set_name(&mut self, name: impl Into<String>) {
        self.name = name.into();
    }

    /// Replace `project.title`.
    pub fn set_title(&mut self, title: Option<String>) {
        self.title = title;
    }

    /// Replace `project.composer`.
    pub fn set_composer(&mut self, composer: Option<String>) {
        self.composer = composer;
    }

    /// Replace `project.description`.
    pub fn set_description(&mut self, description: Option<String>) {
        self.description = description;
    }

    /// Replace `project.tags`.
    pub fn set_tags(&mut self, tags: Vec<String>) {
        self.tags = tags;
    }

    /// Replace `lilypond.version`.
    pub fn set_lilypond_requirement(&mut self, requirement: Option<VersionRequirement>) {
        self.lilypond_requirement = requirement;
    }

    /// Replace every `[[entry]]`.
    ///
    /// Order is significant and preserved: [`Manifest::write`] matches existing tables
    /// positionally, so an entry keeps its own comments as long as it keeps its position.
    pub fn set_entries(&mut self, entries: Vec<ManifestEntry>) {
        self.entries = entries;
    }

    /// Replace `include.paths`.
    pub fn set_include_paths(&mut self, paths: Vec<Utf8PathBuf>) {
        self.include_paths = paths;
    }

    /// Replace `build.output-dir`.
    pub fn set_output_dir(&mut self, dir: Utf8PathBuf) {
        self.output_dir = dir;
    }

    /// Replace `build.default-profile`.
    pub fn set_default_profile(&mut self, profile: Option<String>) {
        self.default_profile = profile;
    }

    /// Replace every `[build.profiles.<name>]`.
    pub fn set_profiles(&mut self, profiles: BTreeMap<String, ProfileSpec>) {
        self.profiles = profiles;
    }

    /// Replace `files.exclude`.
    pub fn set_exclude_patterns(&mut self, patterns: Vec<String>) {
        self.exclude = patterns;
    }

    /// Replace `files.include-hidden`.
    pub const fn set_include_hidden(&mut self, include_hidden: bool) {
        self.include_hidden = include_hidden;
    }

    /// Whether nobody has written `lilyforge.toml` yet — this manifest exists only in memory.
    #[must_use]
    pub const fn is_synthetic(&self) -> bool {
        self.synthetic
    }

    /// Whether `manifest_version` named a release newer than [`CURRENT_VERSION`]. In this mode,
    /// known keys are honoured and unknown ones are preserved verbatim on [`Manifest::write`].
    #[must_use]
    pub const fn is_degraded(&self) -> bool {
        self.degraded
    }

    /// The manifest's declared or assumed version.
    #[must_use]
    pub const fn manifest_version(&self) -> u32 {
        self.version
    }

    /// `project.name`, or the directory name for a manifest whose name could not be determined.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Apply the directory-name fallback for a missing or unparseable `project.name`.
    ///
    /// [`Manifest::parse`] has no access to the project's directory name — it sees only the
    /// manifest text — so a `[project]` table with no `name` parses with an empty one; the caller
    /// that does know the directory (`crate::model::Project::open`) calls this immediately
    /// afterwards, exactly once, only when [`Manifest::name`] is still empty.
    pub(crate) fn apply_directory_name_fallback(&mut self, dir_name: &str) {
        if self.name.is_empty() {
            dir_name.clone_into(&mut self.name);
        }
    }

    /// `project.title`.
    #[must_use]
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// `project.composer`.
    #[must_use]
    pub fn composer(&self) -> Option<&str> {
        self.composer.as_deref()
    }

    /// `project.description`.
    #[must_use]
    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    /// `project.tags`.
    #[must_use]
    pub fn tags(&self) -> &[String] {
        &self.tags
    }

    /// `lilypond.version`, or [`VersionRequirement::Newest`] when the manifest says nothing.
    #[must_use]
    pub fn lilypond_requirement(&self) -> VersionRequirement {
        self.lilypond_requirement
            .clone()
            .unwrap_or(VersionRequirement::Newest)
    }

    /// `lilypond.version` **as the file declares it** — `None` when the file says nothing, where
    /// [`Manifest::lilypond_requirement`] would answer with the default.
    ///
    /// The distinction matters to anything that writes the manifest back: a round trip through the
    /// effective value materialises `version = "newest"` into a file that never had a `[lilypond]`
    /// section at all, which is a key the user did not write appearing in their document. Found by
    /// `crates/lilybridge/src/domain/manifest.rs`'s own round-trip test.
    #[must_use]
    pub fn declared_lilypond_requirement(&self) -> Option<&VersionRequirement> {
        self.lilypond_requirement.as_ref()
    }

    /// The declared `[[entry]]` tables, in manifest order.
    #[must_use]
    pub fn entries(&self) -> &[ManifestEntry] {
        &self.entries
    }

    /// `include.paths`, relative to the project root exactly as written.
    #[must_use]
    pub fn include_paths(&self) -> &[Utf8PathBuf] {
        &self.include_paths
    }

    /// `build.output-dir`, relative to the project root. Defaults to `"out"`.
    #[must_use]
    pub fn output_dir(&self) -> &Utf8PathBuf {
        &self.output_dir
    }

    /// `build.default-profile`.
    #[must_use]
    pub fn default_profile(&self) -> Option<&str> {
        self.default_profile.as_deref()
    }

    /// `build.profiles`, keyed by profile name.
    #[must_use]
    pub fn profiles(&self) -> &BTreeMap<String, ProfileSpec> {
        &self.profiles
    }

    /// `files.exclude`, as glob patterns exactly as written.
    #[must_use]
    pub fn exclude_patterns(&self) -> &[String] {
        &self.exclude
    }

    /// `files.include-hidden`.
    #[must_use]
    pub const fn include_hidden(&self) -> bool {
        self.include_hidden
    }
}

/// Load `<root>/lilyforge.toml`, or synthesise a manifest when it does not exist.
///
/// Interns a [`lilycore::id::FileId`] for the manifest through `vfs` only when the file exists, so
/// that opening a manifest-less project never touches the VFS's identifier table for a file it
/// does not have.
///
/// # Errors
///
/// Propagates any [`lilycore::error::CoreError`] from reading the file through `vfs`.
pub(crate) fn load(vfs: &mut Vfs, root: &VfsPath) -> Result<(Manifest, Vec<Diagnostic>)> {
    let manifest_path = root.join(MANIFEST_FILE_NAME)?;
    let dir_name = root.file_name().unwrap_or("project");

    if !vfs.filesystem().exists(&manifest_path) {
        return Ok((Manifest::synthesise(dir_name), Vec::new()));
    }

    let file = vfs.file_id(&manifest_path);
    let text = vfs.contents(file)?;
    let (mut manifest, diagnostics) = Manifest::parse(&text, file);
    manifest.apply_directory_name_fallback(dir_name);
    Ok((manifest, diagnostics))
}

/// A placeholder path for [`ProjectError::ManifestUnparseable`] when there is no real one:
/// [`Manifest::write`] is given text, not a path.
fn placeholder_manifest_path() -> VfsPath {
    #[allow(clippy::unwrap_used)] // "/lilyforge.toml" is a constant, valid absolute path.
    VfsPath::new(camino::Utf8Path::new("/lilyforge.toml")).unwrap()
}

/// The whole of `text` as a [`TextRange`]. Infallible in practice — `0..=len` is always ordered —
/// but [`TextRange::new`] returns [`lilycore::error::Result`], so a degenerate empty range is the
/// fallback rather than a panic.
fn full_range(text: &Text) -> TextRange {
    TextRange::new(TextSize::ZERO, text.len()).unwrap_or_else(|_| TextRange::empty(TextSize::ZERO))
}

fn diagnostic(
    code: DiagnosticCode,
    severity: Severity,
    message: String,
    primary: Span,
) -> Diagnostic {
    Diagnostic {
        severity,
        code,
        message,
        primary,
        related: Vec::new(),
        source: DiagnosticSource::LilyProject,
        fixes: Vec::new(),
        tags: Vec::new(),
    }
}

/// A span covering the whole document — used when a table-level problem (a missing `[project]`)
/// has no more specific key to point at.
fn whole_document_span(file: FileId) -> Span {
    Span::empty(file, TextSize::ZERO)
}

fn span_of(item: &toml_edit::Item, file: FileId, fallback: Span) -> Span {
    item.span()
        .and_then(|range| {
            let start = TextSize::from_usize(range.start)?;
            let end = TextSize::from_usize(range.end)?;
            TextRange::new(start, end).ok()
        })
        .map_or(fallback, |range| Span::new(file, range))
}

fn key_span(table: &toml_edit::Table, key: &str, file: FileId) -> Span {
    table
        .get_key_value(key)
        .and_then(|(k, _)| k.span())
        .and_then(|range| {
            let start = TextSize::from_usize(range.start)?;
            let end = TextSize::from_usize(range.end)?;
            TextRange::new(start, end).ok()
        })
        .map_or_else(|| whole_document_span(file), |range| Span::new(file, range))
}

fn read_manifest_version(
    root: &toml_edit::Table,
    file: FileId,
    diagnostics: &mut Vec<Diagnostic>,
) -> u32 {
    match root.get("manifest_version") {
        None => {
            diagnostics.push(diagnostic(
                MISSING_MANIFEST_VERSION,
                Severity::Warning,
                "no `manifest_version`; add one so a future LilyForge knows how to read this file"
                    .to_owned(),
                whole_document_span(file),
            ));
            // `1`, not `CURRENT_VERSION`: a file that declares no version was written before
            // versioning mattered to whoever wrote it, so the oldest format is the only honest
            // reading. Assuming the *current* version would silently claim that a hand-written
            // file uses keys it has never heard of.
            1
        }
        Some(item) => match item.as_integer() {
            Some(version) if version >= 0 => {
                let version = u32::try_from(version).unwrap_or(u32::MAX);
                if version > CURRENT_VERSION {
                    diagnostics.push(diagnostic(
                        FUTURE_MANIFEST_VERSION,
                        Severity::Warning,
                        format!(
                            "manifest_version {version} is newer than this build understands \
                             ({CURRENT_VERSION}); opening in degraded, read-only mode for the \
                             keys it does not recognise"
                        ),
                        key_span(root, "manifest_version", file),
                    ));
                }
                version
            }
            _ => {
                diagnostics.push(diagnostic(
                    WRONG_TYPE,
                    Severity::Error,
                    "`manifest_version` must be a non-negative integer".to_owned(),
                    key_span(root, "manifest_version", file),
                ));
                CURRENT_VERSION
            }
        },
    }
}

fn warn_unknown_keys(
    table: &toml_edit::Table,
    known: &[&str],
    file: FileId,
    diagnostics: &mut Vec<Diagnostic>,
) {
    for (key, _) in table {
        if known.contains(&key) {
            continue;
        }
        let suggestion = closest_match(key, known);
        let message = suggestion.map_or_else(
            || format!("unknown key `{key}`"),
            |suggestion| format!("unknown key `{key}`; did you mean `{suggestion}`?"),
        );
        diagnostics.push(diagnostic(
            UNKNOWN_KEY,
            Severity::Warning,
            message,
            key_span(table, key, file),
        ));
    }
}

fn get_table<'a>(
    root: &'a toml_edit::Table,
    key: &str,
    file: FileId,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<&'a toml_edit::Table> {
    let item = root.get(key)?;
    if let Some(table) = item.as_table() {
        Some(table)
    } else {
        diagnostics.push(diagnostic(
            WRONG_TYPE,
            Severity::Error,
            format!("`{key}` must be a table"),
            span_of(item, file, key_span(root, key, file)),
        ));
        None
    }
}

fn get_required_string(
    table: &toml_edit::Table,
    key: &str,
    file: FileId,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<String> {
    match get_optional_string(table, key, file, diagnostics) {
        Some(value) => Some(value),
        None if table.contains_key(key) => None, // wrong-type diagnostic already pushed
        None => {
            diagnostics.push(diagnostic(
                MISSING_REQUIRED_KEY,
                Severity::Error,
                format!("missing required key `{key}`"),
                key_span(table, key, file),
            ));
            None
        }
    }
}

fn get_optional_string(
    table: &toml_edit::Table,
    key: &str,
    file: FileId,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<String> {
    let item = table.get(key)?;
    if let Some(value) = item.as_str() {
        Some(value.to_owned())
    } else {
        diagnostics.push(diagnostic(
            WRONG_TYPE,
            Severity::Error,
            format!("`{key}` must be a string"),
            span_of(item, file, key_span(table, key, file)),
        ));
        None
    }
}

fn get_optional_bool(
    table: &toml_edit::Table,
    key: &str,
    file: FileId,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<bool> {
    let item = table.get(key)?;
    if let Some(value) = item.as_bool() {
        Some(value)
    } else {
        diagnostics.push(diagnostic(
            WRONG_TYPE,
            Severity::Error,
            format!("`{key}` must be a boolean"),
            span_of(item, file, key_span(table, key, file)),
        ));
        None
    }
}

fn get_string_array(
    table: &toml_edit::Table,
    key: &str,
    file: FileId,
    diagnostics: &mut Vec<Diagnostic>,
) -> Vec<String> {
    let Some(item) = table.get(key) else {
        return Vec::new();
    };
    let Some(array) = item.as_array() else {
        diagnostics.push(diagnostic(
            WRONG_TYPE,
            Severity::Error,
            format!("`{key}` must be an array of strings"),
            span_of(item, file, key_span(table, key, file)),
        ));
        return Vec::new();
    };
    array
        .iter()
        .filter_map(|value| value.as_str())
        .map(ToOwned::to_owned)
        .collect()
}

fn read_entries(
    root: &toml_edit::Table,
    file: FileId,
    diagnostics: &mut Vec<Diagnostic>,
) -> Vec<ManifestEntry> {
    let Some(item) = root.get("entry") else {
        return Vec::new();
    };
    let Some(entries) = item.as_array_of_tables() else {
        diagnostics.push(diagnostic(
            WRONG_TYPE,
            Severity::Error,
            "`entry` must be an array of tables (`[[entry]]`)".to_owned(),
            span_of(item, file, whole_document_span(file)),
        ));
        return Vec::new();
    };

    let mut result = Vec::new();
    for entry in entries {
        warn_unknown_keys(entry, KNOWN_ENTRY_KEYS, file, diagnostics);
        let Some(path) = get_optional_string(entry, "path", file, diagnostics) else {
            diagnostics.push(diagnostic(
                ENTRY_MISSING_PATH,
                Severity::Error,
                "`[[entry]]` is missing its required `path`".to_owned(),
                whole_document_span(file),
            ));
            continue;
        };
        let name = get_optional_string(entry, "name", file, diagnostics);
        let default = get_optional_bool(entry, "default", file, diagnostics).unwrap_or(false);
        let role = get_optional_string(entry, "role", file, diagnostics)
            .map(|text| TargetRole::parse(&text));
        result.push(ManifestEntry {
            path: Utf8PathBuf::from(path),
            name,
            default,
            role,
        });
    }
    result
}

fn read_profiles(
    build: &toml_edit::Table,
    file: FileId,
    diagnostics: &mut Vec<Diagnostic>,
) -> BTreeMap<String, ProfileSpec> {
    let Some(profiles_table) = get_table(build, "profiles", file, diagnostics) else {
        return BTreeMap::new();
    };

    let mut result = BTreeMap::new();
    for (name, item) in profiles_table {
        let Some(profile) = item.as_table() else {
            diagnostics.push(diagnostic(
                WRONG_TYPE,
                Severity::Error,
                format!("`build.profiles.{name}` must be a table"),
                span_of(item, file, whole_document_span(file)),
            ));
            continue;
        };
        warn_unknown_keys(profile, KNOWN_PROFILE_KEYS, file, diagnostics);
        let formats = get_string_array(profile, "formats", file, diagnostics);
        let backend = get_optional_string(profile, "backend", file, diagnostics);
        let options = profile
            .get("options")
            .and_then(toml_edit::Item::as_table_like)
            .map(|options| {
                options
                    .iter()
                    .filter_map(|(key, value)| {
                        manifest_value(value.as_value()?).map(|value| (key.to_owned(), value))
                    })
                    .collect()
            })
            .unwrap_or_default();
        result.insert(
            name.to_owned(),
            ProfileSpec {
                formats,
                backend,
                options,
            },
        );
    }
    result
}

fn manifest_value(value: &toml_edit::Value) -> Option<ManifestValue> {
    match value {
        toml_edit::Value::String(s) => Some(ManifestValue::String(s.value().clone())),
        toml_edit::Value::Integer(i) => Some(ManifestValue::Integer(*i.value())),
        toml_edit::Value::Float(f) => Some(ManifestValue::Float(*f.value())),
        toml_edit::Value::Boolean(b) => Some(ManifestValue::Boolean(*b.value())),
        _ => None,
    }
}

/// The closest of `candidates` to `word` by Levenshtein distance, when it is close enough to be
/// worth suggesting (at most half the length of `word`, and never for a one- or two-character
/// `word`, where almost everything is "close").
fn closest_match<'a>(word: &str, candidates: &[&'a str]) -> Option<&'a str> {
    if word.chars().count() <= 2 {
        return None;
    }
    let mut best: Option<(&str, usize)> = None;
    for &candidate in candidates {
        let distance = levenshtein(word, candidate);
        if best.is_none_or(|(_, best_distance)| distance < best_distance) {
            best = Some((candidate, distance));
        }
    }
    best.and_then(|(candidate, distance)| {
        (distance <= word.chars().count().div_ceil(2)).then_some(candidate)
    })
}

fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    let mut current = vec![0usize; b.len() + 1];

    for (i, &ca) in a.iter().enumerate() {
        current[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            current[j + 1] = (previous[j] + cost)
                .min(previous[j + 1] + 1)
                .min(current[j] + 1);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[b.len()]
}

/// Write `[[entry]]` back, **in place** wherever a table already exists.
///
/// # Why this is not "rebuild the array"
///
/// The structured editor is lossless: a comment a user wrote above `[[entry]]`, an ordering they
/// chose, and a key a newer LilyForge understands and this one does not must all survive a
/// round-trip. Replacing the array wholesale would destroy every one of them, so instead each
/// existing table is *updated* — matched positionally, since `[[entry]]` is an ordered array and
/// this manifest's own entry list preserves that order — and only the surplus is appended or
/// truncated.
///
/// A key whose value becomes absent (`name: None`, `role: None`, `default: false`) is **removed**
/// rather than written as an empty or false value: the manifest reference documents the absence of
/// these keys as meaningful, so writing `default = false` everywhere would be both noise and a
/// change in what the file says.
fn write_entries(document: &mut toml_edit::DocumentMut, entries: &[ManifestEntry]) {
    if entries.is_empty() {
        // Nothing declared. An existing `[[entry]]` array is only removed if this manifest really
        // has no entries *and* the document has one — which is the "the user deleted every entry"
        // case, not the "this manifest was synthesised" one, since a synthesised manifest is never
        // written over an existing document.
        if document.get("entry").is_some() {
            document.remove("entry");
        }
        return;
    }

    let array = document
        .entry("entry")
        .or_insert_with(|| toml_edit::Item::ArrayOfTables(toml_edit::ArrayOfTables::new()));
    if !array.is_array_of_tables() {
        *array = toml_edit::Item::ArrayOfTables(toml_edit::ArrayOfTables::new());
    }
    let Some(tables) = array.as_array_of_tables_mut() else {
        return;
    };

    while tables.len() > entries.len() {
        tables.remove(tables.len() - 1);
    }
    while tables.len() < entries.len() {
        tables.push(toml_edit::Table::new());
    }

    for (table, entry) in tables.iter_mut().zip(entries) {
        table["path"] = toml_edit::value(entry.path.as_str());
        set_or_remove(table, "name", entry.name.as_deref().map(toml_edit::value));
        set_or_remove(
            table,
            "default",
            entry.default.then(|| toml_edit::value(true)),
        );
        set_or_remove(
            table,
            "role",
            entry
                .role
                .as_ref()
                .map(|role| toml_edit::value(role.as_str())),
        );
    }
}

/// Write `[build.profiles.<name>]` back, in place, for the same reason and by the same rule as
/// [`write_entries`] — except that profiles are keyed by name rather than ordered, so a profile
/// keeps its own table (and its comments) across a rename of any *other* profile.
fn write_profiles(document: &mut toml_edit::DocumentMut, profiles: &BTreeMap<String, ProfileSpec>) {
    let existing_names: Vec<String> = document
        .get("build")
        .and_then(toml_edit::Item::as_table)
        .and_then(|build| build.get("profiles"))
        .and_then(toml_edit::Item::as_table)
        .map(|table| table.iter().map(|(name, _)| name.to_owned()).collect())
        .unwrap_or_default();

    if profiles.is_empty() && existing_names.is_empty() {
        return;
    }

    let build = navigate(document, &["build", "profiles"]);
    if build.get("profiles").is_none() {
        build["profiles"] = toml_edit::Item::Table(toml_edit::Table::new());
    }
    let Some(table) = build["profiles"].as_table_mut() else {
        return;
    };
    // A `[build.profiles]` table exists only to hold its children; rendering it as an explicit
    // header when the document did not have one adds a line nobody wrote.
    table.set_implicit(true);

    for name in existing_names {
        if !profiles.contains_key(&name) {
            table.remove(&name);
        }
    }

    for (name, spec) in profiles {
        if table.get(name).is_none() {
            table[name.as_str()] = toml_edit::Item::Table(toml_edit::Table::new());
        }
        let Some(profile) = table[name.as_str()].as_table_mut() else {
            continue;
        };
        if spec.formats.is_empty() {
            profile.remove("formats");
        } else {
            let mut formats = toml_edit::Array::new();
            for format in &spec.formats {
                formats.push(format.as_str());
            }
            profile["formats"] = toml_edit::value(formats);
        }
        set_or_remove(
            profile,
            "backend",
            spec.backend.as_deref().map(toml_edit::value),
        );
        if spec.options.is_empty() {
            profile.remove("options");
        } else {
            // An inline table, matching what `fixtures/projects/manifest-full` and the manifest
            // reference both write; a `[build.profiles.<name>.options]` header would be a valid
            // but gratuitously different rendering of the same thing.
            let mut options = toml_edit::InlineTable::new();
            for (key, value) in &spec.options {
                options.insert(key, manifest_value_to_toml(value));
            }
            profile["options"] = toml_edit::value(options);
        }
    }
}

/// Assign `value` at `key`, or remove the key when there is no value.
fn set_or_remove(table: &mut toml_edit::Table, key: &str, value: Option<toml_edit::Item>) {
    match value {
        Some(value) => table[key] = value,
        None => {
            table.remove(key);
        }
    }
}

/// The `toml_edit` form of a [`ManifestValue`] — the write-side inverse of [`manifest_value`].
fn manifest_value_to_toml(value: &ManifestValue) -> toml_edit::Value {
    match value {
        ManifestValue::String(text) => toml_edit::Value::from(text.as_str()),
        ManifestValue::Integer(number) => toml_edit::Value::from(*number),
        ManifestValue::Float(number) => toml_edit::Value::from(*number),
        ManifestValue::Boolean(flag) => toml_edit::Value::from(*flag),
    }
}

/// Assign `value` at `path`, **keeping whatever decoration the key already had**.
///
/// `toml_edit::value(...)` builds a fresh item with default decor, so assigning over an existing
/// key discards the whitespace and comments attached to it — `name = "suites"  # the short name`
/// came back as `name = "suites"`. Since a manifest editor rewrites every field it understands on
/// every save, that lost an inline comment on every key on every save, which is precisely the
/// hand-written content the editor promises to preserve. Found by
/// `crates/lilybridge/src/domain/manifest.rs`'s own round-trip test.
///
/// An unchanged value is not reassigned at all: the cheapest way to preserve formatting is not to
/// touch it.
fn set_value(document: &mut toml_edit::DocumentMut, path: &[&str], value: toml_edit::Value) {
    let key = *path.last().unwrap_or(&"");
    let table = navigate(document, path);
    match table.get_mut(key).and_then(toml_edit::Item::as_value_mut) {
        Some(existing) => {
            if existing.to_string() == value.to_string() {
                return;
            }
            let decor = existing.decor().clone();
            *existing = value;
            *existing.decor_mut() = decor;
        }
        None => table[key] = toml_edit::Item::Value(value),
    }
}

fn set_string(document: &mut toml_edit::DocumentMut, path: &[&str], value: &str) {
    set_value(document, path, toml_edit::Value::from(value));
}

fn set_integer(document: &mut toml_edit::DocumentMut, path: &[&str], value: i64) {
    set_value(document, path, toml_edit::Value::from(value));
}

fn set_optional_string(document: &mut toml_edit::DocumentMut, path: &[&str], value: Option<&str>) {
    if let Some(value) = value {
        set_string(document, path, value);
    }
}

fn set_string_array(document: &mut toml_edit::DocumentMut, path: &[&str], values: &[String]) {
    let mut array = toml_edit::Array::new();
    for value in values {
        array.push(value.as_str());
    }
    set_value(document, path, toml_edit::Value::Array(array));
}

/// Walk `document` through every element of `path` except the last, creating intermediate tables
/// as needed, and return the table the last segment should be assigned into.
fn navigate<'a>(
    document: &'a mut toml_edit::DocumentMut,
    path: &[&str],
) -> &'a mut toml_edit::Item {
    let mut item: &mut toml_edit::Item = document.as_item_mut();
    for segment in &path[..path.len().saturating_sub(1)] {
        if item.get(segment).is_none() {
            item[segment] = toml_edit::Item::Table(toml_edit::Table::new());
        }
        item = &mut item[segment];
    }
    item
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use lilycore::id::FileId;

    use super::*;

    fn text(s: &str) -> Text {
        Text::from_str(s).expect("valid text")
    }

    #[test]
    fn the_manifest_root_is_the_nearest_ancestor_holding_a_manifest() {
        let (_vfs, fs) = Vfs::in_memory();
        fs.insert_str(VfsPath::new("/outer/lilyforge.toml").unwrap(), "");
        fs.insert_str(VfsPath::new("/outer/project/lilyforge.toml").unwrap(), "");
        fs.insert_str(VfsPath::new("/outer/project/parts/violin.ily").unwrap(), "");
        fs.insert_str(VfsPath::new("/plain/parts/violin.ily").unwrap(), "");
        let find = |start: &str| {
            find_manifest_root(&VfsPath::new(start).unwrap(), fs.as_ref())
                .map(|root| root.as_str().to_owned())
        };
        assert_eq!(
            find("/outer/project/parts").as_deref(),
            Some("/outer/project")
        );
        assert_eq!(find("/outer/project").as_deref(), Some("/outer/project"));
        assert_eq!(find("/outer").as_deref(), Some("/outer"));
        assert_eq!(find("/plain/parts"), None);
    }

    #[test]
    fn a_full_manifest_parses_with_no_diagnostics() {
        let raw = r#"
manifest_version = 1

[project]
name = "sonata-in-c"
title = "Sonata in C"
composer = "A. Composer"
description = "A sonata"
tags = ["piano", "solo"]

[lilypond]
version = ">=2.24"

[[entry]]
path = "score.ly"
name = "Full score"
default = true

[include]
paths = ["lib", "../shared"]

[build]
output-dir = "out"
default-profile = "draft"

[build.profiles.draft]
formats = ["svg"]
backend = "svg"
options = { point-and-click = true }

[files]
exclude = ["drafts/**", "*.bak"]
include-hidden = false
"#;
        let (manifest, diagnostics) = Manifest::parse(&text(raw), FileId::from_raw(0));
        assert_eq!(diagnostics, Vec::new(), "{diagnostics:#?}");
        assert_eq!(manifest.name(), "sonata-in-c");
        assert_eq!(manifest.title(), Some("Sonata in C"));
        assert_eq!(manifest.tags(), &["piano".to_owned(), "solo".to_owned()]);
        assert_eq!(manifest.entries().len(), 1);
        assert_eq!(manifest.entries()[0].path, Utf8PathBuf::from("score.ly"));
        assert!(manifest.entries()[0].default);
        assert_eq!(
            manifest.include_paths(),
            &[Utf8PathBuf::from("lib"), Utf8PathBuf::from("../shared")]
        );
        assert_eq!(manifest.output_dir(), &Utf8PathBuf::from("out"));
        assert_eq!(manifest.profiles().len(), 1);
        assert!(!manifest.is_synthetic());
        assert!(!manifest.is_degraded());
    }

    #[test]
    fn an_unknown_key_is_a_warning_with_a_suggestion() {
        let raw = "manifest_version = 1\n[project]\nname = \"x\"\ntilte = \"typo\"\n";
        let (_manifest, diagnostics) = Manifest::parse(&text(raw), FileId::from_raw(0));
        let unknown = diagnostics
            .iter()
            .find(|d| d.code == UNKNOWN_KEY)
            .expect("one unknown key");
        assert_eq!(unknown.severity, Severity::Warning);
        assert!(unknown.message.contains("title"), "{}", unknown.message);
    }

    #[test]
    fn a_wrong_type_is_an_error_and_the_field_defaults() {
        let raw = "manifest_version = 1\n[project]\nname = 5\n";
        let (manifest, diagnostics) = Manifest::parse(&text(raw), FileId::from_raw(0));
        assert!(diagnostics
            .iter()
            .any(|d| d.code == WRONG_TYPE && d.severity == Severity::Error));
        assert_eq!(manifest.name(), "");
    }

    #[test]
    fn a_missing_project_name_is_an_error_but_still_yields_a_usable_manifest() {
        let raw = "manifest_version = 1\n[project]\n";
        let (manifest, diagnostics) = Manifest::parse(&text(raw), FileId::from_raw(0));
        assert!(diagnostics.iter().any(|d| d.code == MISSING_REQUIRED_KEY));
        assert_eq!(manifest.name(), "");
        manifest
            .clone()
            .apply_directory_name_fallback("fallback-does-not-mutate-clone");
        let mut owned = manifest;
        owned.apply_directory_name_fallback("my-project");
        assert_eq!(owned.name(), "my-project");
    }

    #[test]
    fn missing_manifest_version_is_a_warning_and_assumes_version_one() {
        let raw = "[project]\nname = \"x\"\n";
        let (manifest, diagnostics) = Manifest::parse(&text(raw), FileId::from_raw(0));
        assert!(diagnostics
            .iter()
            .any(|d| d.code == MISSING_MANIFEST_VERSION));
        assert_eq!(manifest.manifest_version(), 1);
    }

    #[test]
    fn a_future_manifest_version_degrades_rather_than_fails() {
        let raw = "manifest_version = 99\n[project]\nname = \"x\"\nkey-from-the-future = 1\n";
        let (manifest, diagnostics) = Manifest::parse(&text(raw), FileId::from_raw(0));
        assert!(diagnostics
            .iter()
            .any(|d| d.code == FUTURE_MANIFEST_VERSION));
        assert!(manifest.is_degraded());
        assert_eq!(manifest.name(), "x");
    }

    #[test]
    fn syntactically_invalid_toml_is_the_one_hard_failure_and_still_reports_a_span() {
        let raw = "manifest_version = [1\n";
        let (manifest, diagnostics) = Manifest::parse(&text(raw), FileId::from_raw(0));
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].code, UNPARSEABLE);
        assert_eq!(diagnostics[0].severity, Severity::Error);
        assert!(manifest.name().is_empty());
    }

    #[test]
    fn synthesised_manifests_are_marked_and_have_sensible_defaults() {
        let manifest = Manifest::synthesise("my-folder");
        assert!(manifest.is_synthetic());
        assert_eq!(manifest.name(), "my-folder");
        assert!(manifest.entries().is_empty());
        assert!(manifest.include_paths().is_empty());
        assert_eq!(manifest.output_dir(), &Utf8PathBuf::from("out"));
        assert_eq!(manifest.lilypond_requirement(), VersionRequirement::Newest);
    }

    #[test]
    fn write_round_trips_an_unmodified_manifest_preserving_comments_and_unknown_keys() {
        let raw = "# a comment nobody should lose\nmanifest_version = 1\n\n[project]\nname = \"x\"\nfrom-the-future = 42\n";
        let (manifest, _diagnostics) = Manifest::parse(&text(raw), FileId::from_raw(0));
        let written = manifest.write(Some(&text(raw))).expect("round-trips");
        assert!(written.contains("# a comment nobody should lose"));
        assert!(written.contains("from-the-future = 42"));
        assert!(written.contains("name = \"x\""));
    }

    #[test]
    fn write_produces_a_fresh_document_with_no_existing_text() {
        let manifest = Manifest::synthesise("fresh");
        let written = manifest.write(None).expect("fresh write succeeds");
        assert!(written.contains("name = \"fresh\""));
        assert!(written.contains("manifest_version = 1"));
    }

    /// The structured editor's core promise, on the two tables the structured editor actually
    /// edits: a comment attached to an `[[entry]]`, a key from a newer LilyForge inside it, and the
    /// profile's own hand-written option table all survive a parse/write round-trip untouched.
    #[test]
    fn write_preserves_comments_and_unknown_keys_inside_entries_and_profiles() {
        let raw = "\
manifest_version = 1

[project]
name = \"sonata\"

# The one everybody opens first.
[[entry]]
path = \"score.ly\"
name = \"Full score\"
default = true
transposition-from-the-future = \"c\"

[[entry]]
path = \"parts/violin.ly\"
name = \"Violin part\"

# Fast, ugly, for proofreading.
[build.profiles.draft]
formats = [\"svg\"]
backend = \"svg\"
options = { point-and-click = true }
";
        let (manifest, _diagnostics) = Manifest::parse(&text(raw), FileId::from_raw(0));
        assert_eq!(manifest.entries().len(), 2);

        let written = manifest.write(Some(&text(raw))).expect("round-trips");

        assert!(
            written.contains("# The one everybody opens first."),
            "{written}"
        );
        assert!(
            written.contains("# Fast, ugly, for proofreading."),
            "{written}"
        );
        assert!(
            written.contains("transposition-from-the-future = \"c\""),
            "{written}"
        );
        assert!(written.contains("point-and-click = true"), "{written}");
        // Order is preserved: the full score is still first.
        let score_at = written.find("score.ly").expect("score.ly is written");
        let violin_at = written
            .find("parts/violin.ly")
            .expect("the part is written");
        assert!(score_at < violin_at, "{written}");
        // And nothing was upgraded: no version-2 key is in use.
        assert!(written.contains("manifest_version = 1"), "{written}");

        // The round-trip produces the same model, which is the "the same validated model as
        // raw editing".
        let (again, _diagnostics) = Manifest::parse(&text(&written), FileId::from_raw(0));
        assert_eq!(again.entries(), manifest.entries());
        assert_eq!(again.profiles(), manifest.profiles());
    }

    #[test]
    fn an_entry_added_through_the_model_is_written_without_disturbing_the_others() {
        let raw = "manifest_version = 1\n\n[project]\nname = \"x\"\n\n# keep me\n[[entry]]\npath = \"score.ly\"\n";
        let (mut manifest, _diagnostics) = Manifest::parse(&text(raw), FileId::from_raw(0));
        manifest.entries.push(ManifestEntry {
            path: Utf8PathBuf::from("parts/viola.ly"),
            name: Some("Viola".to_owned()),
            default: false,
            role: None,
        });

        let written = manifest.write(Some(&text(raw))).expect("round-trips");
        assert!(written.contains("# keep me"), "{written}");
        assert!(written.contains("parts/viola.ly"), "{written}");
        assert!(written.contains("manifest_version = 1"), "{written}");
    }

    #[test]
    fn removing_an_entry_removes_exactly_one_table() {
        let raw = "manifest_version = 1\n\n[project]\nname = \"x\"\n\n[[entry]]\npath = \"a.ly\"\n\n[[entry]]\npath = \"b.ly\"\n";
        let (mut manifest, _diagnostics) = Manifest::parse(&text(raw), FileId::from_raw(0));
        manifest.entries.pop();
        let written = manifest.write(Some(&text(raw))).expect("round-trips");
        assert!(written.contains("a.ly"), "{written}");
        assert!(!written.contains("b.ly"), "{written}");
    }

    #[test]
    fn a_deleted_profile_is_removed_and_the_survivors_keep_their_comments() {
        let raw = "manifest_version = 1\n\n[project]\nname = \"x\"\n\n# keep\n[build.profiles.draft]\nformats = [\"svg\"]\n\n[build.profiles.gone]\nformats = [\"pdf\"]\n";
        let (mut manifest, _diagnostics) = Manifest::parse(&text(raw), FileId::from_raw(0));
        manifest.profiles.remove("gone");
        let written = manifest.write(Some(&text(raw))).expect("round-trips");
        assert!(written.contains("# keep"), "{written}");
        assert!(written.contains("build.profiles.draft"), "{written}");
        assert!(!written.contains("build.profiles.gone"), "{written}");
    }

    /// A role parses, and every unrecognised spelling is preserved as written rather than coerced
    /// or dropped.
    #[test]
    fn an_entry_role_parses_and_an_unknown_one_is_preserved_verbatim() {
        let raw = "manifest_version = 2\n\n[project]\nname = \"x\"\n\n[[entry]]\npath = \"score.ly\"\nrole = \"score\"\n\n[[entry]]\npath = \"reduction.ly\"\nrole = \"klavierauszug\"\n";
        let (manifest, diagnostics) = Manifest::parse(&text(raw), FileId::from_raw(0));

        assert!(
            !diagnostics.iter().any(|d| d.code == UNKNOWN_KEY),
            "`role` is a known key: {diagnostics:?}"
        );
        assert_eq!(manifest.entries()[0].role, Some(TargetRole::Score));
        assert_eq!(
            manifest.entries()[1].role,
            Some(TargetRole::Other("klavierauszug".to_owned()))
        );
        let written = manifest.write(Some(&text(raw))).expect("round-trips");
        assert!(written.contains("role = \"klavierauszug\""), "{written}");
    }

    /// The migration rule: a version-1 manifest that acquires a role is raised to version 2, and
    /// one that does not is left exactly where it was.
    #[test]
    fn the_manifest_version_rises_only_when_a_version_two_key_is_actually_used() {
        let raw =
            "manifest_version = 1\n\n[project]\nname = \"x\"\n\n[[entry]]\npath = \"score.ly\"\n";
        let (manifest, _diagnostics) = Manifest::parse(&text(raw), FileId::from_raw(0));
        assert_eq!(manifest.required_version(), 1);
        assert!(manifest
            .write(Some(&text(raw)))
            .expect("round-trips")
            .contains("manifest_version = 1"));

        let (mut with_role, _diagnostics) = Manifest::parse(&text(raw), FileId::from_raw(0));
        with_role.entries[0].role = Some(TargetRole::Score);
        assert_eq!(with_role.required_version(), ROLE_KEY_VERSION);
        let written = with_role.write(Some(&text(raw))).expect("round-trips");
        assert!(written.contains("manifest_version = 2"), "{written}");
        assert!(written.contains("role = \"score\""), "{written}");
    }

    /// A version-1 manifest keeps loading unchanged: no role anywhere, no diagnostic, no degraded
    /// mode.
    #[test]
    fn a_version_one_manifest_still_loads_with_roles_simply_absent() {
        let raw = "manifest_version = 1\n\n[project]\nname = \"x\"\n\n[[entry]]\npath = \"score.ly\"\nname = \"Full score\"\ndefault = true\n";
        let (manifest, diagnostics) = Manifest::parse(&text(raw), FileId::from_raw(0));
        assert!(!manifest.is_degraded());
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert_eq!(manifest.entries()[0].role, None);
    }

    #[test]
    fn a_future_manifest_keeps_its_declared_version_across_a_round_trip() {
        let raw = "manifest_version = 99\n\n[project]\nname = \"x\"\n";
        let (manifest, _diagnostics) = Manifest::parse(&text(raw), FileId::from_raw(0));
        assert_eq!(manifest.required_version(), 99);
        assert!(manifest
            .write(Some(&text(raw)))
            .expect("round-trips")
            .contains("manifest_version = 99"));
    }

    #[test]
    fn write_rejects_existing_text_that_is_not_valid_toml() {
        let manifest = Manifest::synthesise("x");
        let broken = text("not [ valid");
        let error = manifest.write(Some(&broken)).unwrap_err();
        assert!(matches!(error, ProjectError::ManifestUnparseable { .. }));
    }

    #[test]
    fn levenshtein_distance_is_symmetric_and_zero_for_equal_strings() {
        assert_eq!(levenshtein("title", "title"), 0);
        assert_eq!(levenshtein("title", "tilte"), levenshtein("tilte", "title"));
        assert_eq!(levenshtein("title", "tilte"), 2);
    }
}
