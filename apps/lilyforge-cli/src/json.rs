// SPDX-License-Identifier: GPL-3.0-or-later

//! The declared shapes of `--json` output.
//!
//! # Why these are types and not `json!` literals
//!
//! The JSON a command emits is **part of the CLI's contract**: `docs/ARCHITECTURE.md` §10 lists the
//! CLI as an extension point with versioned shapes, and scripts will depend on them. A shape
//! written as a `serde_json::json!` literal is a contract that exists only in the body of the
//! function that prints it — it cannot be checked, cannot be re-used, and drifts the first time
//! somebody renames a field in the code that fills it in.
//!
//! Written as types, the shape is declared once, the compiler checks that every field is filled,
//! the integration tests parse the output back into the same type, and **`lilybridge` re-uses these
//! as wire DTOs** where the shapes agree, rather than defining them a second time.
//!
//! # Which response types derive from `lilybridge`'s DTOs, and which deliberately do not
//!
//! A command's response type derives from `lilybridge`'s DTO only where that causes **no observable
//! `--json` change**. For `toolchain` (this file's `ToolchainSummary`/`ToolchainInfoResponse`) and
//! `config show` (`cmd::config::show`), both hold at once: the CLI's existing shape and
//! `lilybridge::dto::build::ToolchainDto`/`dto::settings::SettingsDto` line up closely enough that
//! a thin wrapper — cherry-picking the summary-view fields, adding the one or two fields that are
//! genuinely properties of *this CLI invocation* (`is-default`, the per-key layer lookup) rather
//! than of the domain — reproduces today's output exactly while genuinely deriving from the DTO.
//!
//! `build`, `convert` and `project` are **not** migrated, and stay on their own local types below,
//! for reasons specific to each that a wrapper cannot paper over:
//!
//! - **`build`**: `lilybridge::dto::build::ArtifactHandleDto` deliberately carries no path (the
//!   binary-payload rule — a boundary DTO never trusts a payload consumer with a local filesystem
//!   path). `BuildArtifact` here does, because a script running `lilyforge build --json` on the
//!   same machine that produced the artifact needs exactly that path to find the SVG. Routing
//!   through the DTO would silently drop functionality scripts depend on today, which is a bigger
//!   violation of "no observable change" than not reusing the type. Likewise
//!   `dto::diagnostic::DiagnosticDto` fixes its position encoding at UTF-16 (Monaco/LSP's
//!   convention); `BuildDiagnostic` here reports UTF-32 code points (LilyPond's own convention,
//!   `docs/POSITION-ENCODING.md` §6.1) — genuinely different numbers for the same score whenever it
//!   contains non-BMP characters, not a naming difference a wrapper could reconcile.
//! - **`convert`**, **`project`**: not yet reviewed against a lilybridge DTO with the same
//!   rigour; left as a follow-up rather than migrated speculatively. `fixtures`/`fmt`/`check`
//!   remain locally typed for a separate reason: their domain is not one `lilybridge` projects.
//!
//! # The standing rule
//!
//! Every command's response type is here, and its shape is documented in `docs/CLI.md`.
//!
//! # Conventions these types keep
//!
//! - **`kebab-case` field names.** They are read from shell scripts as often as from code, and
//!   `jq '.data_tree'` is uglier than `jq '.data-tree'` in neither direction — but the whole
//!   ecosystem already spells enum variants that way in `serde`, and one convention is worth more
//!   than the better of two.
//! - **No `null` where absence is meaningful.** An optional field is omitted, so
//!   `has("guile-version")` distinguishes "not reported" from "reported as nothing".
//! - **Paths are strings**, absolute, in the platform's own spelling as `VfsPath` normalises it.

use lilybridge::dto::build::{DiscoverySourceDto, IdentificationChannelDto, ToolchainDto};
use lilytool::{DiscoverySource, LilyPondVersion, RejectedCandidate, Toolchain};
use serde::Serialize;

/// The document `lilyforge --version` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct VersionResponse {
    /// The version of this binary.
    pub(crate) cli: String,
    /// The workspace version every crate in this build shares.
    pub(crate) workspace: String,
    /// The LilyPond the default toolchain reports, if there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) lilypond: Option<LilyPondVersion>,
    /// That toolchain's binary.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) lilypond_binary: Option<String>,
    /// What this binary was built from.
    pub(crate) build: VersionBuild,
}

/// The `build` object of [`VersionResponse`].
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct VersionBuild {
    /// The full commit hash, when the build was told it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) commit: Option<String>,
    /// `clean`, `dirty` or `unknown`.
    pub(crate) source: &'static str,
    /// The cargo profile.
    pub(crate) profile: &'static str,
    /// The target triple.
    pub(crate) target: &'static str,
    /// `SOURCE_DATE_EPOCH`, when the build was given one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) source_date_epoch: Option<u64>,
}

impl From<lilycore::build_info::BuildInfo> for VersionBuild {
    fn from(info: lilycore::build_info::BuildInfo) -> Self {
        Self {
            commit: info.commit.map(str::to_owned),
            source: info.source.as_str(),
            profile: info.profile,
            target: info.target,
            source_date_epoch: info.source_date_epoch,
        }
    }
}

/// The document `lilyforge toolchain list` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ToolchainListResponse {
    /// Every installation found, newest first.
    pub(crate) toolchains: Vec<ToolchainSummary>,
    /// Every candidate that was probed and refused, with its reason.
    ///
    /// Present even when empty. This is the field that answers "why isn't my LilyPond detected?",
    /// and a consumer should not have to check whether it exists before reading it.
    pub(crate) rejected: Vec<RejectedSummary>,
    /// Every path a *user* named that resolved to no executable at all.
    ///
    /// Distinct from `rejected`, which holds candidates that were executed and refused: this is
    /// "the LilyPond you asked for is not there", not "this is not LilyPond". Present even when
    /// empty, for the same reason.
    pub(crate) unresolved: Vec<UnresolvedBindingSummary>,
}

/// One path a user named that produced nothing to probe.
///
/// Named for the *binding*, not merely "unresolved", because this module already has an
/// `UnresolvedSummary` for an `\include` that did not resolve — a different thing about a
/// different kind of path, and one the two would be confused for each other under one name.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct UnresolvedBindingSummary {
    /// Exactly what the user wrote — not necessarily a valid path, which is the point.
    pub(crate) value: String,
    /// Which precedence layer expressed it.
    pub(crate) source: DiscoverySource,
    /// Why it resolved to nothing.
    pub(crate) reason: String,
}

impl UnresolvedBindingSummary {
    /// Project an [`UnresolvedBinding`](lilytool::UnresolvedBinding).
    pub(crate) fn of(unresolved: &lilytool::UnresolvedBinding) -> Self {
        Self {
            value: unresolved.value.clone(),
            source: unresolved.source,
            reason: unresolved.reason.clone(),
        }
    }
}

/// One installation, as `toolchain list` reports it.
///
/// Built from [`ToolchainDto`] — the canonical, boundary-crossing projection of [`Toolchain`] —
/// cherry-picking the summary-level fields and adding `is-default`, which is a property of *this
/// registry's* current selection, not of the toolchain itself, so it does not belong on the DTO.
/// `ToolchainInfoResponse` below adds the fields `ToolchainDto` also carries that a plain list view
/// does not need (`capabilities`, `scm-dir`, `ly-dir`, `companions`).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ToolchainSummary {
    /// Its version.
    pub(crate) version: String,
    /// Its binary.
    pub(crate) binary: String,
    /// Its data tree.
    pub(crate) datadir: String,
    /// The Guile it runs on, if it said.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) guile_version: Option<String>,
    /// Which precedence layer found it.
    pub(crate) discovered_via: DiscoverySourceDto,
    /// Which channel its facts came from.
    pub(crate) identified_via: IdentificationChannelDto,
    /// Whether it is the one that would be used by default.
    pub(crate) is_default: bool,
}

impl ToolchainSummary {
    /// Project a [`Toolchain`], via [`ToolchainDto`].
    pub(crate) fn of(toolchain: &Toolchain, is_default: bool) -> Self {
        let dto = ToolchainDto::from(toolchain);
        Self {
            version: dto.version,
            binary: dto.binary,
            datadir: dto.datadir,
            guile_version: dto.guile_version,
            discovered_via: dto.discovered_via,
            identified_via: dto.identified_via,
            is_default,
        }
    }
}

/// One refused candidate.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct RejectedSummary {
    /// The path.
    pub(crate) path: String,
    /// Which precedence layer produced it.
    pub(crate) source: DiscoverySource,
    /// Why it was refused.
    pub(crate) reason: String,
}

