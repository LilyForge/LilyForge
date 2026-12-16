// SPDX-License-Identifier: MIT OR Apache-2.0

//! The `build` domain: [`BuildRequestDto`], [`BuildOutcomeDto`], [`ArtifactHandleDto`] and
//! [`ToolchainDto`] — the last grouped here rather than invented as a domain of its own, since
//! every build carries a toolchain.
//!
//! Neither `lilybuild` nor `lilytool` derive `JsonSchema` on their own types (`lilyproject`'s own
//! rustdoc records the same limitation for its domain), so every type here is a full, documented
//! mirror with an explicit projection — unlike `diagnostic`/`settings`, which reuse `lilycore`'s
//! own schema-enabled types directly.

use std::collections::BTreeMap;

use lilybuild::artifact::{Artifact, ArtifactKind};
use lilybuild::outcome::{BuildOutcome, BuildStatus, Invocation};
use lilybuild::progress::BuildPhase;
use lilycore::id::FileId;
use lilycore::vfs::VfsPath;
use lilytool::discovery::DiscoverySource;
use lilytool::identify::IdentificationChannel;
use lilytool::{Backend, Capabilities, Companions, OptionInfo, Toolchain};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::dto::diagnostic::DiagnosticDto;
use crate::dto::playback::InterpretationDto;

/// A build request as a frontend states it — never a mirror of `lilybuild::BuildRequest`, which
/// embeds a resolved `Toolchain` and `CompilationUnit` only the backend can produce. Mirrors
/// `lilyforge build`'s own CLI arguments (`apps/lilyforge-cli/src/cmd/build.rs`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct BuildRequestDto {
    /// The project root, absolute.
    pub project_root: String,
    /// Which entry point to build, relative to `project_root`. `None` selects the project's
    /// default entry point.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub entry: Option<String>,
    /// The build profile: `default`, `print`, `preview`, `check`, or a name from
    /// `[build.profiles]`. `None` selects the manifest's default profile.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub profile: Option<String>,
    /// Write artifacts here instead of the manifest's `build.output-dir`.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub output_dir: Option<String>,
}

/// Mirrors [`ArtifactKind`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ArtifactKindDto {
    /// The main output.
    Score,
    /// `-dcrop`'s output.
    Cropped,
    /// `-dpreview`'s output.
    Preview,
    /// One page of a multi-page score. `number` is 1-based, as LilyPond names it.
    Page {
        /// The page number.
        number: u32,
    },
    /// `-dseparate-log-files`'s per-build log file.
    Log,
    /// A MIDI file alongside the visual output.
    Midi,
    /// `groblens`'s grob manifest, written by the probe on an instrumented build.
    Manifest,
    /// `grobtrace`'s filtered trace stream, written by the extended probe on a build that requested
    /// trace collection. This arm keeps this mirror exhaustive; the trace itself is read through
    /// the `trace` domain.
    Trace,
    /// `lilyplay`'s performance trace, the evidence behind score following.
    Performance,
    /// Anything else this build's profile could plausibly produce.
    Other,
}

impl From<&ArtifactKind> for ArtifactKindDto {
    fn from(kind: &ArtifactKind) -> Self {
        match *kind {
            ArtifactKind::Score => Self::Score,
            ArtifactKind::Cropped => Self::Cropped,
            ArtifactKind::Preview => Self::Preview,
            ArtifactKind::Page(number) => Self::Page { number },
            ArtifactKind::Log => Self::Log,
            ArtifactKind::Midi => Self::Midi,
            ArtifactKind::Manifest => Self::Manifest,
            ArtifactKind::Trace => Self::Trace,
            ArtifactKind::Performance => Self::Performance,
            ArtifactKind::Other => Self::Other,
        }
    }
}

/// One artifact a build wrote — a handle, never its content. Binary payloads never cross the
/// envelope inline: the SVG (or any other) payload is fetched separately, so a large score does not
/// block the event bus or bloat the JSON envelope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ArtifactHandleDto {
    /// An opaque, stable token — a BLAKE3 hash of the artifact's absolute path, truncated to 32 hex
    /// digits — never the path itself and never any content. Redeeming it for bytes is
    /// `build/fetch-artifact`'s job (or, over the Tauri transport, the `lilyforge-artifact://`
    /// protocol's), answered outside the coalesced event stream.
    pub id: String,
    /// What kind of artifact it is.
    pub kind: ArtifactKindDto,
    /// Its format, e.g. `svg`.
    pub format: String,
    /// Its size in bytes.
    pub size: u64,
}

impl From<&Artifact> for ArtifactHandleDto {
    fn from(artifact: &Artifact) -> Self {
        let hash = blake3::hash(artifact.path.as_str().as_bytes());
        Self {
            id: hash.to_hex()[..32].to_owned(),
            kind: ArtifactKindDto::from(&artifact.kind),
            format: artifact.format.clone(),
            size: artifact.size,
        }
    }
}

