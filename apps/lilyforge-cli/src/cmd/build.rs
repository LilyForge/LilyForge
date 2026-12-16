// SPDX-License-Identifier: GPL-3.0-or-later

//! `lilyforge build` — the compiler driver, headlessly.
//!
//! With `--watch`, `--trust`, `--no-cache`, and the `build cache` group. Every ordinary build (no
//! `--no-cache`) goes through [`lilybuild::scheduler::Scheduler`] and its
//! [`lilybuild::cache::ArtifactStore`] rather than a bare [`lilybuild::Builder`] — the same
//! pipeline `--watch` uses, so a plain `lilyforge build` and a rebuild the watcher triggers behave
//! identically with respect to caching and trust.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use anyhow::{Context as _, Result};
use camino::Utf8PathBuf;
use clap::{Args, Subcommand};
use lilybuild::artifact::ArtifactKind;
use lilybuild::cache::{ArtifactStore, CacheQuota};
use lilybuild::cmdline::CommandLine;
use lilybuild::outcome::{BuildOutcome, BuildStatus};
use lilybuild::progress::{BuildPhase, ProgressSink};
use lilybuild::request::{BuildProfile, BuildRequest};
use lilybuild::scheduler::{BuildSinks, Priority, Scheduler, SchedulerOptions};
use lilybuild::trust::{
    self, AlwaysConfirm, Approval, NeverConfirm, TrustConfirmation, TrustLevel,
};
use lilybuild::Builder;
use lilycore::vfs::{CaseSensitivity, OsFileSystem, Vfs, VfsPath};
use lilyproject::model::{OpenOptions, Project};
use lilyproject::trust::TrustStore;
use tokio_stream::StreamExt as _;

use crate::ctx::Context;
use crate::exit::Exit;
use crate::json::{
    BuildArtifact, BuildDiagnostic, BuildInvocationSummary, BuildPhaseSummary, BuildResponse,
    CacheClearResponse, CacheEntrySummary, CacheGcResponse, CacheListResponse,
};
use crate::output::{Output, Style};

/// Arguments for `build`.
// Five independent CLI flags (`dry_run`, `watch`, `trust`, `no_cache`, `instrumented`), not five
// bits of one state machine — `clippy::struct_excessive_bools` is aimed at the latter.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Args)]
pub(crate) struct BuildArgs {
    /// Manage the artifact cache instead of building.
    #[command(subcommand)]
    action: Option<BuildAction>,
    /// The project root, or a single score. Defaults to the current directory.
    #[arg(value_name = "PATH")]
    path: Option<Utf8PathBuf>,
    /// Which entry point to build. Defaults to the project's default entry point.
    #[arg(long, value_name = "ENTRY")]
    entry: Option<Utf8PathBuf>,
    /// The build profile: `default`, `print`, `preview`, `check`, or a name from
    /// `[build.profiles]` in `lilyforge.toml`.
    #[arg(long, value_name = "PROFILE")]
    profile: Option<String>,
    /// Build one target by its id, as `lilyforge target list` prints it — `score.ly::draft`.
    ///
    /// Exactly equivalent to passing that target's `--entry` and `--profile`, and refused alongside
    /// either of them so that two spellings of the same thing cannot disagree. This is what makes
    /// the id the IDE persists and the id a script passes the same string.
    #[arg(long, value_name = "TARGET", conflicts_with_all = ["entry", "profile"])]
    target: Option<String>,
    /// Write artifacts here instead of the manifest's `build.output-dir`.
    #[arg(long, value_name = "DIR")]
    output_dir: Option<Utf8PathBuf>,
    /// Override the output format, e.g. `svg` or `pdf`. Derives the backend from it.
    #[arg(long, value_name = "FORMAT")]
    format: Option<String>,
    /// Kill the build if it runs longer than this many seconds.
    #[arg(long, value_name = "SECS")]
    timeout: Option<u64>,
    /// Print the argument vector, the working directory and the environment, and exit without
    /// spawning anything.
    #[arg(long)]
    dry_run: bool,
    /// Watch the project and rebuild on every relevant change until interrupted. In `--json` mode,
    /// streams one compact JSON document per rebuild (newline-delimited), the one documented
    /// exception to `--json` meaning a single document (`docs/CLI.md` §1).
    #[arg(long)]
    watch: bool,
    /// Confirm building this project even though it is not marked trusted. The only non-interactive
    /// way to answer that confirmation; without it, building an untrusted project is refused, in
    /// `--json` mode too.
    #[arg(long)]
    trust: bool,
    /// Skip the artifact cache: always spawn a fresh LilyPond process.
    #[arg(long)]
    no_cache: bool,
    /// Attach `groblens`'s Scheme probe and write its grob manifest alongside the score's other
    /// artifacts — the manifest path `lilyforge grob inspect|query --manifest` expects. Never
    /// touches the score's own source file (`groblens::inject`'s own guarantee); always skips the
    /// artifact cache, since an instrumented build is a diagnostic operation, not the hot
    /// compile-loop workload the cache exists for. Cannot be combined with `--watch`, per the same
    /// reasoning — `clap` refuses the combination (exit `2`) before this command ever runs.
    #[arg(long, conflicts_with = "watch")]
    instrumented: bool,
    /// Ask LilyPond for an **expressive** MIDI file: one that plays articulation, slurs, ornaments,
    /// tremolos, glissandi and fermatas, rather than the flat reading it writes by default
    /// ([ADR-0013](../adr/0013-expressive-midi.md)).
    ///
    /// The interpretation is LilyPond's own — `ly/articulate.ly` from this installation, plus the
    /// two passes LilyForge writes for the glissando and the fermata, which nothing in LilyPond
    /// performs. What LilyPond **draws** is byte-identical either way: the interpretation is a
    /// second, `\midi`-only score beside the score that prints.
    ///
    /// It **unfolds every repeat**, so the MIDI is longer than the printed score. The score's own
    /// source is never touched, and the two modes occupy distinct cache entries.
    #[arg(long)]
    expressive: bool,
}