impl RejectedSummary {
    /// Project a [`RejectedCandidate`].
    pub(crate) fn of(rejected: &RejectedCandidate) -> Self {
        Self {
            path: rejected.path.as_str().to_owned(),
            source: rejected.source,
            reason: rejected.reason.clone(),
        }
    }
}

/// The document `lilyforge toolchain info` emits: everything [`ToolchainDto`] carries — including
/// `scm-dir`/`ly-dir`/`companions`/`capabilities`, which the list view's [`ToolchainSummary`]
/// deliberately omits — plus `is-default`, which (as on [`ToolchainSummary`]) is a property of the
/// registry's current selection rather than of the toolchain itself.
///
/// **One tiny, deliberate output change from before this migration**: [`ToolchainDto`]'s nested
/// `capabilities.options[].default` is *omitted* when an option has no default, per this crate's
/// own stated convention ("no `null` where absence is meaningful") — the type it replaces embedded
/// `lilytool::OptionInfo` directly, which (being a foundational type with no CLI-specific
/// convention of its own) served `"default": null` instead. Recorded here and in `CHANGELOG.md`
/// rather than silently left for someone to notice.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ToolchainInfoResponse {
    /// The installation, with everything [`ToolchainDto`] carries.
    #[serde(flatten)]
    pub(crate) toolchain: ToolchainDto,
    /// Whether it is the one that would be used by default.
    pub(crate) is_default: bool,
}

/// The document `lilyforge toolchain check` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ToolchainCheckResponse {
    /// Whether a usable installation exists.
    pub(crate) usable: bool,
    /// The one that would be used, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) toolchain: Option<ToolchainSummary>,
    /// The candidates that were refused.
    pub(crate) rejected: Vec<RejectedSummary>,
    /// The paths a user named that resolved to nothing. See
    /// [`ToolchainListResponse::unresolved`].
    pub(crate) unresolved: Vec<UnresolvedBindingSummary>,
    /// What to do about it, when there is nothing usable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) advice: Option<String>,
}

/// The document `lilyforge toolchain refresh` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ToolchainRefreshResponse {
    /// How many cache entries were removed.
    pub(crate) entries_removed: usize,
    /// Where the cache is.
    pub(crate) cache_dir: String,
    /// What the fresh probe found.
    pub(crate) toolchains: Vec<ToolchainSummary>,
}

/// The document `lilyforge config show` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ConfigShowResponse {
    /// Every setting, with the layer that supplied it.
    pub(crate) settings: Vec<ConfigSetting>,
    /// Every configuration file that contributed, in ascending precedence.
    pub(crate) files: Vec<ConfigFileSummary>,
    /// Every value that was supplied and could not be used.
    pub(crate) problems: Vec<ConfigProblemSummary>,
}

/// One resolved setting.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ConfigSetting {
    /// The dotted key.
    pub(crate) key: String,
    /// Its value, as JSON of the same shape the TOML has.
    pub(crate) value: serde_json::Value,
    /// The layer that supplied it. `default` means nobody did.
    pub(crate) layer: String,
}

/// One configuration file that was read.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ConfigFileSummary {
    /// Which layer it supplies.
    pub(crate) layer: String,
    /// Where it is.
    pub(crate) path: String,
    /// Whether it exists. A file that does not is not an error, and saying so is more useful than
    /// omitting it.
    pub(crate) exists: bool,
}

/// One rejected configuration value.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ConfigProblemSummary {
    /// The dotted key, or the empty string for a problem with the file as a whole.
    pub(crate) key: String,
    /// Which layer supplied it.
    pub(crate) layer: String,
    /// The diagnostic code.
    pub(crate) code: String,
    /// How bad it is.
    pub(crate) severity: String,
    /// What is wrong.
    pub(crate) message: String,
}

/// The document `lilyforge config path` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ConfigPathResponse {
    /// The platform configuration directory.
    pub(crate) config_dir: String,
    /// The platform cache directory.
    pub(crate) cache_dir: String,
    /// The platform data directory.
    pub(crate) data_dir: String,
    /// Every configuration file location, whether or not it exists.
    pub(crate) files: Vec<ConfigFileSummary>,
}

/// The document `lilyforge fixtures list` emits.
///
/// Gated on the `fixtures` feature along with the command group it belongs to, so that a shipped
/// binary carries neither.
#[cfg(feature = "fixtures")]
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct FixtureListResponse {
    /// Where the corpus is.
    pub(crate) root: String,
    /// The manifest schema version.
    pub(crate) manifest_version: u32,
    /// How many fixtures the whole corpus holds.
    pub(crate) total: usize,
    /// The selected fixtures.
    pub(crate) fixtures: Vec<FixtureSummary>,
}

/// One fixture.
#[cfg(feature = "fixtures")]
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct FixtureSummary {
    /// Its identifier.
    pub(crate) id: String,
    /// Its category.
    pub(crate) category: String,
    /// Its file, relative to the corpus root.
    pub(crate) path: String,
    /// What it exercises.
    pub(crate) description: String,
    /// What LilyPond does with it.
    pub(crate) expectation: String,
    /// Why, when it is rejected.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) reason: Option<String>,
    /// Its tags.
    pub(crate) tags: Vec<String>,
}

/// The document `lilyforge fixtures verify` emits.
#[cfg(feature = "fixtures")]
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct FixtureVerifyResponse {
    /// The LilyPond the corpus was compiled with.
    pub(crate) lilypond: LilyPondVersion,
    /// How many fixtures were checked.
    pub(crate) checked: usize,
    /// How many did what the manifest claims.
    pub(crate) agreements: usize,
    /// Every one that did not.
    pub(crate) disagreements: Vec<FixtureDisagreement>,
}

/// One fixture whose declared expectation did not hold.
#[cfg(feature = "fixtures")]
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct FixtureDisagreement {
    /// The fixture.
    pub(crate) id: String,
    /// What the manifest claims.
    pub(crate) declared: String,
    /// What LilyPond did.
    pub(crate) observed: String,
    /// LilyPond's own first complaint, when it had one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) detail: Option<String>,
}

/// The document `lilyforge project info` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ProjectInfoResponse {
    /// The project root, absolute.
    pub(crate) root: String,
    /// `project.name`.
    pub(crate) name: String,
    /// `real` if `lilyforge.toml` exists, `synthetic` otherwise.
    pub(crate) manifest_origin: String,
    /// How many diagnostics the manifest produced.
    pub(crate) manifest_diagnostics: usize,
    /// `lilypond.version`, or `newest` when the manifest says nothing.
    pub(crate) lilypond_requirement: String,
    /// The installation that satisfies it, if one was found.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) satisfying_toolchain: Option<String>,
    /// How many files have each role. Always present, one entry per role that has at least one
    /// file.
    pub(crate) file_counts: Vec<FileRoleCount>,
    /// Every entry point.
    pub(crate) entry_points: Vec<EntryPointSummary>,
    /// The output directory, absolute.
    pub(crate) output_dir: String,
    /// Read-only VCS status.
    pub(crate) vcs: VcsSummary,
}

/// How many files have one [`crate::json::ProjectFileSummary::role`].
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct FileRoleCount {
    /// The role.
    pub(crate) role: String,
    /// How many files have it.
    pub(crate) count: usize,
}

/// One entry point, as JSON.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct EntryPointSummary {
    /// Its path, relative to the project root when it is under it.
    pub(crate) path: String,
    /// Its display name.
    pub(crate) name: String,
    /// `declared` or `inferred`.
    pub(crate) origin: String,
    /// Its rank; `0` for every declared entry.
    pub(crate) rank: u32,
    /// Whether this is `Project::default_entry_point`.
    pub(crate) default: bool,
}

/// Read-only VCS status, as JSON.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct VcsSummary {
    /// Whether a usable repository was found.
    pub(crate) available: bool,
    /// Why not, when it was not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) reason: Option<String>,
    /// The current branch, on a usable repository.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) branch: Option<String>,
    /// `HEAD`'s short id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) head: Option<String>,
    /// Whether the working tree has changes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) dirty: Option<bool>,
}

/// The document `lilyforge project files` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ProjectFilesResponse {
    /// The project root.
    pub(crate) root: String,
    /// The selected files.
    pub(crate) files: Vec<ProjectFileSummary>,
}

/// One file, as `project files` reports it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ProjectFileSummary {
    /// Its path, absolute.
    pub(crate) path: String,
    /// Its role.
    pub(crate) role: String,
    /// Whether it is an entry point.
    pub(crate) is_entry_point: bool,
    /// Whether some other file includes it.
    pub(crate) is_included: bool,
    /// Its size in bytes.
    pub(crate) size: u64,
}