/// Mirrors [`BuildStatus`], collapsing its diagnostic-mutating `derive` (a decision, not a
/// projection) into a plain read of the value already computed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "status", rename_all = "kebab-case")]
pub enum BuildStatusDto {
    /// Exit `0`, no diagnostics.
    Succeeded,
    /// Exit `0`, with diagnostics — still a success (EH-4).
    SucceededWithWarnings,
    /// A non-zero exit, or an error-severity diagnostic.
    Failed,
    /// The build exceeded its timeout and was killed.
    TimedOut,
    /// The build was cancelled.
    Cancelled,
    /// The build did not run at all.
    NotRun {
        /// Why not.
        reason: String,
    },
}

impl From<&BuildStatus> for BuildStatusDto {
    fn from(status: &BuildStatus) -> Self {
        match status {
            BuildStatus::Succeeded => Self::Succeeded,
            BuildStatus::SucceededWithWarnings => Self::SucceededWithWarnings,
            BuildStatus::Failed => Self::Failed,
            BuildStatus::TimedOut => Self::TimedOut,
            BuildStatus::Cancelled => Self::Cancelled,
            BuildStatus::NotRun { reason } => Self::NotRun {
                reason: reason.clone(),
            },
        }
    }
}

/// Mirrors [`BuildPhase`], the vocabulary `lilybuild::progress::ProgressSink` reports and this
/// crate's `request/{id}/progress` events carry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "phase", rename_all = "kebab-case")]
pub enum BuildPhaseDto {
    /// The child has been spawned.
    Starting,
    /// `Parsing...`
    Parsing,
    /// `Interpreting music...`
    Interpreting,
    /// `Preprocessing graphical objects...`
    Preprocessing,
    /// Page layout.
    PageLayout,
    /// `Drawing systems...`
    Drawing,
    /// Converting to a format.
    Converting {
        /// The target format.
        format: String,
    },
    /// The child has exited.
    Finished,
}

impl From<&BuildPhase> for BuildPhaseDto {
    fn from(phase: &BuildPhase) -> Self {
        match phase {
            BuildPhase::Starting => Self::Starting,
            BuildPhase::Parsing => Self::Parsing,
            BuildPhase::Interpreting => Self::Interpreting,
            BuildPhase::Preprocessing => Self::Preprocessing,
            BuildPhase::PageLayout => Self::PageLayout,
            BuildPhase::Drawing => Self::Drawing,
            BuildPhase::Converting { format } => Self::Converting {
                format: format.clone(),
            },
            BuildPhase::Finished => Self::Finished,
        }
    }
}

/// One phase reached, and how long into the build it started.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct BuildPhaseEntryDto {
    /// The phase.
    pub phase: BuildPhaseDto,
    /// Milliseconds after the build started that this phase began.
    pub elapsed_ms: u128,
}

/// The invocation that produced a [`BuildOutcomeDto`], minus its environment (which may carry
/// values a client should not see echoed back at it — the same reasoning
/// `apps/lilyforge-cli`'s own `BuildInvocationSummary` already applies).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct InvocationDto {
    /// The LilyPond binary.
    pub binary: String,
    /// The argument vector, `lilypond` itself excluded.
    pub argv: Vec<String>,
    /// The working directory.
    pub cwd: String,
    /// The locale used for `LC_ALL`/`LANG`.
    pub locale: String,
    /// Whether that locale was confirmed present.
    pub locale_confirmed: bool,
}

impl From<&Invocation> for InvocationDto {
    fn from(invocation: &Invocation) -> Self {
        Self {
            binary: invocation.binary.to_string(),
            argv: invocation.argv.clone(),
            cwd: invocation.cwd.to_string(),
            locale: invocation.locale.clone(),
            locale_confirmed: invocation.locale_confirmed,
        }
    }
}

/// A build's complete, JSON-safe result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct BuildOutcomeDto {
    /// How it ended.
    pub status: BuildStatusDto,
    /// The child's exit code, when it ran to completion.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub exit_code: Option<i32>,
    /// Every diagnostic, sorted by `lilycore::diagnostic::sort` before projection so display order
    /// does not depend on which transport a client used.
    pub diagnostics: Vec<DiagnosticDto>,
    /// Every artifact confirmed to belong to this build.
    pub artifacts: Vec<ArtifactHandleDto>,
    /// Files LilyPond itself named as failed, from its own summary line.
    pub failed_files: Vec<String>,
    /// `false` if the log did not look like English — a sign locale forcing failed.
    pub locale_understood: bool,
    /// The LilyPond version whose output this is.
    pub lilypond_version: String,
    /// Each phase reached, and how long into the build it started.
    pub phases: Vec<BuildPhaseEntryDto>,
    /// How the build was invoked.
    pub invocation: InvocationDto,
    /// The bounded raw log, rendered with its own elision marker
    /// (`lilybuild::outcome::RawLog::render`).
    pub log: String,
}