/// A `build` subcommand that manages something other than running a build.
#[derive(Debug, Subcommand)]
pub(crate) enum BuildAction {
    /// `lilyforge build cache <action>` — the artifact cache as data.
    #[command(subcommand)]
    Cache(CacheAction),
}

/// `lilyforge build cache <action>`.
#[derive(Debug, Subcommand)]
pub(crate) enum CacheAction {
    /// List the artifact cache's contents.
    List,
    /// Evict entries under a quota.
    Gc {
        /// Evict least-recently-used entries until the store is at or under this many bytes.
        #[arg(long, value_name = "BYTES")]
        max_bytes: Option<u64>,
        /// Evict any entry not accessed within this many seconds.
        #[arg(long, value_name = "SECS")]
        max_age_secs: Option<u64>,
    },
    /// Remove every entry. The only command in this group that asks for confirmation outside
    /// `--json` mode — it is the one that destroys something a later build would otherwise reuse.
    Clear {
        /// Skip the confirmation prompt.
        #[arg(long)]
        yes: bool,
    },
}

/// Run `build`.
///
/// # Errors
///
/// Whatever opening the project, resolving a toolchain, or validating the command line reports.
pub(crate) fn run(context: &mut Context, args: &BuildArgs) -> Result<Exit> {
    if let Some(BuildAction::Cache(action)) = &args.action {
        return run_cache_action(context, action);
    }

    let root = resolve_path(args.path.as_deref())?;
    let mut vfs = Vfs::new(
        Arc::new(OsFileSystem),
        CaseSensitivity::default_for_platform(),
    );

    let datadir = context
        .registry()
        .ok()
        .and_then(|registry| registry.default())
        .map(|toolchain| toolchain.datadir().clone());
    let open_options = OpenOptions {
        scan_content: true,
        datadir,
        ..OpenOptions::default()
    };
    let (project, _diagnostics) = Project::open(&root, &mut vfs, &open_options, &context.token)
        .context("cannot open the project")?;

    let Some(toolchain) = context
        .registry()
        .ok()
        .and_then(|registry| registry.select(&project.toolchain_requirement()).cloned())
    else {
        let message = format!(
            "no LilyPond satisfying `{}` was found",
            project.toolchain_requirement()
        );
        context.output.note(&message);
        context
            .output
            .advice(Exit::NoToolchain, "install LilyPond, or pass --lilypond");
        return Ok(Exit::NoToolchain);
    };

    let (target_entry, target_profile) = decompose_target(&project, args)?;

    let Some(entry_point) = resolve_entry(&project, target_entry.as_deref()) else {
        anyhow::bail!(
            "this project has no entry point to build; pass --entry, or add one to \
             `lilyforge.toml`"
        );
    };
    let Some(unit) = project.compilation_unit(entry_point) else {
        anyhow::bail!("the resolved entry point is not part of this project");
    };

    let mut paths = BTreeMap::new();
    for &file in &unit.files {
        if let Some(project_file) = project.index().by_id(file) {
            paths.insert(file, project_file.path.clone());
        }
    }

    let profile = resolve_profile(
        &project,
        &toolchain,
        target_profile.as_deref(),
        args.format.as_deref(),
    )?;

    let output_dir = match &args.output_dir {
        Some(dir) if dir.is_absolute() => VfsPath::new(dir)?,
        Some(dir) => project.root().join(dir)?,
        None => project.output_dir(),
    };

    let request = BuildRequest {
        unit,
        paths,
        profile,
        toolchain: toolchain.clone(),
        working_dir: project.root().clone(),
        output_dir,
        include_paths: project.include_paths(),
        timeout: args.timeout.map(Duration::from_secs),
        approval: None,
    };

    // The domain capability has a CLI equivalent, so an expressive MIDI can
    // be produced and exported without the IDE. It is an `include-settings` build like any other,
    // which is what makes `lilybuild`'s artifact prediction and its survivability relaxation cover
    // it already — and what puts it in a cache entry of its own, since the cache key hashes the
    // command line's fingerprint.
    let request = if args.expressive {
        attach_interpretation(request).context("writing the expressive interpretation")?
    } else {
        request
    };

    if args.dry_run {
        return Ok(dry_run(context, &request));
    }

    let Some(approval) = gate_trust(context, &project, args.trust)? else {
        return Ok(Exit::UserInput);
    };
    let request = BuildRequest {
        approval: Some(approval),
        ..request
    };

    if args.instrumented {
        return build_instrumented(context, &request, args.expressive);
    }

    if args.watch {
        return run_watch(context, &request, project, toolchain);
    }

    if args.no_cache {
        build_uncached(context, &request)
    } else {
        build_cached(context, request, Priority::UserInitiated)
    }
}