/// The document `lilyforge project includes` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ProjectIncludesResponse {
    /// The project root.
    pub(crate) root: String,
    /// The entry point this compilation unit was built from.
    pub(crate) entry: String,
    /// Every file in the compilation unit, entry first, in deterministic order.
    pub(crate) files: Vec<String>,
    /// Every `\include` resolved into the LilyPond data tree.
    pub(crate) system_includes: Vec<String>,
    /// Every `\include` that did not resolve.
    pub(crate) unresolved: Vec<UnresolvedSummary>,
}

/// One unresolved `\include`, as JSON.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct UnresolvedSummary {
    /// The including file.
    pub(crate) from: String,
    /// The spelling that did not resolve.
    pub(crate) spelling: String,
    /// Every directory that was searched, in LilyPond's own order.
    pub(crate) searched: Vec<String>,
}

/// The document `lilyforge project init` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ProjectInitResponse {
    /// The project root.
    pub(crate) root: String,
    /// Where `lilyforge.toml` was (or, with `--dry-run`, would be) written.
    pub(crate) path: String,
    /// Whether the file was actually written.
    pub(crate) written: bool,
    /// The content, when `--dry-run` asked to see it without writing it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) dry_run_content: Option<String>,
}

/// The document `lilyforge project new` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ProjectNewResponse {
    /// The new project's root.
    pub(crate) root: String,
    /// The template instantiated.
    pub(crate) template: String,
    /// Every file written, absolute.
    pub(crate) files: Vec<String>,
}

/// The document `lilyforge project templates` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ProjectTemplatesResponse {
    /// The available templates.
    pub(crate) templates: Vec<TemplateSummary>,
}

/// One template, as JSON.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct TemplateSummary {
    /// Its id.
    pub(crate) id: String,
    /// Its display name.
    pub(crate) name: String,
    /// A one-line description.
    pub(crate) description: String,
}

/// The document `lilyforge project metadata` emits — the headless equivalent, field for field the
/// same shape `lilybridge`'s `project/metadata` projects (`crates/lilybridge/src/dto/metadata.rs`).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ProjectMetadataResponse {
    /// Every top-level (file-scope) `identifier = value` assignment.
    pub(crate) file_assignments: Vec<HeaderFieldSummary>,
    /// Every `\book`, in source order.
    pub(crate) books: Vec<BookMetadataSummary>,
    /// Every `\score` at the top level (outside any `\book`), in source order.
    pub(crate) top_level_scores: Vec<ScoreMetadataSummary>,
    /// The statically inferred context hierarchy, when the file's own `\version` names a
    /// supported line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) context_tree: Option<ContextTreeSummary>,
}

/// One `identifier = value` field, raw and unparsed.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct HeaderFieldSummary {
    pub(crate) name: String,
    pub(crate) value: String,
}

/// One `\score { … }`'s own metadata.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ScoreMetadataSummary {
    pub(crate) header: Vec<HeaderFieldSummary>,
    pub(crate) paper: Vec<HeaderFieldSummary>,
    pub(crate) layout: Vec<HeaderFieldSummary>,
}

/// One `\bookpart { … }`'s own metadata and its scores.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct BookPartMetadataSummary {
    pub(crate) header: Vec<HeaderFieldSummary>,
    pub(crate) paper: Vec<HeaderFieldSummary>,
    pub(crate) layout: Vec<HeaderFieldSummary>,
    pub(crate) scores: Vec<ScoreMetadataSummary>,
}

/// One `\book { … }`'s own metadata, its bookparts, and any scores directly inside it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct BookMetadataSummary {
    pub(crate) header: Vec<HeaderFieldSummary>,
    pub(crate) paper: Vec<HeaderFieldSummary>,
    pub(crate) layout: Vec<HeaderFieldSummary>,
    pub(crate) book_parts: Vec<BookPartMetadataSummary>,
    pub(crate) scores: Vec<ScoreMetadataSummary>,
}

/// One node in the statically inferred context tree.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ContextNodeSummary {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) context_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) name: Option<String>,
    /// 1-based line/column where this context was introduced, when the offset resolved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) column: Option<usize>,
    /// Index into the tree's own `nodes` of this node's parent, `None` at the root.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) parent: Option<usize>,
    /// Whether this nesting was statically confirmed valid, and if not, why not.
    pub(crate) nesting: String,
}

/// The statically inferred context tree for one file.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ContextTreeSummary {
    pub(crate) nodes: Vec<ContextNodeSummary>,
}

/// The document `lilyforge build` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct BuildResponse {
    /// `succeeded`, `succeeded-with-warnings`, `failed`, `timed-out`, `cancelled`, or `not-run`.
    pub(crate) status: String,
    /// The child's exit code, when it ran to completion.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) exit_code: Option<i32>,
    /// Whether this result came from the artifact cache without spawning LilyPond at all.
    pub(crate) cached: bool,
    /// The entry point that was built, absolute.
    pub(crate) entry: String,
    /// The profile that was used.
    pub(crate) profile: String,
    /// The LilyPond that ran.
    pub(crate) lilypond: LilyPondVersion,
    /// Every diagnostic, resolved to a path and a position a reader can act on.
    pub(crate) diagnostics: Vec<BuildDiagnostic>,
    /// Every artifact confirmed to have been written by this build.
    pub(crate) artifacts: Vec<BuildArtifact>,
    /// Files LilyPond itself named as having failed, from its own summary line.
    pub(crate) failed_files: Vec<String>,
    /// `false` if the log did not look like English — a sign locale forcing failed.
    pub(crate) locale_understood: bool,
    /// Each phase reached, and how long into the build it started.
    pub(crate) phases: Vec<BuildPhaseSummary>,
    /// How the build was actually invoked, for a bug report.
    pub(crate) invocation: BuildInvocationSummary,
    /// The grob manifest's path, when `--instrumented` was given and LilyPond wrote one — absent
    /// from a plain build, which never asks the probe to run at all.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) manifest: Option<String>,
}

/// One diagnostic, with its `FileId` already resolved to a path and a 1-based line/column.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct BuildDiagnostic {
    /// `error`, `warning`, `information`, or `hint`.
    pub(crate) severity: String,
    /// The diagnostic code — `LB0000` for every LilyPond diagnostic, which `lilybuild` does not
    /// catalogue.
    pub(crate) code: String,
    /// LilyPond's own message, plus any search path or Guile trailer appended to it.
    pub(crate) message: String,
    /// The file it names, absolute. `None` when the file could not be resolved at all.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) file: Option<String>,
    /// 1-based line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) line: Option<u32>,
    /// 1-based column, counted in Unicode code points — LilyPond's own unit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) column: Option<u32>,
}

/// One artifact, as JSON.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct BuildArtifact {
    /// Where it is, absolute.
    pub(crate) path: String,
    /// `score`, `cropped`, `preview`, `page`, `log`, `midi`, or `other`.
    pub(crate) kind: String,
    /// The page number, for a `page` artifact.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) page: Option<u32>,
    /// Its format, e.g. `svg`.
    pub(crate) format: String,
    /// Its size in bytes.
    pub(crate) size: u64,
}

/// One phase reached, as JSON.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct BuildPhaseSummary {
    /// The phase's name.
    pub(crate) phase: String,
    /// The format being converted to, when `phase` is `converting`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) format: Option<String>,
    /// Milliseconds after the build started that this phase began.
    pub(crate) elapsed_ms: u128,
}

/// The recorded invocation, as JSON.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct BuildInvocationSummary {
    /// The LilyPond binary.
    pub(crate) binary: String,
    /// The argument vector, `lilypond` itself excluded.
    pub(crate) argv: Vec<String>,
    /// The working directory.
    pub(crate) cwd: String,
    /// The locale used for `LC_ALL`/`LANG`.
    pub(crate) locale: String,
    /// Whether that locale was confirmed present.
    pub(crate) locale_confirmed: bool,
}

/// The document `lilyforge build cache list` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct CacheListResponse {
    /// Every entry currently stored.
    pub(crate) entries: Vec<CacheEntrySummary>,
    /// The store's total size in bytes.
    pub(crate) total_bytes: u64,
    /// Hits since this process started.
    pub(crate) hits: u64,
    /// Misses since this process started.
    pub(crate) misses: u64,
}

/// One cache entry, as JSON.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct CacheEntrySummary {
    /// The cache key.
    pub(crate) key: String,
    /// Its size in bytes.
    pub(crate) size_bytes: u64,
    /// When it was last read or written, as Unix milliseconds.
    pub(crate) last_access_unix_ms: u128,
}

/// The document `lilyforge build cache gc` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct CacheGcResponse {
    /// How many entries were evicted.
    pub(crate) evicted: usize,
    /// How many bytes were reclaimed.
    pub(crate) reclaimed_bytes: u64,
    /// How many entries remain.
    pub(crate) remaining: usize,
}