impl BuildOutcomeDto {
    /// Project a [`BuildOutcome`].
    #[must_use]
    pub fn project(outcome: &BuildOutcome) -> Self {
        let mut diagnostics = outcome.diagnostics.clone();
        lilycore::diagnostic::sort(&mut diagnostics);
        let files: &BTreeMap<FileId, VfsPath> = &outcome.files;

        Self {
            status: BuildStatusDto::from(&outcome.status),
            exit_code: outcome.exit_code,
            diagnostics: diagnostics
                .iter()
                .map(|diagnostic| DiagnosticDto::project(diagnostic, files))
                .collect(),
            artifacts: outcome
                .artifacts
                .iter()
                .map(ArtifactHandleDto::from)
                .collect(),
            failed_files: outcome.meta.failed_files.clone(),
            locale_understood: outcome.meta.locale_understood,
            lilypond_version: outcome.meta.lilypond_version.to_string(),
            phases: outcome
                .phases
                .iter()
                .map(|(phase, elapsed)| BuildPhaseEntryDto {
                    phase: BuildPhaseDto::from(phase),
                    elapsed_ms: elapsed.as_millis(),
                })
                .collect(),
            invocation: InvocationDto::from(&outcome.invocation),
            log: outcome.log.render(),
        }
    }
}

/// Mirrors [`DiscoverySource`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum DiscoverySourceDto {
    /// A path the caller named.
    Explicit,
    /// The override environment variable.
    Environment,
    /// A directory on `PATH`.
    Path,
    /// A platform-conventional location.
    PlatformLocation,
}

impl From<DiscoverySource> for DiscoverySourceDto {
    fn from(source: DiscoverySource) -> Self {
        match source {
            DiscoverySource::Explicit => Self::Explicit,
            DiscoverySource::Environment => Self::Environment,
            DiscoverySource::Path => Self::Path,
            DiscoverySource::PlatformLocation => Self::PlatformLocation,
        }
    }
}

impl DiscoverySourceDto {
    /// A phrase naming this layer, for a report a person reads — mirrors
    /// [`DiscoverySource::describe`].
    #[must_use]
    pub const fn describe(self) -> &'static str {
        match self {
            Self::Explicit => "an explicitly configured path",
            Self::Environment => "the LILYFORGE_LILYPOND environment variable",
            Self::Path => "a directory on PATH",
            Self::PlatformLocation => "a conventional location for this platform",
        }
    }
}

/// Mirrors [`IdentificationChannel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum IdentificationChannelDto {
    /// `(display (ly:version))` and its companions.
    Scheme,
    /// `--version`, parsed.
    VersionOutput,
}

impl From<IdentificationChannel> for IdentificationChannelDto {
    fn from(channel: IdentificationChannel) -> Self {
        match channel {
            IdentificationChannel::Scheme => Self::Scheme,
            IdentificationChannel::VersionOutput => Self::VersionOutput,
        }
    }
}

impl std::fmt::Display for IdentificationChannelDto {
    /// Mirrors [`IdentificationChannel`]'s own `Display`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Scheme => "the Scheme interface",
            Self::VersionOutput => "the --version banner",
        })
    }
}

/// Mirrors [`Backend`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum BackendDto {
    /// PostScript.
    Ps,
    /// SVG — the inspection substrate for the whole ecosystem (ADR-0007).
    Svg,
    /// Cairo.
    Cairo,
    /// A backend this crate does not know about.
    Other(String),
}

impl std::fmt::Display for BackendDto {
    /// Mirrors [`Backend`]'s own `Display`: the name as LilyPond spells it.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ps => f.write_str("ps"),
            Self::Svg => f.write_str("svg"),
            Self::Cairo => f.write_str("cairo"),
            Self::Other(name) => f.write_str(name),
        }
    }
}

impl From<&Backend> for BackendDto {
    fn from(backend: &Backend) -> Self {
        match backend {
            Backend::Ps => Self::Ps,
            Backend::Svg => Self::Svg,
            Backend::Cairo => Self::Cairo,
            Backend::Other(name) => Self::Other(name.clone()),
        }
    }
}

/// One `-d` option and the default it was probed with. Mirrors [`OptionInfo`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct OptionInfoDto {
    /// The option's name.
    pub name: String,
    /// Its default, as the Scheme datum LilyPond printed, verbatim.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub default: Option<String>,
}

impl From<&OptionInfo> for OptionInfoDto {
    fn from(option: &OptionInfo) -> Self {
        Self {
            name: option.name.clone(),
            default: option.default.clone(),
        }
    }
}

/// A probed capability set. Mirrors [`Capabilities`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct CapabilitiesSummaryDto {
    /// Every backend this installation reported.
    pub backends: Vec<BackendDto>,
    /// Every value `--formats` accepts.
    pub formats: Vec<String>,
    /// Every `-d` option, with its default.
    pub options: Vec<OptionInfoDto>,
    /// Options LilyForge depends on that this installation lacks.
    pub missing_required: Vec<String>,
    /// How many entries [`CapabilitiesSummaryDto::options`] has, so a consumer does not have to
    /// count.
    pub option_count: usize,
    /// When the probe ran, in milliseconds since the Unix epoch.
    pub probed_at_unix_ms: u64,
    /// How many seconds ago that was, if the clock allows the subtraction.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub probe_age_seconds: Option<u64>,
}