/// `request` with `lilyplay`'s expressive interpretation loaded through `-dinclude-settings`, the
/// interpretation written into the build's own output directory — never beside the user's source.
///
/// When the request already loads a settings file (`groblens`'s probe, which
/// [`build_instrumented`] attaches *after* this), the two are combined into one file that includes
/// each, under a name of its own so the cache keeps the readings apart.
///
/// # Errors
///
/// The output directory cannot be created, or a file in it cannot be written. Unlike the IDE, which
/// degrades to a build without the mode, the command line refuses: a `--expressive` that silently
/// produced a plain MIDI would be a lie about what the artifact is.
fn attach_interpretation(request: BuildRequest) -> Result<BuildRequest> {
    let directory = request.output_dir.as_std_path().to_path_buf();
    std::fs::create_dir_all(&directory)?;
    let interpretation = directory.join(lilyplay::expressive::EXPRESSIVE_FILE_NAME);
    std::fs::write(&interpretation, lilyplay::expressive::EXPRESSIVE_SOURCE)?;

    let settings = match request.profile.option("include-settings") {
        Some(lilybuild::request::DOptionValue::String(existing)) => {
            let combined = directory.join("lilyforge-settings-interpreted.ly");
            std::fs::write(
                &combined,
                lilyplay::expressive::settings_including(&[
                    existing,
                    &interpretation.to_string_lossy(),
                ]),
            )?;
            combined
        }
        _ => interpretation,
    };
    let profile = request.profile.with_option(
        "include-settings",
        lilybuild::request::DOptionValue::String(settings.to_string_lossy().into_owned()),
    );
    Ok(BuildRequest { profile, ..request })
}

/// A build attaching `groblens`'s probe — never cached, and never through the scheduler, for the
/// same reason `--dry-run` and `build_uncached` are not: this is a diagnostic operation asking a
/// specific question about one compile, not the repeated workload the cache and scheduler exist to
/// make cheap.
fn build_instrumented(
    context: &mut Context,
    request: &BuildRequest,
    expressive: bool,
) -> Result<Exit> {
    let registry = groblens::inject::ProbeRegistry::committed();
    let instrumented = groblens::inject::instrumented_request(request.clone(), &registry)
        .context("attaching groblens's probe to this build")?;
    // The probe *replaces* `include-settings`, so an expressive instrumented build combines the two
    // again here rather than relying on what was attached before.
    let instrumented = if expressive {
        attach_interpretation(instrumented).context("writing the expressive interpretation")?
    } else {
        instrumented
    };
    let extra_env = groblens::inject::manifest_environment(&instrumented)
        .map(|(key, value)| vec![(key.to_owned(), value)])
        .unwrap_or_default();

    let progress = Arc::new(StderrProgress {
        output: context.output.clone(),
    });
    let builder = Builder::new()
        .with_progress_sink(progress)
        .with_extra_env(extra_env);
    let token = context.token.clone();

    let handle = tokio::runtime::Handle::current();
    let outcome = match handle.block_on(builder.run(&instrumented, &token)) {
        Ok(outcome) => outcome,
        Err(error) => {
            let entry = instrumented
                .entry_path()
                .map(VfsPath::to_string)
                .unwrap_or_default();
            let error_context = rebuild_request_for_error(&entry, instrumented.profile.name());
            return report_build_error(context, &error_context, error);
        }
    };

    if context.token.is_cancelled() {
        return Ok(Exit::Cancelled);
    }

    let entry = instrumented
        .entry_path()
        .map(VfsPath::to_string)
        .unwrap_or_default();
    let response = to_response(&entry, instrumented.profile.name(), &outcome, false);
    let output = &context.output;
    output.json(&response)?;
    render_human(output, &response);
    if let Some(manifest) = &response.manifest {
        output.field(12, "manifest", manifest);
    } else {
        output.note(
            "instrumented build produced no manifest — see the build's own diagnostics; the \
             score itself still compiled per ADR-0006's survivability guarantee",
        );
    }
    Ok(exit_for(&outcome))
}