/// The document `lilyforge build cache clear` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct CacheClearResponse {
    /// How many entries were removed.
    pub(crate) removed: usize,
}

/// The document `lilyforge convert` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ConvertResponse {
    /// The file that was checked.
    pub(crate) file: String,
    /// Whether a conversion was proposed (without `--apply`) or applied (with it).
    pub(crate) changed: bool,
    /// The version the file declared, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) from: Option<LilyPondVersion>,
    /// The target version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) to: Option<LilyPondVersion>,
    /// The diff, when `--apply` was not given and a conversion was proposed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) diff: Option<String>,
    /// The `.ly~` backup path, when `--apply` was given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) backup: Option<String>,
}

/// The document `lilyforge fmt` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct FmtResponse {
    /// The file that was formatted, or `<stdin>`.
    pub(crate) path: String,
    /// Whether the source was already canonically formatted.
    pub(crate) already_formatted: bool,
    /// The formatted result (or, with `--range`, just the affected region). Empty with `--check`
    /// or `--write`, neither of which prints the content.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) output: String,
}

/// The document `lilyforge check` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct CheckResponse {
    /// The project root.
    pub(crate) root: String,
    /// Every diagnostic found, sorted by file then position
    /// (`lilycore::diagnostic::sort`/`dedup`'s own order).
    pub(crate) diagnostics: Vec<CheckDiagnostic>,
    /// How many of [`CheckResponse::diagnostics`] are errors — what the exit code is based on.
    pub(crate) error_count: usize,
}

/// One diagnostic, as `check` reports it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct CheckDiagnostic {
    /// `error`, `warning`, `information`, or `hint`.
    pub(crate) severity: String,
    /// The stable `LP…`/`LF…` code.
    pub(crate) code: String,
    /// The message.
    pub(crate) message: String,
    /// The file it was found in.
    pub(crate) file: String,
    /// The primary span's start byte offset.
    pub(crate) start: u32,
    /// The primary span's end byte offset.
    pub(crate) end: u32,
}

/// The document `lilyforge search` emits — the headless equivalent of the IDE's workspace
/// search/replace.
// `regex`/`case-sensitive`/`truncated`/`applied` are four independent facts about the request and
// its outcome, not four bits of one state machine — see `cmd::search::SearchArgs`'s own identical
// allow for the fuller reasoning.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct SearchResponse {
    /// The project root.
    pub(crate) root: String,
    /// The query as given on the command line.
    pub(crate) pattern: String,
    /// Whether `pattern` was treated as a regular expression.
    pub(crate) regex: bool,
    /// Whether matching was case-sensitive.
    pub(crate) case_sensitive: bool,
    /// Every match found.
    pub(crate) matches: Vec<SearchMatchSummary>,
    /// Always `false` — this crate has no live results panel an unbounded list could overwhelm,
    /// unlike `ls/workspace-search`'s own `MAX_MATCHES` cap.
    pub(crate) truncated: bool,
    /// Present only when `--replace` was given: every file with at least one match, whether or
    /// not `--apply` actually wrote it (see `applied`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) files_changed: Option<Vec<String>>,
    /// Whether `files_changed` were actually written (`--apply`) or only previewed.
    pub(crate) applied: bool,
}

/// One match, as `search` reports it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct SearchMatchSummary {
    /// The file it was found in.
    pub(crate) file: String,
    /// 1-based line number.
    pub(crate) line: u32,
    /// 1-based column, counted in Unicode scalar values.
    pub(crate) column: usize,
    /// The full text of the line the match is on.
    pub(crate) line_text: String,
}

/// The document `lilyforge search --undo` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct SearchUndoResponse {
    /// The project root.
    pub(crate) root: String,
    /// Every file restored from its own `--replace --apply` backup.
    pub(crate) files_restored: Vec<String>,
}

/// One [`groblens::manifest::GrobId`], as `grob inspect`/`grob query` report it — the same
/// `TYPE|CONTEXT|MOMENT|ORDINAL|PIECE` string `--id` accepts, split into fields for a JSON
/// consumer, plus the identical string form for round-tripping back into `--id`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct GrobIdResponse {
    /// The same string `--id` accepts and `crate::cmd::grob` prints as this grob's own handle.
    pub(crate) handle: String,
    /// The grob's type name.
    pub(crate) kind: String,
    /// Root-to-leaf context path segments.
    pub(crate) context: Vec<String>,
    /// The musical moment, `"main-num/main-den;grace-num/grace-den"`.
    pub(crate) moment: String,
    /// Disambiguates siblings sharing every other field.
    pub(crate) ordinal: u32,
    /// Which broken fragment of a spanner this is, `None` if never broken.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) piece: Option<u32>,
}

/// One property's classification, as `grob inspect` reports it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ClassifiedPropertyResponse {
    /// The property's name.
    pub(crate) name: String,
    /// `"default"`, `"modified"`, or `"computed"`.
    pub(crate) classification: String,
    /// The observed value, formatted for display — present for `"modified"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) value: Option<String>,
    /// The callback's name — present for `"computed"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) callback: Option<String>,
}

/// The document `lilyforge grob inspect` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct GrobInspectResponse {
    /// This grob's identity.
    pub(crate) id: GrobIdResponse,
    /// Every interface this grob implements.
    pub(crate) interfaces: Vec<String>,
    /// This grob's X-axis reference-point parent, when it resolved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) x_parent: Option<GrobIdResponse>,
    /// The same, for the Y-axis.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) y_parent: Option<GrobIdResponse>,
    /// The manifest's own always-`0` value, unless `grob inspect --svg` correlated a real page
    /// from this build's own SVG output (`groblens::model::GrobTree::apply_svg_pages`).
    pub(crate) page: u32,
    /// A global, book-wide system ordinal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) system: Option<u32>,
    /// `(negative, positive)`, staff-space, relative to this grob's own reference point.
    pub(crate) extent_x: (f64, f64),
    /// The same, for the Y-axis.
    pub(crate) extent_y: (f64, f64),
    /// This grob's absolute position, in TeX points — real when `--svg` correlated it in from
    /// the build's own SVG output (`groblens::model::GrobTree::apply_svg_positions`), `(0.0,
    /// 0.0)` otherwise (`RawGeometry`'s offset narrowing — see that method's own documentation).
    pub(crate) absolute_position_points: (f64, f64),
    /// The same position, in SVG user units (identical numerically to staff-space, per the
    /// measured 1:1 chain).
    pub(crate) absolute_position_svg_units: (f64, f64),
    /// Every fragment sharing this grob's logical identity — a single-element list for a grob
    /// that was never broken.
    pub(crate) pieces: Vec<GrobIdResponse>,
    /// This grob's property snapshot, classified against `groblens`'s own generated defaults —
    /// empty in this generation of the probe (`docs/GROBLENS-PROBE.md` §4.3: property snapshots
    /// are always empty on the wire), ready for whichever future probe generation populates them.
    pub(crate) properties: Vec<ClassifiedPropertyResponse>,
}

/// The document `lilyforge grob query` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct GrobQueryResponse {
    /// Every grob matching the query, in `GrobId` order.
    pub(crate) grobs: Vec<GrobIdResponse>,
    /// `grobs.len()`, spelled out so a script does not need to count.
    pub(crate) count: usize,
}

/// A value carried by a provenance contribution or an override's desired value — a local mirror
/// of `grobtrace::provenance::ObservedValue`/`override_gen::DesiredValue`, kept local rather than
/// making `grobtrace` depend on `serde` (it is headless domain logic; see its crate charter's
/// "What NOT to implement": DTOs are this boundary's job, not the domain crate's).
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub(crate) enum ProvenanceValueResponse {
    /// A plain boolean.
    Bool {
        /// The value.
        value: bool,
    },
    /// A plain number.
    Number {
        /// The value.
        value: f64,
    },
    /// A plain symbol.
    Symbol {
        /// The value.
        value: String,
    },
    /// A plain string.
    Str {
        /// The value.
        value: String,
    },
    /// A two-element cons cell.
    Pair {
        /// The first element, formatted for display.
        first: String,
        /// The second element, formatted for display.
        second: String,
    },
    /// An opaque callback, named when known.
    Callback {
        /// The callback's name, when the probe could recover one.
        #[serde(skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// A shape this ecosystem's `PropertyValue` types cannot carry.
    Unrepresentable,
}

/// Where a provenance claim can be checked again — mirrors `grobtrace::provenance::EvidenceRef`.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub(crate) enum EvidenceRefResponse {
    /// A static source span.
    Source {
        /// The file, as a path.
        file: String,
        /// Start byte offset.
        start: u32,
        /// End byte offset.
        end: u32,
    },
    /// A trace record.
    Trace {
        /// The record's sequence number.
        sequence: u64,
    },
    /// A grob manifest field.
    Manifest {
        /// Which field.
        field: String,
    },
    /// A `BuiltinDb` record.
    Builtin {
        /// The grob type/property name.
        name: String,
    },
    /// A specific grob's measured geometry.
    Geometry {
        /// Which grob.
        grob: GrobIdResponse,
        /// Which geometric field: `extent`, `absolute-position`, `skyline`, `system`, or
        /// `match-candidates`.
        field: String,
    },
}