impl From<&Capabilities> for CapabilitiesSummaryDto {
    fn from(capabilities: &Capabilities) -> Self {
        Self {
            backends: capabilities
                .backends()
                .iter()
                .map(BackendDto::from)
                .collect(),
            formats: capabilities.formats().to_vec(),
            options: capabilities
                .options()
                .iter()
                .map(OptionInfoDto::from)
                .collect(),
            missing_required: capabilities
                .missing_required_options()
                .into_iter()
                .map(str::to_owned)
                .collect(),
            option_count: capabilities.options().len(),
            probed_at_unix_ms: capabilities.probed_at_unix_ms(),
            probe_age_seconds: capabilities.age().map(|age| age.as_secs()),
        }
    }
}

/// The companion programs found beside a LilyPond binary. Mirrors [`Companions`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct CompanionsDto {
    /// `convert-ly`, if present.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub convert_ly: Option<String>,
    /// `musicxml2ly`, if present.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub musicxml2ly: Option<String>,
    /// `abc2ly`, if present.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub abc2ly: Option<String>,
    /// `lilypond-book`, if present.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub lilypond_book: Option<String>,
    /// The ones that were looked for and not found.
    pub missing: Vec<String>,
}

impl From<&Companions> for CompanionsDto {
    fn from(companions: &Companions) -> Self {
        Self {
            convert_ly: companions.convert_ly.as_ref().map(VfsPath::to_string),
            musicxml2ly: companions.musicxml2ly.as_ref().map(VfsPath::to_string),
            abc2ly: companions.abc2ly.as_ref().map(VfsPath::to_string),
            lilypond_book: companions.lilypond_book.as_ref().map(VfsPath::to_string),
            missing: companions
                .missing()
                .into_iter()
                .map(str::to_owned)
                .collect(),
        }
    }
}

/// One LilyPond installation. Mirrors [`Toolchain`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ToolchainDto {
    /// Its version.
    pub version: String,
    /// The binary, absolute.
    pub binary: String,
    /// Its data tree, absolute.
    pub datadir: String,
    /// The Guile it runs on, if it said.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub guile_version: Option<String>,
    /// Which precedence layer found it.
    pub discovered_via: DiscoverySourceDto,
    /// Which channel its facts came from.
    pub identified_via: IdentificationChannelDto,
    /// `datadir/scm`, where `groblens`' probe finds the modules it is written against.
    pub scm_dir: String,
    /// `datadir/ly`.
    pub ly_dir: String,
    /// The companion programs found beside the binary.
    pub companions: CompanionsDto,
    /// What it supports.
    pub capabilities: CapabilitiesSummaryDto,
    /// What the binary looked like when it was last probed.
    ///
    /// `None` for an installation whose capabilities were parsed from captured output rather than
    /// probed from a real binary — the tests and the benchmark — which is exactly when a
    /// fingerprint would be a fiction. Present for every installation a user actually has.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub fingerprint: Option<crate::dto::toolchain::BinaryFingerprintDto>,
    /// When that probe ran, in milliseconds since the Unix epoch — the "last validated" time the
    /// Toolchain Manager shows. Equal to
    /// [`CapabilitiesSummaryDto::probed_at_unix_ms`]; carried here too so that a client rendering
    /// a list of installations does not have to reach into a nested capability summary for the one
    /// fact every row shows.
    pub validated_at_unix_ms: u64,
}

impl From<&Toolchain> for ToolchainDto {
    fn from(toolchain: &Toolchain) -> Self {
        Self {
            version: toolchain.version().to_string(),
            binary: toolchain.binary().to_string(),
            datadir: toolchain.datadir().to_string(),
            guile_version: toolchain.guile_version().map(str::to_owned),
            discovered_via: DiscoverySourceDto::from(toolchain.discovered_via()),
            identified_via: IdentificationChannelDto::from(toolchain.identified_via()),
            scm_dir: toolchain.scm_dir().to_string(),
            ly_dir: toolchain.ly_dir().to_string(),
            companions: CompanionsDto::from(toolchain.companions()),
            capabilities: CapabilitiesSummaryDto::from(toolchain.capabilities()),
            fingerprint: toolchain
                .capabilities()
                .fingerprint()
                .map(crate::dto::toolchain::BinaryFingerprintDto::from),
            validated_at_unix_ms: toolchain.capabilities().probed_at_unix_ms(),
        }
    }
}