/// Resolve the path argument to an absolute [`VfsPath`], as `project.rs` does.
pub(crate) fn resolve_path(path: Option<&camino::Utf8Path>) -> Result<VfsPath> {
    let cwd = std::env::current_dir().context("cannot read the current directory")?;
    let cwd = Utf8PathBuf::from_path_buf(cwd)
        .map_err(|path| anyhow::anyhow!("{} is not valid UTF-8", path.display()))?;

    match path {
        Some(path) if path.is_absolute() => Ok(VfsPath::new(path)?),
        Some(path) => Ok(VfsPath::new(&cwd)?.join(path)?),
        None => Ok(VfsPath::new(&cwd)?),
    }
}

/// The entry point named by `--entry`, or the project's default.
/// The `(entry, profile)` a build request names.
///
/// A `--target` is exactly the pair its id decomposes into; `BuildArgs`' own `conflicts_with_all`
/// guarantees `--entry`/`--profile` were not also given, so this substitutes rather than merges.
/// Passing the id the IDE persists and `lilyforge target list` prints is what makes the two
/// surfaces name the same object.
///
/// # Errors
///
/// If `--target` is not a target id at all.
fn decompose_target(
    project: &Project,
    args: &BuildArgs,
) -> Result<(Option<Utf8PathBuf>, Option<String>)> {
    let Some(target) = &args.target else {
        return Ok((args.entry.clone(), args.profile.clone()));
    };
    let id = lilyproject::target::BuildTargetId::parse_key(project.root().clone(), target)
        .ok_or_else(|| {
            anyhow::anyhow!(
                "`{target}` is not a build target id; run `lilyforge target list` to see this \
                 project's own"
            )
        })?;
    Ok((
        Some(Utf8PathBuf::from(id.entry())),
        Some(id.profile().to_owned()),
    ))
}

fn resolve_entry(
    project: &Project,
    entry: Option<&camino::Utf8Path>,
) -> Option<lilyproject::model::ProjectFileId> {
    match entry {
        Some(relative) => project
            .index()
            .files()
            .find(|file| file.path.as_str().ends_with(relative.as_str()))
            .map(|file| file.id),
        None => project.default_entry_point().map(|entry| entry.file),
    }
}

/// The built-in profile names, checked before a manifest name.
fn builtin_profile(name: &str) -> Option<BuildProfile> {
    match name {
        "default" => Some(BuildProfile::default_svg()),
        "print" => Some(BuildProfile::print()),
        "preview" => Some(BuildProfile::preview()),
        "check" => Some(BuildProfile::check()),
        _ => None,
    }
}

/// Resolve `--profile` (or the manifest's default, or `default`) to a validated
/// [`BuildProfile`], and apply `--format` on top of it.
fn resolve_profile(
    project: &Project,
    toolchain: &lilytool::Toolchain,
    requested: Option<&str>,
    format: Option<&str>,
) -> Result<BuildProfile> {
    let name = requested
        .or_else(|| project.manifest().default_profile())
        .unwrap_or("default");

    let mut profile = if let Some(profile) = builtin_profile(name) {
        profile
    } else if let Some(spec) = project.manifest().profiles().get(name) {
        BuildProfile::from_spec(name, spec, toolchain).map_err(|errors| {
            anyhow::anyhow!(
                "profile `{name}` is invalid: {}",
                errors
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("; ")
            )
        })?
    } else {
        anyhow::bail!(
            "no profile named `{name}`; expected `default`, `print`, `preview`, `check`, or a \
             name from `[build.profiles]`"
        );
    };

    if let Some(format) = format {
        let backend = match format {
            "svg" => lilytool::Backend::Svg,
            "pdf" | "ps" | "eps" | "png" => lilytool::Backend::Ps,
            other => lilytool::Backend::parse(other),
        };
        profile = profile.with_format_override(backend, format.to_owned());
    }

    Ok(profile)
}

fn dry_run(context: &mut Context, request: &BuildRequest) -> Exit {
    let capabilities = request.toolchain.capabilities().clone();
    let cmdline = match CommandLine::build(request, &capabilities) {
        Ok(cmdline) => cmdline,
        Err(errors) => {
            for error in &errors {
                context.output.note(format!("error: {error}"));
            }
            context
                .output
                .advice(Exit::UserInput, "the build profile is invalid");
            return Exit::UserInput;
        }
    };

    let output = &context.output;
    output.heading("Would run:");
    output.line(format!("  {}", cmdline.display()));
    output.blank();
    output.field(12, "cwd", cmdline.working_dir().as_str());
    output.field(12, "locale", cmdline.locale());
    for (key, value) in cmdline.environment() {
        output.field(12, key, value);
    }
    Exit::Success
}