/// One `ProvenanceChain` contribution.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ProvenanceContributionResponse {
    /// What kind of source this is: `builtin-default`, `override`, `once`, `tweak`, `revert`,
    /// `context-set`, `grob-created`, or `engraver-assigned`.
    pub(crate) origin: String,
    /// The value it would contribute, when representable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) value: Option<ProvenanceValueResponse>,
    /// Its static source span, when it has one: `file:line` is not resolved here — a caller with
    /// the source text can turn `start`/`end` byte offsets into a line/column itself, exactly the
    /// existing `DiagnosticResponse`'s own convention.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) source_file: Option<String>,
    /// See `source_file`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) source_start: Option<u32>,
    /// See `source_file`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) source_end: Option<u32>,
    /// Trace record sequence numbers confirming or describing this contribution.
    pub(crate) trace_events: Vec<u64>,
    /// Whether it won: `applied`, `superseded`, `reverted`, `expired`, `out-of-scope`,
    /// `wrong-context`, `different-target`, `observed-but-non-causal`, or `unresolved`.
    pub(crate) disposition: String,
    /// Why.
    pub(crate) reason: String,
    /// Every piece of evidence backing `disposition`/`value`.
    pub(crate) evidence: Vec<EvidenceRefResponse>,
}

/// The document `lilyforge grob why` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct WhyResponse {
    /// The grob this chain is about.
    pub(crate) id: GrobIdResponse,
    /// The property path explained.
    pub(crate) property: String,
    /// The final observed value, from the manifest/trace.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) observed: Option<ProvenanceValueResponse>,
    /// Every contribution considered, default first.
    pub(crate) contributions: Vec<ProvenanceContributionResponse>,
    /// Index into `contributions` that won, when exactly one candidate is uniquely supported.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) winner: Option<usize>,
    /// `complete`, `partial`, `unsupported`, or `unavailable`.
    pub(crate) completeness: String,
    /// Present only for `partial`/`unsupported`/`unavailable`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) completeness_detail: Option<String>,
    /// One evidence-bound sentence summarising the winner, or the lack of one.
    pub(crate) summary: String,
}

/// The document `lilyforge grob override` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct OverrideResponse {
    /// The target grob.
    pub(crate) id: GrobIdResponse,
    /// The property path changed.
    pub(crate) property: String,
    /// The selected mechanism: `tweak`, `once-override`, `scoped-override`,
    /// `persistent-override`, or `layout-context`.
    pub(crate) form: String,
    /// Why this form was selected over the alternatives.
    pub(crate) rationale: String,
    /// The unified diff of the proposed edit.
    pub(crate) diff: String,
    /// Grobs this proposal explicitly does not intend to affect.
    pub(crate) protected_non_targets: Vec<GrobIdResponse>,
    /// `not-run`, `passed`, `failed`, `inconclusive`, or `unavailable`.
    pub(crate) verification: String,
}

// -------------------------------------------------------------------------------------------
// `grob collisions|spacing|explain|eval|diff` — the analysis surface built on
// `grobtrace::{collision, spacing, explain, scheme, diff}`.
// -------------------------------------------------------------------------------------------

/// One collision/contact/proximity finding — `lilyforge grob collisions`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct CollisionResponse {
    /// The two participants.
    pub(crate) participants: [GrobIdResponse; 2],
    /// `collision`, `contact`, or `proximity`.
    pub(crate) contact: String,
    /// The typographic classification, e.g. `NoteStem`, `Other { left: .., right: .. }`.
    pub(crate) kind: String,
    /// Signed clearance in staff spaces: negative is penetration depth, positive is clearance.
    pub(crate) penetration: f64,
    /// The sweep-axis sub-interval `penetration` was measured over.
    pub(crate) interval: (f64, f64),
    /// `info`, `low`, `medium`, or `high`.
    pub(crate) severity: String,
    /// Which participant the evidence supports naming responsible, when any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) responsible: Option<GrobIdResponse>,
    /// Every geometric fact this finding rests on.
    pub(crate) evidence: Vec<EvidenceRefResponse>,
    /// `complete`, `partial`, `unsupported`, or `unavailable`.
    pub(crate) completeness: String,
    /// Present only for `partial`/`unsupported`/`unavailable`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) completeness_detail: Option<String>,
}

/// The document `lilyforge grob collisions` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct CollisionsResponse {
    /// How many findings.
    pub(crate) count: usize,
    /// Every finding, deterministically ordered.
    pub(crate) findings: Vec<CollisionResponse>,
}

/// One paper column's horizontal spacing.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ColumnSpacingResponse {
    /// The column.
    pub(crate) column: GrobIdResponse,
    /// `musical` or `non-musical`.
    pub(crate) kind: String,
    /// The measured distance to the next column, when both resolved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) actual_distance: Option<f64>,
    /// Ideal (spring) distance — always absent today; see `grobtrace::spacing::horizontal`'s own
    /// documentation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) ideal_distance: Option<f64>,
    /// How many grobs are attached to this column.
    pub(crate) attached_count: usize,
}

/// The document `lilyforge grob spacing` emits (the `--system`-scoped horizontal half).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct SpacingResponse {
    /// Which system, when scoped.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) system: Option<u32>,
    /// Every column, in moment order.
    pub(crate) columns: Vec<ColumnSpacingResponse>,
    /// `compressed`, `balanced`, `loose`, or `unknown`.
    pub(crate) classification: String,
    /// `complete`, `partial`, `unsupported`, or `unavailable`.
    pub(crate) completeness: String,
    /// Present only for `partial`/`unsupported`/`unavailable`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) completeness_detail: Option<String>,
}

/// One line/page-break candidate.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct BreakCandidateResponse {
    /// The candidate non-musical column.
    pub(crate) column: GrobIdResponse,
    /// The observed permission symbol, when the trace carried one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) permission: Option<String>,
    /// The observed penalty, when the trace carried one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) penalty: Option<f64>,
    /// Whether this column was actually selected, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) selected: Option<bool>,
}

/// The document `lilyforge grob spacing --breaks`/`--pages` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct BreakAnalysisResponse {
    /// `line` or `page`.
    pub(crate) scope: String,
    /// Every candidate, in moment order.
    pub(crate) candidates: Vec<BreakCandidateResponse>,
    /// `complete`, `partial`, `unsupported`, or `unavailable`.
    pub(crate) completeness: String,
    /// Present only for `partial`/`unsupported`/`unavailable`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) completeness_detail: Option<String>,
}

/// One typed claim from the explanation engine.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ClaimResponse {
    /// The stable rule id that produced this claim.
    pub(crate) rule_id: String,
    /// What the claim is about.
    pub(crate) subject: String,
    /// The relationship or fact asserted.
    pub(crate) predicate: String,
    /// What was concluded.
    pub(crate) object: String,
    /// Every piece of evidence backing this claim — never empty.
    pub(crate) evidence: Vec<EvidenceRefResponse>,
}

/// One conditional remedy.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct RemedyResponse {
    /// The condition under which this remedy applies.
    pub(crate) condition: String,
    /// What to do.
    pub(crate) action: String,
    /// `low`, `medium`, or `high`.
    pub(crate) risk: String,
    /// The official documentation URL, when resolved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) documentation: Option<String>,
}

/// The document `lilyforge grob explain` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ExplainResponse {
    /// Every claim, in deterministic order.
    pub(crate) claims: Vec<ClaimResponse>,
    /// Conditional remedies.
    pub(crate) remedies: Vec<RemedyResponse>,
    /// The worst-case completeness across every input consulted.
    pub(crate) completeness: String,
    /// Present only for `partial`/`unsupported`/`unavailable`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) completeness_detail: Option<String>,
    /// The rendered human narrative, one sentence per claim.
    pub(crate) narrative: String,
}

/// The document `lilyforge grob eval` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct EvalResponse {
    /// The evaluated value's debug representation, when evaluation reached a result.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) value: Option<String>,
    /// Standard output.
    pub(crate) stdout: String,
    /// Standard error.
    pub(crate) stderr: String,
    /// How long the dedicated process ran, in milliseconds.
    pub(crate) duration_ms: u128,
    /// `complete`, `partial`, `unsupported`, or `unavailable`.
    pub(crate) completeness: String,
    /// Present only for `partial`/`unsupported`/`unavailable`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) completeness_detail: Option<String>,
}