/// The result of `build/toolchain`: the installation `apps/lilyforge`'s status bar names as active,
/// or `None` when discovery found nothing to use.
///
/// A dedicated root rather than a bare `Option<ToolchainDto>` at the schema's top level: a JSON
/// Schema (and therefore the generated TypeScript) describes an object's shape far more directly
/// than a nullable non-object, and every other domain root in this crate is a named struct for the
/// same reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ActiveToolchainDto {
    /// The installation [`lilytool::ToolchainRegistry::default`] selected, or `None` if discovery
    /// found none. Never fabricated: an absent toolchain is reported as absent, not guessed at.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub toolchain: Option<ToolchainDto>,
}

/// Mirrors [`lilybuild::scheduler::Priority`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum PriorityDto {
    /// A rebuild the watcher triggered for a file the user is not necessarily looking at.
    WatchTriggered,
    /// The user pressed Build.
    UserInitiated,
}

impl From<lilybuild::scheduler::Priority> for PriorityDto {
    fn from(priority: lilybuild::scheduler::Priority) -> Self {
        match priority {
            lilybuild::scheduler::Priority::WatchTriggered => Self::WatchTriggered,
            lilybuild::scheduler::Priority::UserInitiated => Self::UserInitiated,
        }
    }
}

/// Whether a queue entry has been dispatched yet.
///
/// # Why not [`BuildStatusDto`]
///
/// `BuildStatusDto`'s variants (`Succeeded`, `Failed`, …) all describe a build that has *finished*
/// — `lilybuild::scheduler::Scheduler` has no concept of a completed-but-still-queued state, so
/// reusing it here would force every queue entry to lie about one of those outcomes before the
/// build has even started, and a type that means two things is worse than two types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum BuildQueueStatusDto {
    /// Still debouncing, or waiting for a concurrency slot — nothing has been dispatched yet.
    Queued,
    /// A toolchain process is running (or about to be) for this entry right now.
    Running,
}

/// One target the Build Manager's queue currently knows about — a pure projection of
/// `lilybridge`'s own request-tracking (see `crate::handlers::BuildSessionState`), corroborated by
/// [`lilybuild::scheduler::Scheduler::status`] for whether it is actually in flight.
///
/// Timestamps are milliseconds since the Unix epoch, not a bare `String`, matching this crate's own
/// existing convention (`CapabilitiesSummaryDto::probed_at_unix_ms`) rather than introducing a
/// second timestamp format alongside it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct BuildQueueEntryDto {
    /// A stable id for this queue entry, assigned when it first entered the queue. Reused across
    /// coalesced requests for the same target (`docs/BUILDS.md`'s "ten IDE panels watching one
    /// file share one build"), and what `build/cancel`, `build/{id}/progress` and `build/{id}/log`
    /// correlate against.
    pub id: String,
    /// A human-readable label for what is being built — the entry point's project-relative path
    /// and the profile name, e.g. `score.ly (default)`.
    pub target: String,
    /// The build target's stable identity, as a [`lilyproject::target::BuildTargetId::key`].
    ///
    /// What lets a client scope anything to a target: the Preview stays on the pinned one history
    /// filters by it, and the status bar names it. Distinct from `id`, which identifies this *queue
    /// entry*, and from `target`, which is prose.
    pub target_id: String,
    /// The entry point's declared name — *Violin part*, not `parts/violin.ly`.
    pub entry_name: String,
    /// The profile this build uses.
    pub profile: String,
    /// What kind of output it is, when the manifest declares a role.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub role: Option<String>,
    /// The highest priority any coalesced request for this entry currently carries.
    pub priority: PriorityDto,
    /// Whether this entry has been dispatched yet.
    pub state: BuildQueueStatusDto,
    /// When this entry first entered the queue, in milliseconds since the Unix epoch.
    pub requested_at: u64,
}

/// One past build, kept for the Build Manager's history list.
///
/// # Where this is tracked
///
/// Neither [`lilybuild::scheduler::Scheduler`] nor [`lilybuild::cache::ArtifactStore`] retains a
/// chronological, timed history of completed builds — the scheduler's own `status` only ever
/// remembers the *single most recent* completed dispatch per target
/// (`lilybuild::scheduler::LastDispatch`), and the artifact store is a content-addressed cache, not
/// a log. Rather than add build-tracking state to `lilybuild` that its own scheduler does not need
/// for scheduling, this history is accumulated at the point that already knows both timestamps —
/// `crate::handlers`' own build-request handler, which starts the timer before calling
/// [`lilybuild::scheduler::Scheduler::request`] and stops it when the result comes back — exactly
/// the same "the frontend requests, displays and dispatches; it does not decide" discipline the
/// Build Manager follows, just applied one layer further in (this crate's own bookkeeping of
/// requests it forwarded, not a second build-tracking engine).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct BuildHistoryEntryDto {
    /// The queue entry id this history entry was dispatched from.
    pub id: String,
    /// The build target's stable identity, as a [`lilyproject::target::BuildTargetId::key`] — so
    /// history can be grouped and filtered by target, and so the Preview can find *this target's*
    /// most recent build rather than the most recent build of anything.
    pub target_id: String,
    /// The entry point's declared name.
    pub entry_name: String,
    /// The profile this build used.
    pub profile: String,
    /// What kind of output it is, when the manifest declares a role.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub role: Option<String>,
    /// The LilyPond this build actually used, and whether it was the one anybody asked for.
    ///
    /// A binding that named nothing, made visible: a build that fell through to a lower precedence
    /// layer says so here, so "my pinned installation moved and I did not notice" is answerable
    /// after the fact rather than only before it.
    pub toolchain: BuildToolchainRecordDto,
    /// The build's outcome.
    pub outcome: BuildOutcomeDto,
    /// When the build was requested, in milliseconds since the Unix epoch.
    pub started_at: u64,
    /// How long it took, from request to outcome.
    pub duration_ms: u64,
    /// Which reading of the score this build's MIDI file is, read from the build's own request
    /// rather than from what a caller claims, so a session opened on it cannot record the wrong
    /// mode.
    #[serde(default)]
    pub interpretation: InterpretationDto,
}