/// Apply the trust policy: `Ok(Some(approval))` to proceed, `Ok(None)` if the build was refused and
/// has already been reported. `--trust` is remembered in the user's data directory, never in the
/// project.
fn gate_trust(
    context: &mut Context,
    project: &Project,
    trust_flag: bool,
) -> Result<Option<Approval>> {
    let store = TrustStore::under(context.dirs.data_dir());
    let level = store.level(project.root());
    let confirmation: &dyn TrustConfirmation = if trust_flag {
        &AlwaysConfirm
    } else {
        &NeverConfirm
    };
    let decision = trust::gate(level, project, confirmation);

    if decision == trust::TrustDecision::Proceed && level == TrustLevel::Untrusted && trust_flag {
        if let Err(error) = store.grant(project.root()) {
            context.output.note(format!(
                "this confirmation could not be remembered: {error}"
            ));
        }
    }

    if decision == trust::TrustDecision::Refused {
        context.output.note(
            "this project is not marked trusted, and LilyPond source can run arbitrary code; \
             pass --trust to build it anyway",
        );
        context.output.advice(
            Exit::UserInput,
            "re-run with --trust once you have reviewed the score",
        );
        let response = BuildResponse {
            status: "not-run".to_owned(),
            exit_code: None,
            cached: false,
            entry: String::new(),
            profile: String::new(),
            lilypond: lilytool::LilyPondVersion::new(0, 0, 0),
            diagnostics: Vec::new(),
            artifacts: Vec::new(),
            failed_files: Vec::new(),
            locale_understood: true,
            phases: Vec::new(),
            invocation: BuildInvocationSummary {
                binary: String::new(),
                argv: Vec::new(),
                cwd: String::new(),
                locale: String::new(),
                locale_confirmed: false,
            },
            manifest: None,
        };
        context.output.json(&response)?;
        return Ok(None);
    }

    // The gate let it through: already trusted, or confirmed with `--trust`.
    Ok(Approval::for_level(TrustLevel::Trusted))
}

/// A build not going through the cache at all: the plain `Builder`.
fn build_uncached(context: &mut Context, request: &BuildRequest) -> Result<Exit> {
    let progress = Arc::new(StderrProgress {
        output: context.output.clone(),
    });
    let builder = Builder::new().with_progress_sink(progress);
    let token = context.token.clone();

    let handle = tokio::runtime::Handle::current();
    let outcome = match handle.block_on(builder.run(request, &token)) {
        Ok(outcome) => outcome,
        Err(error) => {
            let entry = request
                .entry_path()
                .map(VfsPath::to_string)
                .unwrap_or_default();
            let error_context = rebuild_request_for_error(&entry, request.profile.name());
            return report_build_error(context, &error_context, error);
        }
    };

    if context.token.is_cancelled() {
        return Ok(Exit::Cancelled);
    }

    let entry = request
        .entry_path()
        .map(VfsPath::to_string)
        .unwrap_or_default();
    let response = to_response(&entry, request.profile.name(), &outcome, false);
    let output = &context.output;
    output.json(&response)?;
    render_human(output, &response);
    Ok(exit_for(&outcome))
}

/// A build going through the scheduler and its cache — the pipeline `--watch` also uses.
fn build_cached(context: &mut Context, request: BuildRequest, priority: Priority) -> Result<Exit> {
    let store = ArtifactStore::under(context.dirs.cache_dir())?;
    let scheduler = Scheduler::real(store, SchedulerOptions::default());
    let progress = Arc::new(StderrProgress {
        output: context.output.clone(),
    });
    let sinks = BuildSinks {
        progress,
        log: Arc::new(lilybuild::process::NullLogSink),
    };
    let started = SystemTime::now();
    let token = context.token.clone();
    let target = lilybuild::scheduler::BuildTarget::new(
        request.working_dir.clone(),
        request.unit.entry,
        request.profile.name(),
    );
    let entry = request
        .entry_path()
        .map(VfsPath::to_string)
        .unwrap_or_default();
    let profile_name = request.profile.name().to_owned();

    let handle = tokio::runtime::Handle::current();
    let result = handle.block_on(async {
        tokio::select! {
            biased;
            () = token.cancelled() => {
                scheduler.cancel(&target);
                Err(lilybuild::BuildError::Cancelled)
            }
            result = scheduler.request(request, priority, sinks) => result,
        }
    });
    let cached = match result {
        Ok(cached) => cached,
        Err(error) => {
            let request = rebuild_request_for_error(&entry, &profile_name);
            return report_build_error(context, &request, error);
        }
    };

    if context.token.is_cancelled() {
        return Ok(Exit::Cancelled);
    }

    let was_cached = cached.cached_at < started;
    let response = to_response(&entry, &profile_name, &cached.outcome, was_cached);
    let output = &context.output;
    output.json(&response)?;
    render_human(output, &response);
    Ok(exit_for(&cached.outcome))
}