/// One geometric change between two builds.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct GeometryChangeResponse {
    /// The `before`-build identity, when present there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) before: Option<GrobIdResponse>,
    /// The `after`-build identity, when present there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) after: Option<GrobIdResponse>,
    /// How the pairing was found, when matched.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) tier: Option<String>,
    /// What changed — the change kind's debug representation.
    pub(crate) kind: String,
}

/// The document `lilyforge grob diff` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct DiffResponse {
    /// Every change found.
    pub(crate) changes: Vec<GeometryChangeResponse>,
    /// How many distinct pages had at least one change.
    pub(crate) changed_pages: usize,
    /// Whether every change satisfied the supplied (or default) policy.
    pub(crate) policy_passed: bool,
    /// How many changes violated the policy.
    pub(crate) violations: usize,
    /// `complete`, `partial`, `unsupported`, or `unavailable`.
    pub(crate) completeness: String,
    /// Present only for `partial`/`unsupported`/`unavailable`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) completeness_detail: Option<String>,
}

// ---------------------------------------------------------------------------------------------
// The catalogue, settings and artifact commands' own response documents.
// ---------------------------------------------------------------------------------------------

/// The document `lilyforge toolchain resolve` emits: the whole **Why this LilyPond?** chain.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ToolchainResolveResponse {
    /// What was resolved against.
    pub(crate) requirement: String,
    /// The build target this resolution is for, when one was named.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) target: Option<String>,
    /// The installation a build would use.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) selected: Option<ToolchainSummary>,
    /// Whether that came from automatic discovery rather than from a binding anybody expressed.
    pub(crate) is_fallback: bool,
    /// Whether some layer named a path that is not there. True even when a lower layer then
    /// supplied a usable installation — the case that must never be reported as nothing at all.
    pub(crate) has_unresolved_binding: bool,
    /// Every precedence layer, in descending order, including the ones that said nothing.
    pub(crate) steps: Vec<ToolchainResolveStep>,
}

/// One line of the resolution chain.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ToolchainResolveStep {
    /// The scope's stable name, or absent for the automatic-discovery layer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) scope: Option<String>,
    /// A phrase naming the layer, for a person reading the output.
    pub(crate) describes: String,
    /// The path the layer named, when it named one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) binary: Option<String>,
    /// `not-configured`, `unresolved`, `incompatible`, `selected` or `not-reached`.
    pub(crate) outcome: String,
    /// Why, for the two outcomes that have a reason.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) reason: Option<String>,
}

impl ToolchainResolveResponse {
    /// Project a [`lilytool::resolve::ToolchainResolution`].
    pub(crate) fn of(
        resolution: &lilytool::resolve::ToolchainResolution,
        target: Option<String>,
    ) -> Self {
        Self {
            requirement: resolution.requirement.to_string(),
            target,
            selected: resolution
                .selected
                .as_ref()
                .map(|toolchain| ToolchainSummary::of(toolchain, true)),
            is_fallback: resolution.is_fallback(),
            has_unresolved_binding: resolution.has_unresolved_binding(),
            steps: resolution
                .steps
                .iter()
                .map(|step| {
                    let (outcome, reason) = match &step.outcome {
                        lilytool::resolve::StepOutcome::NotConfigured => ("not-configured", None),
                        lilytool::resolve::StepOutcome::Unresolved { reason } => {
                            ("unresolved", Some(reason.clone()))
                        }
                        lilytool::resolve::StepOutcome::Incompatible { compatibility } => {
                            ("incompatible", Some(describe_compatibility(compatibility)))
                        }
                        lilytool::resolve::StepOutcome::Selected => ("selected", None),
                        lilytool::resolve::StepOutcome::NotReached => ("not-reached", None),
                    };
                    ToolchainResolveStep {
                        scope: step.scope.map(|scope| scope.name().to_owned()),
                        describes: step.scope.map_or_else(
                            || "automatic discovery".to_owned(),
                            |scope| scope.describe().to_owned(),
                        ),
                        binary: step.binary.clone(),
                        outcome: outcome.to_owned(),
                        reason,
                    }
                })
                .collect(),
        }
    }
}

/// A compatibility verdict in words.
fn describe_compatibility(compatibility: &lilytool::resolve::Compatibility) -> String {
    let mut parts = Vec::new();
    match &compatibility.version {
        lilytool::resolve::VersionVerdict::Compatible => {}
        lilytool::resolve::VersionVerdict::Newer { required } => {
            parts.push(format!("newer than the required {required}"));
        }
        lilytool::resolve::VersionVerdict::Older { required, found } => {
            parts.push(format!("{found} is older than the required {required}"));
        }
    }
    if !compatibility.missing_capabilities.is_empty() {
        parts.push(format!(
            "missing -d option(s): {}",
            compatibility.missing_capabilities.join(", ")
        ));
    }
    if parts.is_empty() {
        "compatible".to_owned()
    } else {
        parts.join("; ")
    }
}

/// The document `lilyforge target list` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct TargetListResponse {
    /// The project root these targets belong to.
    pub(crate) root: String,
    /// Every profile this project offers: the built-in ones plus every `[build.profiles.<name>]`.
    pub(crate) profiles: Vec<String>,
    /// The profile preselected when nothing else says.
    pub(crate) default_profile: String,
    /// The default target's id, when the project has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) default_target: Option<String>,
    /// The targets.
    pub(crate) targets: Vec<TargetSummary>,
}

/// One build target, as `target list` reports it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct TargetSummary {
    /// The stable id — the same string the IDE persists and `--target` accepts.
    pub(crate) id: String,
    /// The entry point, relative to the project root.
    pub(crate) entry: String,
    /// The profile.
    pub(crate) profile: String,
    /// The entry point's declared name.
    pub(crate) name: String,
    /// `declared` or `inferred`.
    pub(crate) origin: String,
    /// The output role, when the manifest declares one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) role: Option<String>,
    /// Whether this is the project's default target.
    pub(crate) is_default: bool,
    /// Whether it can be built as it stands.
    pub(crate) available: bool,
    /// Why not, when it cannot.
    pub(crate) unavailable: Vec<String>,
}

impl TargetSummary {
    /// Project a [`lilyproject::target::BuildTarget`].
    pub(crate) fn of(target: &lilyproject::target::BuildTarget) -> Self {
        Self {
            id: target.id.key(),
            entry: target.id.entry().to_string(),
            profile: target.id.profile().to_owned(),
            name: target.name.clone(),
            origin: match target.origin {
                lilyproject::model::EntryPointOrigin::Declared => "declared",
                lilyproject::model::EntryPointOrigin::Inferred => "inferred",
            }
            .to_owned(),
            role: target.role.as_ref().map(ToString::to_string),
            is_default: target.is_default,
            available: target.is_available(),
            unavailable: target.unavailable.iter().map(ToString::to_string).collect(),
        }
    }
}

/// The document `lilyforge catalog search` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct CatalogSearchResponse {
    /// The LilyPond release this answer describes.
    pub(crate) version: String,
    /// Whether that is the release that was asked for.
    pub(crate) exact_version: bool,
    /// How many matched, before `--limit`.
    pub(crate) total: usize,
    /// The matches, ranked.
    pub(crate) entries: Vec<CatalogSummary>,
}

/// One catalogue search result.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct CatalogSummary {
    /// `grob`, `interface`, `context` or `property`.
    pub(crate) kind: String,
    /// Its canonical name.
    pub(crate) name: String,
    /// A one-line summary.
    pub(crate) summary: String,
}

/// The document the four `catalog` detail commands emit.
///
/// One shape for all four, with the fields a given kind does not have simply absent: a script that
/// asks about a grob and one that asks about a context read the same document, and the four
/// separate shapes an enum would produce would make `--json` harder to consume for no gain.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
#[allow(
    clippy::struct_field_names,
    reason = "one shape for all four catalogue kinds; each field is named after the thing it \
              carries, and renaming them to avoid a shared prefix would make the JSON worse."
)]
pub(crate) struct CatalogEntryResponse {
    /// The LilyPond release this answer describes.
    pub(crate) version: String,
    /// Whether that is the release that was asked for.
    pub(crate) exact_version: bool,
    /// Which kind was asked about.
    pub(crate) kind: String,
    /// The name that was asked about.
    pub(crate) name: String,
    /// Whether that release defines it.
    pub(crate) found: bool,
    /// A grob's class.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) class: Option<String>,
    /// A property's type predicate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) type_predicate: Option<String>,
    /// Its documentation, verbatim from the installation.
    pub(crate) description: String,
    /// Interfaces: a grob's own, or the ones that bundle a property.
    pub(crate) interfaces: Vec<String>,
    /// Grobs: the ones that carry a property, or that declare an interface.
    pub(crate) grobs: Vec<String>,
    /// An interface's bundled properties.
    pub(crate) properties: Vec<String>,
    /// A grob's accepted property names, or a context's accepted child contexts.
    pub(crate) accepts: Vec<String>,
    /// A context's aliases.
    pub(crate) aliases: Vec<String>,
    /// A context's default child.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) default_child: Option<String>,
    /// A grob's default property values.
    pub(crate) defaults: Vec<CatalogPropertyDefaultSummary>,
}