/// Which LilyPond one build used, and whether that was anybody's choice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct BuildToolchainRecordDto {
    /// The executable, absolute.
    pub binary: String,
    /// Its version.
    pub version: String,
    /// Whether it came from automatic discovery rather than from a binding anybody expressed.
    pub is_fallback: bool,
    /// Whether some layer named a path that could not be resolved — true even when a lower layer
    /// supplied this installation, which is exactly the case a user has to be told about.
    pub had_unresolved_binding: bool,
}

/// Mirrors [`lilybuild::process::Stream`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum StreamDto {
    /// Standard output.
    Stdout,
    /// Standard error.
    Stderr,
}

impl From<lilybuild::process::Stream> for StreamDto {
    fn from(stream: lilybuild::process::Stream) -> Self {
        match stream {
            lilybuild::process::Stream::Stdout => Self::Stdout,
            lilybuild::process::Stream::Stderr => Self::Stderr,
        }
    }
}

/// Mirrors [`lilybuild::process::LogLine`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct LogLineDto {
    /// Arrival order, across both streams.
    pub seq: u64,
    /// Which stream it came from.
    pub stream: StreamDto,
    /// Its text, without a trailing line terminator.
    pub text: String,
}

impl From<&lilybuild::process::LogLine> for LogLineDto {
    fn from(line: &lilybuild::process::LogLine) -> Self {
        Self {
            seq: line.seq,
            stream: StreamDto::from(line.stream),
            text: line.text.clone(),
        }
    }
}

/// A running build's log so far — mirrors [`lilybuild::outcome::RawLog`]'s own wire shape (its
/// `Serialize` impl), so the Output panel's elision notice is the same one `RawLog::render` would
/// have produced, never a second truncation policy.
///
/// Published as a full snapshot on every new line (`build/{id}/log`), not a delta: the event bus's
/// own adjacent-same-topic coalescing (`crate::bus`) then does the right thing under backpressure
/// — a coalesced-away snapshot is always a strict subset of the one that replaced it, so nothing is
/// lost, only redundant intermediate deliveries are skipped.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct BuildLogDto {
    /// The kept lines, in arrival order.
    pub lines: Vec<LogLineDto>,
    /// How many lines were elided from the middle to stay within `RawLog`'s capacity.
    pub elided: u64,
}