/// A minimal `BuildRequest`-shaped placeholder for [`report_build_error`], which only reads
/// `entry`/`profile` off it — `build_cached` has already moved its real request into the
/// scheduler by the time an error can come back, so there is no real one left to borrow.
fn rebuild_request_for_error(entry: &str, profile: &str) -> ErrorContext {
    ErrorContext {
        entry: entry.to_owned(),
        profile: profile.to_owned(),
    }
}

/// What [`report_build_error`] needs, decoupled from a live [`BuildRequest`].
struct ErrorContext {
    entry: String,
    profile: String,
}

fn report_build_error(
    context: &mut Context,
    request: &ErrorContext,
    error: lilybuild::BuildError,
) -> Result<Exit> {
    match error {
        lilybuild::BuildError::Validation(errors) => {
            for error in &errors {
                context.output.note(format!("error: {error}"));
            }
            context
                .output
                .advice(Exit::UserInput, "the build profile is invalid");
            let response = BuildResponse {
                status: "not-run".to_owned(),
                exit_code: None,
                cached: false,
                entry: request.entry.clone(),
                profile: request.profile.clone(),
                lilypond: lilytool::LilyPondVersion::new(0, 0, 0),
                diagnostics: Vec::new(),
                artifacts: Vec::new(),
                failed_files: Vec::new(),
                locale_understood: true,
                phases: Vec::new(),
                invocation: BuildInvocationSummary {
                    binary: String::new(),
                    argv: Vec::new(),
                    cwd: String::new(),
                    locale: String::new(),
                    locale_confirmed: false,
                },
                manifest: None,
            };
            context.output.json(&response)?;
            Ok(Exit::UserInput)
        }
        lilybuild::BuildError::Cancelled => Ok(Exit::Cancelled),
        error => Err(error.into()),
    }
}

/// Watch the project and stream one response per rebuild until the process is interrupted.
fn run_watch(
    context: &mut Context,
    request: &BuildRequest,
    project: Project,
    toolchain: lilytool::Toolchain,
) -> Result<Exit> {
    let store = ArtifactStore::under(context.dirs.cache_dir())?;
    let scheduler = Arc::new(Scheduler::real(store, SchedulerOptions::default()));
    let project = Arc::new(tokio::sync::Mutex::new(project));
    let mut options = lilybuild::watch::WatchOptions::new(toolchain);
    options.profile = request.profile.clone();
    options.approval = request.approval;
    let profile_name = request.profile.name().to_owned();

    let token = context.token.clone();
    let handle = tokio::runtime::Handle::current();

    context
        .output
        .note("watching for changes; press Ctrl-C to stop");

    let mut exit = Exit::Success;
    handle.block_on(async {
        let mut stream = std::pin::pin!(lilybuild::watch::watch(
            Arc::clone(&project),
            Arc::clone(&scheduler),
            options,
            token.clone(),
        ));
        while let Some((entry_point, result)) = stream.next().await {
            if token.is_cancelled() {
                break;
            }
            let entry = {
                let guard = project.lock().await;
                guard
                    .index()
                    .by_id(entry_point.file)
                    .map_or_else(|| entry_point.name.clone(), |file| file.path.to_string())
            };
            match result {
                Ok(cached) => {
                    let cached_at = cached.cached_at;
                    let response = to_response(
                        &entry,
                        &profile_name,
                        &cached.outcome,
                        cached_at < SystemTime::now(),
                    );
                    let _ = context.output.json_line(&response);
                    render_human(&context.output, &response);
                    exit = exit_for(&cached.outcome);
                }
                Err(lilybuild::BuildError::Cancelled) => {}
                Err(error) => {
                    context.output.note(format!("watch build failed: {error}"));
                }
            }
        }
    });

    Ok(exit)
}