/// One default property value on one grob.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct CatalogPropertyDefaultSummary {
    /// The property name.
    pub(crate) name: String,
    /// The default, rendered close to Scheme's own printed form.
    pub(crate) value: String,
    /// Whether it is computed at engrave time rather than being a literal.
    pub(crate) is_callback: bool,
}

/// The document `lilyforge artifact list` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ArtifactListResponse {
    /// The directory that was listed.
    pub(crate) output_dir: String,
    /// How many files it holds, after filtering.
    pub(crate) total: usize,
    /// The files.
    pub(crate) files: Vec<ArtifactFileSummary>,
}

/// One output file.
///
/// Deliberately *not* an artifact record with build provenance: a one-shot CLI process has no
/// build history to attribute a file to. `lilyforge build --json` is where a script gets real
/// provenance. See `crate::cmd::artifact`'s own module documentation.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ArtifactFileSummary {
    /// Its name inside the output directory.
    pub(crate) name: String,
    /// Its extension, e.g. `svg`.
    pub(crate) format: String,
    /// Its size in bytes.
    pub(crate) size: u64,
    /// When it was last modified, where the platform reports one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) modified_unix_ms: Option<u64>,
}

/// The document `lilyforge artifact clean` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct ArtifactCleanResponse {
    /// Whether anything was actually deleted. `false` for a preview.
    pub(crate) applied: bool,
    /// The directory the clean was scoped to.
    pub(crate) output_dir: String,
    /// The files that were (or would be) removed.
    pub(crate) removed: Vec<String>,
    /// Their combined size in bytes.
    pub(crate) bytes: u64,
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code; the allowance is an
    // inner attribute on the `#[cfg(test)]` module and nowhere wider.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use lilytool::Backend;

    use super::*;

    #[test]
    fn an_absent_optional_field_is_omitted_rather_than_null() {
        let response = VersionResponse {
            cli: "0.0.0".to_owned(),
            workspace: "0.0.0".to_owned(),
            lilypond: None,
            lilypond_binary: None,
            build: lilycore::build_info::BuildInfo::current().into(),
        };
        let rendered = serde_json::to_string(&response).unwrap();
        assert!(!rendered.contains("null"), "{rendered}");
        assert!(!rendered.contains("lilypond"), "{rendered}");
        assert!(rendered.contains("\"build\""), "{rendered}");
    }

    #[test]
    fn a_present_optional_field_appears_under_its_kebab_case_name() {
        let response = VersionResponse {
            cli: "0.0.0".to_owned(),
            workspace: "0.0.0".to_owned(),
            lilypond: Some(LilyPondVersion::new(2, 26, 0)),
            lilypond_binary: Some("/usr/bin/lilypond".to_owned()),
            build: lilycore::build_info::BuildInfo::current().into(),
        };
        let value: serde_json::Value =
            serde_json::from_str(&serde_json::to_string(&response).unwrap()).unwrap();
        assert_eq!(value["lilypond"], "2.26.0");
        assert_eq!(value["lilypond-binary"], "/usr/bin/lilypond");
    }

    #[test]
    fn a_version_serialises_as_a_string_a_person_can_read() {
        let rendered = serde_json::to_string(&LilyPondVersion::new(2, 26, 0)).unwrap();
        assert_eq!(rendered, "\"2.26.0\"");
    }

    #[test]
    fn a_backend_serialises_as_its_lilypond_spelling() {
        assert_eq!(serde_json::to_string(&Backend::Svg).unwrap(), "\"svg\"");
        assert_eq!(
            serde_json::to_string(&Backend::Other("quantum".to_owned())).unwrap(),
            "{\"other\":\"quantum\"}"
        );
    }

    #[test]
    fn a_discovery_source_serialises_as_kebab_case() {
        assert_eq!(
            serde_json::to_string(&DiscoverySource::PlatformLocation).unwrap(),
            "\"platform-location\""
        );
    }

    #[test]
    fn a_rejected_list_is_present_even_when_empty() {
        let response = ToolchainListResponse {
            toolchains: Vec::new(),
            rejected: Vec::new(),
            unresolved: Vec::new(),
        };
        let value: serde_json::Value =
            serde_json::from_str(&serde_json::to_string(&response).unwrap()).unwrap();
        assert!(value.get("rejected").is_some(), "{value}");
        assert_eq!(value["rejected"], serde_json::json!([]));
        // The same guarantee for the list that answers "the LilyPond you asked
        // for is not there", which is a different question from "this is not LilyPond".
        assert!(value.get("unresolved").is_some(), "{value}");
        assert_eq!(value["unresolved"], serde_json::json!([]));
    }
}

/// The document `lilyforge docs status` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct DocsStatusResponse {
    /// The release of the LilyPond whose documentation was looked for, when there is one. `null`
    /// when a documentation root was named directly and this machine has no LilyPond.
    pub(crate) toolchain_version: Option<String>,
    /// Every documentation tree found, best first.
    pub(crate) roots: Vec<DocsRootSummary>,
    /// Whether an index was built or restored.
    pub(crate) indexed: bool,
    /// Whether the index came from the cache rather than being built now.
    pub(crate) from_cache: bool,
    /// How many sections it holds.
    pub(crate) entries: usize,
    /// How many distinct index terms the manuals carry.
    pub(crate) terms: usize,
    /// Candidates that were looked at and refused, which is what answers "why did it find
    /// nothing?".
    pub(crate) refused: Vec<DocsRefusalSummary>,
}

/// One documentation tree.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct DocsRootSummary {
    /// `HTML` or `Info`.
    pub(crate) format: String,
    /// Where it is.
    pub(crate) path: String,
    /// The release it states, when it states one.
    pub(crate) version: Option<String>,
    /// That relationship in words.
    pub(crate) version_match: String,
    /// Whether it documents the toolchain's own release. The machine-readable half of
    /// `version-match`, so a script does not have to parse a sentence.
    pub(crate) matches_toolchain: bool,
    /// Which layer found it.
    pub(crate) source: String,
}

/// One refused candidate.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct DocsRefusalSummary {
    /// The path that was probed.
    pub(crate) path: String,
    /// The form it would have been.
    pub(crate) format: String,
    /// The layer that produced it.
    pub(crate) source: String,
    /// What was wrong with it.
    pub(crate) reason: String,
}

/// The document `lilyforge docs search` and `docs show` emit.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct DocsSearchResponse {
    /// The release of the LilyPond whose documentation was searched, when there is one.
    pub(crate) toolchain_version: Option<String>,
    /// The release the documentation itself describes, when it states one.
    pub(crate) documentation_version: Option<String>,
    /// How many matched.
    pub(crate) total: usize,
    /// The matches, ranked.
    pub(crate) hits: Vec<DocsHitSummary>,
}

/// One search result.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct DocsHitSummary {
    /// `lilypond` for the installed LilyPond manuals, `lilyforge` for LilyForge's own, which
    /// decides what `link` is relative to.
    pub(crate) corpus: String,
    /// The manual it is in.
    pub(crate) manual: String,
    /// The section's own heading.
    pub(crate) title: String,
    /// `page.html#anchor`, relative to the manuals directory — or, for `lilyforge`, to LilyForge's
    /// manual.
    pub(crate) link: String,
    /// What matched: an index term, a title or the text.
    pub(crate) matched: String,
    /// The index term that matched, when one did.
    pub(crate) term: Option<String>,
    /// A short excerpt, which is what tells a reader why this section is in the list.
    pub(crate) snippet: String,
}

/// The document `lilyforge snippet list` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct SnippetListResponse {
    /// Number of matching definitions.
    pub(crate) total: usize,
    /// Matching definitions in precedence/file order.
    pub(crate) snippets: Vec<SnippetSummary>,
    /// Invalid scope files recovered during this read.
    pub(crate) recoveries: Vec<SnippetRecoverySummary>,
}