/// Parameters for `build/run`: mirrors `lilyforge build`'s own CLI arguments this session's live
/// project narrows to just the two a running IDE session still needs (ADR-0004's parity) —
/// `project_root` is implicit, since `crate::handlers::ShellState` tracks at most one open project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct BuildRunParamsDto {
    /// Which entry point to build, relative to the project root. `None` selects the project's
    /// default entry point.
    ///
    /// Supplied by the target selector; without it only the default entry point could be built.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub entry: Option<String>,
    /// The [`lilyproject::target::BuildTargetId::key`] this build is for, when the caller has one.
    ///
    /// Purely for *binding resolution*: a target-scoped toolchain binding is looked up under this
    /// key. What is actually built still comes from `entry` and `profile`, which the same target
    /// id decomposes into — carrying the key as well means the caller does not have to explain the
    /// decomposition back to the backend.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub target: Option<String>,
    /// Build this once with this LilyPond, whatever any persistent scope says.
    ///
    /// The IDE equivalent of `lilyforge --lilypond <path> build`. **Persists nothing**: it is the
    /// highest precedence layer for exactly one build, and the next build resolves as if it had
    /// never been passed. A user who wants it to stick uses `toolchain/bind`.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub toolchain: Option<String>,
    /// The build profile: `default`, `print`, `preview`, `check`, or a name from
    /// `[build.profiles]`. `None` selects the manifest's default profile.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub profile: Option<String>,
    /// Confirm building this project even though it is not marked trusted — the same confirmation
    /// `lilyforge build --trust` gives on the command line (`lilybuild::trust`). Without it,
    /// building an untrusted project is refused here exactly as it is refused headlessly, per
    /// ADR-0004.
    #[serde(default)]
    pub trust: bool,
    /// Load `groblens`'s Scheme probe (`groblens::inject::instrumented_request`) so this build
    /// produces a `Manifest` artifact the `grob`/`geometry`/`trace` domains can index — the same
    /// thing `lilyforge build --instrumented` requests on the command line. `false` by default: an
    /// ordinary build pays no probe overhead unless the Grob Inspector actually needs one.
    #[serde(default)]
    pub instrumented: bool,
    /// Load `lilyplay`'s performer so the build also writes a `Performance` trace beside its MIDI
    /// file — the evidence playback's score following needs. A build of a target that a playback
    /// session is proofreading carries it whether or not this is set, so a rebuild during
    /// proofreading stays followable. `false` by default.
    #[serde(default)]
    pub performance_trace: bool,
    /// Which reading of the score this build's MIDI file is (ADR-0013).
    ///
    /// [`InterpretationDto::Interpreted`] loads `lilyplay`'s interpretation, so the MIDI plays
    /// articulation, slurs, ornaments, tremolos, glissandi and fermatas — and **unfolds every
    /// repeat**. What LilyPond *draws* is byte-identical either way. The two modes land in distinct
    /// cache entries, so after the first build of each the switch is a cache hit.
    /// Absent to follow whatever a playback session is already proofreading this target in — so a
    /// save during interpreted proofreading rebuilds in the same mode rather than silently
    /// dropping back to the written one — and [`InterpretationDto::AsWritten`] when nothing is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interpretation: Option<InterpretationDto>,
}

/// `build/run`'s immediate response: the build was accepted into the queue. Its outcome arrives
/// later, over `build/queue-changed` and `build/{id}/progress`/`build/{id}/log` — this method never
/// blocks until the build finishes, so ten IDE panels starting a build at once all get an
/// immediate, identical `id` back if they name the same target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct BuildRunAcceptedDto {
    /// The queue entry id this request was assigned (or joined, if a matching request was already
    /// queued for the same target).
    pub id: String,
}

/// Parameters for `build/cancel`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct BuildCancelParamsDto {
    /// The queue entry id to cancel, from [`BuildQueueEntryDto::id`].
    pub id: String,
}

/// The Build Manager's whole visible state at once: every queued/running entry, and the session's
/// history so far. The `build/queue` request's response, and `build/queue-changed`'s event payload
/// — the same shape either way, so a client that missed an event (or is only just opening the
/// panel) can resync with one request.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct BuildQueueSnapshotDto {
    /// Every entry not yet in history, queued or running, oldest first.
    pub queue: Vec<BuildQueueEntryDto>,
    /// Past builds, most recent first, bounded per `crate::handlers::BUILD_HISTORY_LIMIT`.
    pub history: Vec<BuildHistoryEntryDto>,
}

/// `build/toolchain-list`'s response: every installation discovery found, for the toolchain
/// selector dropdown. A dedicated root rather than a bare array, matching every other domain root
/// in this crate (see [`ActiveToolchainDto`]'s own doc for the same reasoning).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ToolchainListDto {
    /// Every installation `lilytool::ToolchainRegistry::all` currently knows about.
    pub toolchains: Vec<ToolchainDto>,
}

/// Parameters for `build/set-auto-build`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SetAutoBuildParamsDto {
    /// Whether a save should enqueue a preview build at watch priority. Defaults off.
    pub enabled: bool,
}

/// Parameters for `build/fetch-artifact`: redeem an [`ArtifactHandleDto`] for its raw bytes.
///
/// Grouped under the `build` domain rather than a new one, matching this file's own convention (the
/// module doc's "grouped here rather than invented as a domain of its own" reasoning, applied
/// again): an artifact's bytes are build-adjacent data, and `ArtifactHandleDto`'s own doc names
/// this request as the way to redeem one.
///
/// Carries only the handle's opaque `id`, never a path: the whole point of
/// [`ArtifactHandleDto::id`] is that the frontend cannot construct or guess where an artifact
/// lives, only ask the backend — which alone knows the artifact store's directory layout — to
/// resolve it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct FetchArtifactParamsDto {
    /// [`ArtifactHandleDto::id`] of the artifact to fetch.
    pub handle: String,
}