/// `lilyforge build cache <action>`.
fn run_cache_action(context: &mut Context, action: &CacheAction) -> Result<Exit> {
    let store = ArtifactStore::under(context.dirs.cache_dir())?;
    match action {
        CacheAction::List => {
            let stats = store.stats();
            let entries = list_entries(context.dirs.cache_dir());
            let response = CacheListResponse {
                entries,
                total_bytes: stats.total_bytes,
                hits: stats.hits,
                misses: stats.misses,
            };
            context.output.json(&response)?;
            let output = &context.output;
            output.heading("Artifact cache");
            output.field(12, "entries", response.entries.len().to_string());
            output.field(12, "size", format!("{} bytes", response.total_bytes));
            for entry in &response.entries {
                output.line(format!("  {} ({} bytes)", entry.key, entry.size_bytes));
            }
            Ok(Exit::Success)
        }
        CacheAction::Gc {
            max_bytes,
            max_age_secs,
        } => {
            let report = store.gc(&CacheQuota {
                max_bytes: *max_bytes,
                max_age: max_age_secs.map(Duration::from_secs),
            })?;
            let response = CacheGcResponse {
                evicted: report.evicted,
                reclaimed_bytes: report.reclaimed_bytes,
                remaining: report.remaining,
            };
            context.output.json(&response)?;
            context.output.heading(format!(
                "evicted {} entries ({} bytes), {} remain",
                response.evicted, response.reclaimed_bytes, response.remaining
            ));
            Ok(Exit::Success)
        }
        CacheAction::Clear { yes } => {
            if !*yes && !context.output.is_json() {
                context
                    .output
                    .note("this removes every cached build; pass --yes to confirm");
                return Ok(Exit::UserInput);
            }
            let removed = store.clear()?;
            let response = CacheClearResponse { removed };
            context.output.json(&response)?;
            context.output.heading(format!("removed {removed} entries"));
            Ok(Exit::Success)
        }
    }
}

fn list_entries(cache_dir: &VfsPath) -> Vec<CacheEntrySummary> {
    let Ok(artifacts_dir) = cache_dir.join("artifacts") else {
        return Vec::new();
    };
    let Ok(read_dir) = std::fs::read_dir(artifacts_dir.as_std_path()) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for item in read_dir.flatten() {
        let Ok(file_type) = item.file_type() else {
            continue;
        };
        if !file_type.is_dir() {
            continue;
        }
        let Some(name) = item.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if name.starts_with(".tmp.") {
            continue;
        }
        let size_bytes = std::fs::read_dir(item.path())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| entry.metadata().ok())
            .filter(std::fs::Metadata::is_file)
            .map(|metadata| metadata.len())
            .sum();
        let last_access_unix_ms = item
            .metadata()
            .ok()
            .and_then(|metadata| metadata.modified().ok())
            .and_then(|modified| modified.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_millis())
            .unwrap_or_default();
        entries.push(CacheEntrySummary {
            key: name,
            size_bytes,
            last_access_unix_ms,
        });
    }
    entries
}

/// The exit code `docs/CLI.md` documents: `0` clean or warnings-only, `4` the score has errors, `1`
/// anything else this crate can report as a `BuildStatus` without it being a `BuildError`.
fn exit_for(outcome: &BuildOutcome) -> Exit {
    match outcome.status {
        BuildStatus::Succeeded | BuildStatus::SucceededWithWarnings => Exit::Success,
        BuildStatus::Failed => Exit::UserInput,
        BuildStatus::TimedOut | BuildStatus::NotRun { .. } => Exit::Failure,
        BuildStatus::Cancelled => Exit::Cancelled,
    }
}

fn to_response(entry: &str, profile: &str, outcome: &BuildOutcome, cached: bool) -> BuildResponse {
    let status = match outcome.status {
        BuildStatus::Succeeded => "succeeded",
        BuildStatus::SucceededWithWarnings => "succeeded-with-warnings",
        BuildStatus::Failed => "failed",
        BuildStatus::TimedOut => "timed-out",
        BuildStatus::Cancelled => "cancelled",
        BuildStatus::NotRun { .. } => "not-run",
    }
    .to_owned();

    let diagnostics = outcome
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic_response(outcome, diagnostic))
        .collect();

    let artifacts = outcome
        .artifacts
        .iter()
        .map(|artifact| BuildArtifact {
            path: artifact.path.to_string(),
            kind: artifact_kind_name(&artifact.kind).to_owned(),
            page: match artifact.kind {
                ArtifactKind::Page(n) => Some(n),
                _ => None,
            },
            format: artifact.format.clone(),
            size: artifact.size,
        })
        .collect();

    let phases = outcome
        .phases
        .iter()
        .map(|(phase, elapsed)| BuildPhaseSummary {
            phase: phase_name(phase).to_owned(),
            format: match phase {
                BuildPhase::Converting { format } => Some(format.clone()),
                _ => None,
            },
            elapsed_ms: elapsed.as_millis(),
        })
        .collect();

    let manifest = outcome
        .artifacts
        .iter()
        .find(|artifact| artifact.kind == ArtifactKind::Manifest)
        .map(|artifact| artifact.path.to_string());

    BuildResponse {
        status,
        exit_code: outcome.exit_code,
        cached,
        entry: entry.to_owned(),
        profile: profile.to_owned(),
        lilypond: outcome.invocation.binary_version,
        diagnostics,
        artifacts,
        failed_files: outcome.meta.failed_files.clone(),
        locale_understood: outcome.meta.locale_understood,
        phases,
        invocation: BuildInvocationSummary {
            binary: outcome.invocation.binary.to_string(),
            argv: outcome.invocation.argv.clone(),
            cwd: outcome.invocation.cwd.to_string(),
            locale: outcome.invocation.locale.clone(),
            locale_confirmed: outcome.invocation.locale_confirmed,
        },
        manifest,
    }
}