/// One snippet definition in CLI JSON.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct SnippetSummary {
    /// Stable id.
    pub(crate) id: String,
    /// Display title.
    pub(crate) title: String,
    /// Description.
    pub(crate) description: String,
    /// Owning scope.
    pub(crate) scope: String,
    /// Whether this definition wins precedence.
    pub(crate) effective: bool,
    /// Higher scope that shadows it.
    pub(crate) shadowed_by: Option<String>,
    /// Whether insertion is enabled.
    pub(crate) enabled: bool,
    /// Applicable modes.
    pub(crate) modes: Vec<String>,
    /// Tags.
    pub(crate) tags: Vec<String>,
    /// Optional LilyPond version requirement.
    pub(crate) lilypond_version: Option<String>,
    /// Quick Insert groups.
    pub(crate) quick_insert: Vec<String>,
    /// Optional IDE follow-up.
    pub(crate) follow_up: Option<String>,
}

/// One invalid scope file that was preserved and replaced by an empty scope.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct SnippetRecoverySummary {
    /// Scope whose file was invalid.
    pub(crate) scope: String,
    /// Preserved original path.
    pub(crate) preserved: String,
    /// Validation/parser reason.
    pub(crate) reason: String,
}

/// The document `lilyforge snippet render` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct SnippetRenderResponse {
    /// Stable id.
    pub(crate) id: String,
    /// Scope supplying the effective definition.
    pub(crate) scope: String,
    /// Exact rendered insertion text.
    pub(crate) text: String,
    /// Tab stops in navigation order.
    pub(crate) tabstops: Vec<SnippetTabstopSummary>,
}

/// One tab stop in a rendered preview.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct SnippetTabstopSummary {
    /// Index (`0` is final cursor).
    pub(crate) index: u32,
    /// Declared default/first choice.
    pub(crate) default: Option<String>,
    /// Number of occurrences.
    pub(crate) occurrences: usize,
}

/// The document `lilyforge snippet validate` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct SnippetValidateResponse {
    /// File checked.
    pub(crate) path: String,
    /// Whether it parsed and validated.
    pub(crate) valid: bool,
    /// Exact problems; empty when valid.
    pub(crate) problems: Vec<String>,
}

/// The document `lilyforge snippet import` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct SnippetImportResponse {
    /// Target scope.
    pub(crate) scope: String,
    /// Number imported/replaced.
    pub(crate) imported: usize,
    /// Target scope file.
    pub(crate) destination: String,
    /// Preserved invalid original, when target recovery preceded the import.
    pub(crate) recovered_from: Option<String>,
}

/// The document `lilyforge snippet export` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct SnippetExportResponse {
    /// Source scope.
    pub(crate) scope: String,
    /// Number exported.
    pub(crate) exported: usize,
    /// Destination file.
    pub(crate) destination: String,
}

/// The document `lilyforge transform list` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct TransformListResponse {
    /// Every transformation, in `lilyparse::transform::catalog` order. Each entry's own fields
    /// are the catalogue's, camel-cased, exactly as the bridge serves them.
    pub(crate) operations: Vec<lilyparse::transform::catalog::OperationInfo>,
}

/// One file a `lilyforge transform` plan changes.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct TransformChangeSummary {
    /// The file, relative to the current directory when inside it.
    pub(crate) path: String,
    /// Whether the plan creates it.
    pub(crate) created: bool,
    /// How many edits it receives.
    pub(crate) edits: usize,
}

/// The document a planned `lilyforge transform` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct TransformResponse {
    /// The operation id.
    pub(crate) operation: String,
    /// A short title.
    pub(crate) title: String,
    /// One line per fact about what changes.
    pub(crate) summary: Vec<String>,
    /// What the plan relies on.
    pub(crate) assumptions: Vec<String>,
    /// What re-analysis of the edited source found: `state` is `verified`, `failed`,
    /// `inconclusive` or `not-claimed`.
    pub(crate) verification: lilyparse::transform::Verification,
    /// The files changed.
    pub(crate) changes: Vec<TransformChangeSummary>,
    /// A unified diff of every change.
    pub(crate) diff: String,
    /// Whether the files were written (`--write`, and verification did not fail).
    pub(crate) written: bool,
    /// The LilyPond release the plan was read with.
    pub(crate) database: TransformDatabaseSummary,
    /// Present when `--write` found a file changed since it was read; nothing was written.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) write_refusal: Option<String>,
    /// Present when `--write` failed partway; says whether every file was restored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) write_failure: Option<TransformWriteFailureSummary>,
}

/// Which LilyPond release a transformation was read with, and why.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct TransformDatabaseSummary {
    /// The embedded release used.
    pub(crate) version: String,
    /// The release wanted, when one was named.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) requested: Option<String>,
    /// `entry-directive`, `toolchain` or `newest-embedded`.
    pub(crate) source: lilyparse::transform::DatabaseSource,
    /// Whether the release used is the one wanted.
    pub(crate) exact: bool,
    /// The compilation unit's entry file.
    pub(crate) entry: String,
}

/// A `--write` that failed after it began.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct TransformWriteFailureSummary {
    /// The file whose write failed.
    pub(crate) path: String,
    /// The failure.
    pub(crate) message: String,
    /// Whether every file already replaced was restored.
    pub(crate) restored: bool,
    /// Files that could not be restored.
    pub(crate) unrestored: Vec<String>,
}

/// The document a declined `lilyforge transform` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct TransformRefusedResponse {
    /// Always `true`: tells this document from a plan.
    pub(crate) refused: bool,
    /// The LilyPond release the request was read with.
    pub(crate) database: TransformDatabaseSummary,
    /// Why, as a category.
    pub(crate) kind: lilyparse::transform::RefusalKind,
    /// A stable code, `transform.refused.<reason>`.
    pub(crate) code: String,
    /// An English explanation.
    pub(crate) message: String,
    /// The byte range of the construct responsible, when there is one.
    pub(crate) range: Option<[u32; 2]>,
}

// ---------------------------------------------------------------------------------------------
// The authoring tools — `midi inspect` and `playback devices|play`.
// ---------------------------------------------------------------------------------------------

/// The document `lilyforge midi inspect` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct MidiInspectResponse {
    /// The file read.
    pub(crate) path: String,
    /// `single-track` (format 0) or `multi-track` (format 1).
    pub(crate) format: lilyplay::smf::SmfFormat,
    /// Ticks per quarter note.
    pub(crate) ppq: u16,
    /// The duration at the file's own tempo.
    pub(crate) duration_micros: u64,
    /// The last tick of the longest track.
    pub(crate) end_tick: u64,
    /// Channel events kept.
    pub(crate) events: usize,
    /// Meta and system-exclusive events read and not kept.
    pub(crate) skipped_events: usize,
    /// The tracks, in file order.
    pub(crate) tracks: Vec<lilyplay::timeline::TrackInfo>,
    /// Every tempo segment, the implicit initial one included.
    pub(crate) tempo: Vec<MidiTempoChange>,
    /// Every meter segment, the implicit initial 4/4 included.
    pub(crate) meter: Vec<MidiMeterChange>,
}

/// One tempo segment.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct MidiTempoChange {
    /// Where it starts, in ticks.
    pub(crate) tick: u64,
    /// Where it starts, in microseconds.
    pub(crate) micros: u64,
    /// Its tempo.
    pub(crate) micros_per_quarter: u32,
    /// The same, as quarter notes per minute.
    pub(crate) quarter_notes_per_minute: f64,
}

/// One meter segment.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct MidiMeterChange {
    /// Where it starts, in ticks.
    pub(crate) tick: u64,
    /// The bar number it starts, counted as playback displays bars.
    pub(crate) bar: u32,
    /// The numerator.
    pub(crate) numerator: u8,
    /// The denominator.
    pub(crate) denominator: u8,
}

/// The document `lilyforge playback devices` emits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct PlaybackDevicesResponse {
    /// Audio devices and MIDI ports, each listed or with the reason it could not be.
    #[serde(flatten)]
    pub(crate) inventory: lilyplay::output::OutputInventory,
}

/// Why `lilyforge playback play` stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum PlaybackStopReason {
    /// The timeline ended.
    Ended,
    /// `--until` was reached.
    Until,
    /// A signal cancelled the run.
    Cancelled,
    /// The output device was lost.
    DeviceLost,
}

/// The document `lilyforge playback play` emits once playback stops.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct PlaybackRunResponse {
    /// The file played.
    pub(crate) path: String,
    /// The output it played through.
    pub(crate) output: lilyplay::output::ActiveOutput,
    /// Where playback started.
    pub(crate) from_micros: u64,
    /// Where it stopped.
    pub(crate) stopped_at_micros: u64,
    /// Why it stopped.
    pub(crate) reason: PlaybackStopReason,
    /// Audio underruns or late MIDI wake-ups observed.
    pub(crate) late_blocks: u64,
    /// Whether the output's thread finished within its shutdown deadline.
    pub(crate) closed_cleanly: bool,
}