/// `build/fetch-artifact`'s response: one artifact's complete bytes, base64-encoded so they fit
/// inside the JSON envelope every transport (Tauri IPC, stdio, WebSocket) already speaks.
///
/// # Why base64-in-JSON here, when a multi-megabyte SVG should avoid exactly that
///
/// This is the protocol-generic, always-available path — the one every transport can answer and the
/// one a Rust-side test exercises directly: the fallback shape for stdio/WebSocket. For the actual
/// Tauri desktop application, the hot path a real preview page takes is a custom
/// `lilyforge-artifact://` URI-scheme protocol (`apps/lilyforge/src-tauri/src/main.rs`) that serves
/// the same bytes raw, with no encoding and no envelope at all — see `apps/lilyforge/README.md`'s
/// "Preview architecture" section and `docs/BRIDGE-PROTOCOL.md`'s `FetchArtifact` entry for the
/// full reasoning. This DTO exists so that capability is real and testable over every transport,
/// not only the one the desktop app happens to use by default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ArtifactBytesDto {
    /// The artifact's MIME type, inferred from [`ArtifactHandleDto::format`] — `image/svg+xml` for
    /// `svg`, `audio/midi` for `midi`/`mid`, `text/plain` for `log`, `application/octet-stream`
    /// otherwise. A formatting decision (which label describes already-known bytes), not a domain
    /// one (ADR-0004): the format itself came from `lilybuild::artifact::Artifact::format`, which
    /// this DTO does not re-derive, only labels for the browser's benefit.
    pub content_type: String,
    /// The artifact's raw bytes, base64-encoded (RFC 4648 standard alphabet, with padding).
    pub bytes_base64: String,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use lilytool::{
        DiscoverySource as RealDiscoverySource, LilyPondVersion, Toolchain as RealToolchain,
    };

    use super::*;

    #[test]
    fn an_artifact_handle_never_carries_a_path_or_content() {
        let artifact = Artifact {
            path: VfsPath::new("/tmp/score.svg").unwrap(),
            kind: ArtifactKind::Score,
            format: "svg".to_owned(),
            size: 1234,
            modified: None,
            toolchain_fingerprint: fingerprint(),
        };
        let dto = ArtifactHandleDto::from(&artifact);
        let json = serde_json::to_value(&dto).unwrap();
        assert!(json.get("path").is_none());
        assert!(json.get("content").is_none());
        assert_eq!(dto.id.len(), 32);
    }

    #[test]
    fn the_same_path_always_yields_the_same_handle_id() {
        let one = Artifact {
            path: VfsPath::new("/tmp/score.svg").unwrap(),
            kind: ArtifactKind::Score,
            format: "svg".to_owned(),
            size: 1,
            modified: None,
            toolchain_fingerprint: fingerprint(),
        };
        let two = Artifact {
            size: 999,
            ..one.clone()
        };
        assert_eq!(
            ArtifactHandleDto::from(&one).id,
            ArtifactHandleDto::from(&two).id
        );
    }

    #[test]
    fn a_toolchain_projects_without_its_full_capability_detail_lost() {
        let toolchain = RealToolchain::from_parts(
            VfsPath::new("/opt/lily/bin/lilypond").unwrap(),
            LilyPondVersion::new(2, 26, 0),
            VfsPath::new("/opt/lily/share/lilypond").unwrap(),
            Capabilities::from_option_help(
                "Options supported by `ly:set-option':\n  crop (#f)  x\n",
            )
            .unwrap(),
            RealDiscoverySource::Path,
        );
        let dto = ToolchainDto::from(&toolchain);
        assert_eq!(dto.version, "2.26.0");
        assert!(dto.capabilities.options.iter().any(|o| o.name == "crop"));
    }

    #[test]
    fn priority_projects_both_variants() {
        assert_eq!(
            PriorityDto::from(lilybuild::scheduler::Priority::UserInitiated),
            PriorityDto::UserInitiated
        );
        assert_eq!(
            PriorityDto::from(lilybuild::scheduler::Priority::WatchTriggered),
            PriorityDto::WatchTriggered
        );
    }

    #[test]
    fn a_build_log_snapshot_never_carries_more_than_it_was_given() {
        let dto = BuildLogDto {
            lines: vec![LogLineDto {
                seq: 1,
                stream: StreamDto::Stdout,
                text: "Processing score.ly".to_owned(),
            }],
            elided: 0,
        };
        let json = serde_json::to_value(&dto).unwrap();
        assert_eq!(json["lines"].as_array().unwrap().len(), 1);
        assert_eq!(json["elided"], 0);
    }

    #[test]
    fn a_queue_entry_never_reuses_the_completed_build_status_vocabulary() {
        // `BuildQueueStatusDto` is deliberately a separate, two-variant type from
        // `BuildStatusDto` — see its own doc comment. This test only pins the wire form so a
        // future change does not silently widen it back toward `BuildStatusDto`'s shape.
        let json = serde_json::to_value(BuildQueueStatusDto::Queued).unwrap();
        assert_eq!(json, serde_json::json!("queued"));
        let json = serde_json::to_value(BuildQueueStatusDto::Running).unwrap();
        assert_eq!(json, serde_json::json!("running"));
    }

    fn fingerprint() -> lilytool::BinaryFingerprint {
        let filesystem = lilycore::vfs::MemoryFileSystem::new();
        let path = VfsPath::new("/tmp/fake-binary").unwrap();
        filesystem.insert_str(path.clone(), "binary");
        lilytool::BinaryFingerprint::of(&filesystem, &path).unwrap()
    }
}