/// Resolve one diagnostic's `FileId` to a path and a 1-based line/column, reading the file fresh —
/// `outcome.files` gives the path, but not a line index, and this crate does not keep one around
/// once parsing is done.
fn diagnostic_response(
    outcome: &BuildOutcome,
    diagnostic: &lilycore::diagnostic::Diagnostic,
) -> BuildDiagnostic {
    let severity = match diagnostic.severity {
        lilycore::diagnostic::Severity::Error => "error",
        lilycore::diagnostic::Severity::Warning => "warning",
        lilycore::diagnostic::Severity::Information => "information",
        lilycore::diagnostic::Severity::Hint => "hint",
    }
    .to_owned();

    let resolved = outcome.files.get(&diagnostic.primary.file);
    let position = resolved.and_then(|path| {
        let bytes = std::fs::read(path.as_std_path()).ok()?;
        let text = lilycore::text::Text::from_bytes(&bytes, path.as_utf8_path()).ok()?;
        let line_col = text.line_index().offset_to_line_col(
            diagnostic.primary.range.start(),
            lilycore::text::PositionEncoding::Utf32,
        )?;
        Some((line_col.line + 1, line_col.col + 1))
    });

    BuildDiagnostic {
        severity,
        code: diagnostic.code.to_string(),
        message: diagnostic.message.clone(),
        file: resolved.map(ToString::to_string),
        line: position.map(|(line, _)| line),
        column: position.map(|(_, col)| col),
    }
}

fn artifact_kind_name(kind: &ArtifactKind) -> &'static str {
    match kind {
        ArtifactKind::Score => "score",
        ArtifactKind::Cropped => "cropped",
        ArtifactKind::Preview => "preview",
        ArtifactKind::Page(_) => "page",
        ArtifactKind::Log => "log",
        ArtifactKind::Midi => "midi",
        ArtifactKind::Manifest => "manifest",
        ArtifactKind::Trace => "trace",
        ArtifactKind::Performance => "performance",
        ArtifactKind::Other => "other",
    }
}

fn phase_name(phase: &BuildPhase) -> &'static str {
    match phase {
        BuildPhase::Starting => "starting",
        BuildPhase::Parsing => "parsing",
        BuildPhase::Interpreting => "interpreting",
        BuildPhase::Preprocessing => "preprocessing",
        BuildPhase::PageLayout => "page-layout",
        BuildPhase::Drawing => "drawing",
        BuildPhase::Converting { .. } => "converting",
        BuildPhase::Finished => "finished",
    }
}

fn render_human(output: &Output, response: &BuildResponse) {
    let (style, label) = match response.status.as_str() {
        "succeeded" => (Style::Green, "succeeded"),
        "succeeded-with-warnings" => (Style::Yellow, "succeeded, with warnings"),
        _ => (Style::Red, response.status.as_str()),
    };
    let label = if response.cached {
        format!("{label} (cached)")
    } else {
        label.to_owned()
    };
    output.heading(output.styled(style, &label));

    let mut by_file: BTreeMap<&str, Vec<&BuildDiagnostic>> = BTreeMap::new();
    for diagnostic in &response.diagnostics {
        by_file
            .entry(diagnostic.file.as_deref().unwrap_or("(no file)"))
            .or_default()
            .push(diagnostic);
    }
    for (file, diagnostics) in by_file {
        output.blank();
        output.heading(file);
        for diagnostic in diagnostics {
            let position = match (diagnostic.line, diagnostic.column) {
                (Some(line), Some(col)) => format!("{line}:{col}: "),
                _ => String::new(),
            };
            output.line(format!(
                "  {position}{}: {}",
                diagnostic.severity, diagnostic.message
            ));
        }
    }

    if !response.artifacts.is_empty() {
        output.blank();
        output.heading("Artifacts");
        for artifact in &response.artifacts {
            output.line(format!("  {} ({})", artifact.path, artifact.kind));
        }
    }

    output.blank();
    output.field(12, "diagnostics", response.diagnostics.len().to_string());
    if let Some(code) = response.exit_code {
        output.field(12, "exit", code.to_string());
    }
}

/// Writes each recognised phase to standard error as it arrives, in human mode.
struct StderrProgress {
    output: Output,
}

impl ProgressSink for StderrProgress {
    fn phase(&self, phase: BuildPhase, _at: std::time::Instant) {
        self.output.note(format!("… {}", phase_name(&phase)));
    }
}
