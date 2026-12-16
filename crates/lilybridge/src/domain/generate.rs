// SPDX-License-Identifier: MIT OR Apache-2.0

//! `project/instrumentation-catalog`, `project/generate-preview`, `project/generate` and
//! `project/generate-validate` — the advanced project wizard's bridge.
//!
//! Thin over [`lilyproject::instrumentation`]: the catalogue, validation, generation and atomic
//! creation are that module's. What lives here is only what needs the shell:
//!
//! - **Preview** is pure and fast, so the wizard asks on every edit and drops answers for an
//!   older revision itself; a destination is checked as well, so an occupied folder is reported
//!   before the person reaches **Create**.
//! - **Validation** writes the generated project to a private staging directory under the cache,
//!   opens it as a project, and builds the default score and the first part with the `check`
//!   profile through the **same scheduler** every build uses. When the wizard's inputs change it
//!   cancels the request, and the cancellation reaches the running LilyPond process.
//! - **Creation** is [`lilyproject::instrumentation::create_project`]: all files or none. The
//!   wizard then opens the new project through `project/open`, whose manifest already declares the
//!   targets, their roles, the default and the LilyPond requirement.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use lilybuild::outcome::BuildStatus;
use lilybuild::scheduler::{BuildSinks, BuildTarget, Priority};
use lilycore::cancel::CancellationToken;
use lilycore::diagnostic::Severity as DiagnosticSeverity;
use lilycore::vfs::{CaseSensitivity, OsFileSystem, Vfs, VfsPath};
use lilyproject::instrumentation::{
    catalog, check_destination, create_project, generate, presets, validate, GenerateOptions,
    GeneratedProject, Severity, CLEFS, ENSEMBLE_SPEC_VERSION, MIDI_INSTRUMENTS,
    OLDEST_SUPPORTED_LILYPOND, PAPER_SIZES, TUNINGS,
};
use lilyproject::model::{OpenOptions, Project};
use serde_json::Value;

use crate::dispatch::{Dispatcher, HandlerResult};
use crate::dto::generate::{
    CatalogInstrumentDto, DestinationProblemDto, GenerateParamsDto, GeneratePreviewDto,
    GenerateResultDto, GenerateValidationDto, InstrumentationCatalogDto, PresetDto,
    ReleaseLanguagesDto, ValidationBuildDto, ValidationStatusDto,
};
use crate::envelope::BridgeError;
use crate::handlers::{
    default_datadir, ensure_toolchain_registry, to_value, validation_request, ShellState,
};

/// How many diagnostic messages a validation build reports.
const MESSAGES_PER_BUILD: usize = 5;

/// Register every project-generation method.
pub fn register_generate_handlers(dispatcher: &mut Dispatcher, state: &Arc<ShellState>) {
    macro_rules! route {
        ($method:literal, $handler:path) => {{
            let state = Arc::clone(state);
            dispatcher.register($method, move |params, token| {
                let state = Arc::clone(&state);
                async move { $handler(state, params, token).await }
            });
        }};
    }

    route!("project/instrumentation-catalog", handle_catalog);
    route!("project/generate-preview", handle_preview);
    route!("project/generate", handle_generate);
    route!("project/generate-validate", handle_validate);
}

fn params(value: Value) -> Result<GenerateParamsDto, BridgeError> {
    serde_json::from_value(value)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))
}

fn destination(into: &str) -> Result<VfsPath, DestinationProblemDto> {
    VfsPath::new(into).map_err(|error| DestinationProblemDto {
        code: "project.create.invalid-destination".to_owned(),
        message: format!("`{into}` is not an absolute folder path: {error}"),
    })
}

fn options(into: Option<&VfsPath>, save_spec: bool) -> GenerateOptions {
    GenerateOptions {
        name_fallback: into
            .and_then(|path| path.file_name().map(str::to_owned))
            .unwrap_or_default(),
        save_spec,
    }
}

fn sorted(
    mut problems: Vec<lilyproject::instrumentation::SpecProblem>,
) -> Vec<lilyproject::instrumentation::SpecProblem> {
    problems.sort_by_key(|problem| problem.severity);
    problems
}

#[allow(clippy::unused_async)]
async fn handle_catalog(
    _state: Arc<ShellState>,
    _params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let languages = lilyparse::builtins::BuiltinDb::embedded_versions()
        .into_iter()
        .filter_map(|version| {
            let db = lilyparse::builtins::BuiltinDb::for_version(version)?;
            let mut languages: Vec<String> = db
                .pitch_languages()
                .into_iter()
                .map(str::to_owned)
                .collect();
            languages.sort();
            Some(ReleaseLanguagesDto {
                release: db.version().to_string(),
                languages,
            })
        })
        .collect();
    to_value(&InstrumentationCatalogDto {
        instruments: catalog()
            .into_iter()
            .map(|entry| CatalogInstrumentDto {
                id: entry.id.to_owned(),
                family: entry.family,
                spec: entry.spec,
            })
            .collect(),
        presets: presets()
            .into_iter()
            .map(|preset| PresetDto {
                id: preset.id.to_owned(),
                name: preset.name.to_owned(),
                description: preset.description.to_owned(),
                spec: preset.spec,
            })
            .collect(),
        clefs: CLEFS.iter().map(|(clef, _)| (*clef).to_owned()).collect(),
        tunings: TUNINGS.iter().map(|tuning| (*tuning).to_owned()).collect(),
        paper_sizes: PAPER_SIZES.iter().map(|size| (*size).to_owned()).collect(),
        midi_instruments: MIDI_INSTRUMENTS
            .iter()
            .map(|name| (*name).to_owned())
            .collect(),
        languages,
        oldest_lilypond: OLDEST_SUPPORTED_LILYPOND.to_owned(),
        spec_version: ENSEMBLE_SPEC_VERSION,
    })
}

/// Pure: generates in memory and inspects the destination; writes nothing.
async fn handle_preview(
    _state: Arc<ShellState>,
    value: Value,
    token: CancellationToken,
) -> HandlerResult {
    let params = params(value)?;
    token.check().map_err(|_| BridgeError::cancelled())?;
    let result = tokio::task::spawn_blocking(move || preview(&params))
        .await
        .map_err(|error| BridgeError::internal(format!("generation panicked: {error}")))?;
    to_value(&result)
}

fn preview(params: &GenerateParamsDto) -> GeneratePreviewDto {
    let into = params.into.as_deref().map(destination);
    let destination_problem = match &into {
        Some(Ok(path)) => check_destination(path)
            .err()
            .map(|error| DestinationProblemDto {
                code: error.code().to_owned(),
                message: error.to_string(),
            }),
        Some(Err(problem)) => Some(problem.clone()),
        None => None,
    };
    let path = into.and_then(Result::ok);
    match generate(&params.spec, &options(path.as_ref(), params.save_spec)) {
        Ok(project) => GeneratePreviewDto {
            problems: project.warnings.clone(),
            project: Some(project),
            destination: destination_problem,
        },
        Err(problems) => GeneratePreviewDto {
            problems: sorted(problems),
            project: None,
            destination: destination_problem,
        },
    }
}

async fn handle_generate(
    _state: Arc<ShellState>,
    value: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params = params(value)?;
    let Some(into) = params.into.clone() else {
        return Err(BridgeError::invalid_request(
            "`into` is required to create a project",
        ));
    };
    let result = tokio::task::spawn_blocking(move || create(&params, &into))
        .await
        .map_err(|error| BridgeError::internal(format!("project creation panicked: {error}")))?;
    to_value(&result)
}

fn create(params: &GenerateParamsDto, into: &str) -> GenerateResultDto {
    let refused = |problems, refusal| GenerateResultDto {
        created: false,
        root: into.to_owned(),
        files: Vec::new(),
        problems,
        refusal,
    };
    let path = match destination(into) {
        Ok(path) => path,
        Err(problem) => return refused(Vec::new(), Some(problem)),
    };
    let project = match generate(&params.spec, &options(Some(&path), params.save_spec)) {
        Ok(project) => project,
        Err(problems) => return refused(sorted(problems), None),
    };
    match create_project(&project, &path) {
        Ok(files) => {
            tracing::info!(
                files = files.len(),
                targets = project.targets.len(),
                "created a generated project"
            );
            GenerateResultDto {
                created: true,
                root: path.to_string(),
                files: files.iter().map(ToString::to_string).collect(),
                problems: project.warnings,
                refusal: None,
            }
        }
        Err(error) => {
            tracing::warn!(code = error.code(), "a generated project was not created");
            refused(
                project.warnings,
                Some(DestinationProblemDto {
                    code: error.code().to_owned(),
                    message: error.to_string(),
                }),
            )
        }
    }
}

static VALIDATION_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A staging directory that removes itself, whatever happens to the request holding it.
struct Staging(std::path::PathBuf);

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn handle_validate(
    state: Arc<ShellState>,
    value: Value,
    token: CancellationToken,
) -> HandlerResult {
    let params = params(value)?;
    let problems = sorted(validate(&params.spec));
    if problems
        .iter()
        .any(|problem| problem.severity == Severity::Error)
    {
        return to_value(&GenerateValidationDto {
            problems,
            toolchain: None,
            builds: Vec::new(),
        });
    }
    let name = params
        .into
        .as_deref()
        .and_then(|into| VfsPath::new(into).ok())
        .and_then(|path| path.file_name().map(str::to_owned))
        .unwrap_or_else(|| "project".to_owned());
    let project = generate(
        &params.spec,
        &GenerateOptions {
            name_fallback: name.clone(),
            save_spec: false,
        },
    )
    .map_err(|problems| BridgeError::internal(format!("{} problems appeared", problems.len())))?;

    ensure_toolchain_registry(&state, token.clone()).await?;

    let (root, _staging) = staging_root(&state, &name)?;
    let opened = {
        let root = root.clone();
        let project = project.clone();
        let staging_token = token.clone();
        let datadir = default_datadir(&state, token.clone()).await;
        tokio::task::spawn_blocking(move || {
            stage_and_open(&project, &root, datadir, &staging_token)
        })
        .await
        .map_err(|error| BridgeError::internal(format!("staging panicked: {error}")))?
        .map_err(|error| {
            if token.is_cancelled() {
                BridgeError::cancelled()
            } else {
                error
            }
        })?
    };

    let (toolchain, builds) = build_representatives(&state, &project, &opened, &token).await?;
    tracing::info!(builds = builds.len(), "validated a generated project");
    to_value(&GenerateValidationDto {
        problems,
        toolchain,
        builds,
    })
}

/// A fresh staging root under the cache for one validation, and the guard that removes it.
fn staging_root(state: &ShellState, name: &str) -> Result<(VfsPath, Staging), BridgeError> {
    let internal = |error: &dyn std::fmt::Display| {
        BridgeError::internal(format!("no staging directory: {error}"))
    };
    let root = state
        .dirs
        .cache_dir
        .join(format!(
            "generate-validation/{}-{}/{name}",
            std::process::id(),
            VALIDATION_COUNTER.fetch_add(1, Ordering::Relaxed)
        ))
        .map_err(|error| internal(&error))?;
    let dir = root
        .parent()
        .ok_or_else(|| internal(&"the staging path has no parent"))?;
    std::fs::create_dir_all(dir.as_std_path()).map_err(|error| internal(&error))?;
    let guard = Staging(dir.as_std_path().to_path_buf());
    Ok((root, guard))
}

/// Build the default score and the first part of `opened` through the shell's scheduler,
/// cancelling the running LilyPond when `token` is.
async fn build_representatives(
    state: &Arc<ShellState>,
    project: &GeneratedProject,
    opened: &Project,
    token: &CancellationToken,
) -> Result<(Option<String>, Vec<ValidationBuildDto>), BridgeError> {
    let bindings = crate::domain::toolchain::bindings_from(state, None, None, None);
    let mut builds = Vec::new();
    let mut toolchain = None;
    for target in representative_targets(project) {
        token.check().map_err(|_| BridgeError::cancelled())?;
        let prepared = {
            let cache = state.cache.lock().await;
            validation_request(opened, cache.toolchains.as_ref(), &target.entry, &bindings)
        };
        let (request, version) = match prepared {
            Ok(prepared) => prepared,
            Err(error) => {
                builds.push(not_completed(target, error.message.clone(), 0));
                continue;
            }
        };
        toolchain.get_or_insert(version);
        let scheduler_target = BuildTarget::new(
            request.working_dir.clone(),
            request.unit.entry,
            request.profile.name(),
        );
        let started = Instant::now();
        let outcome = tokio::select! {
            outcome = state.scheduler.request(request, Priority::UserInitiated, BuildSinks::default()) => outcome,
            () = token.cancelled() => {
                state.scheduler.cancel(&scheduler_target);
                return Err(BridgeError::cancelled());
            }
        };
        let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        builds.push(match outcome {
            Ok(cached) => summarise(target, &cached.outcome, duration_ms),
            Err(error) => not_completed(target, error.to_string(), duration_ms),
        });
    }
    Ok((toolchain, builds))
}

/// **Blocks**: writes the project and scans it.
fn stage_and_open(
    project: &GeneratedProject,
    root: &VfsPath,
    datadir: Option<VfsPath>,
    token: &CancellationToken,
) -> Result<Project, BridgeError> {
    create_project(project, root)
        .map_err(|error| BridgeError::internal(format!("cannot stage the project: {error}")))?;
    let mut vfs = Vfs::new(
        Arc::new(OsFileSystem),
        CaseSensitivity::default_for_platform(),
    );
    let opts = OpenOptions {
        datadir,
        ..OpenOptions::default()
    };
    let (opened, _diagnostics) = Project::open(root, &mut vfs, &opts, token).map_err(|error| {
        BridgeError::internal(format!("cannot open the staged project: {error}"))
    })?;
    Ok(opened)
}

/// The default target and the first part: a score exercises every staff and group, a part the
/// relative includes and the part layout.
fn representative_targets(
    project: &GeneratedProject,
) -> Vec<&lilyproject::instrumentation::GeneratedTarget> {
    let mut targets: Vec<_> = project
        .targets
        .iter()
        .filter(|target| target.default)
        .collect();
    if let Some(part) = project
        .targets
        .iter()
        .find(|target| target.role == "part" && !target.default)
    {
        targets.push(part);
    }
    targets
}

fn not_completed(
    target: &lilyproject::instrumentation::GeneratedTarget,
    detail: String,
    duration_ms: u64,
) -> ValidationBuildDto {
    ValidationBuildDto {
        entry: target.entry.clone(),
        name: target.name.clone(),
        role: target.role.clone(),
        status: ValidationStatusDto::NotCompleted,
        errors: 0,
        warnings: 0,
        messages: Vec::new(),
        detail: Some(detail),
        duration_ms,
    }
}

fn summarise(
    target: &lilyproject::instrumentation::GeneratedTarget,
    outcome: &lilybuild::outcome::BuildOutcome,
    duration_ms: u64,
) -> ValidationBuildDto {
    let count = |severity: DiagnosticSeverity| {
        outcome
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.severity == severity)
            .count()
    };
    let (status, detail) = match &outcome.status {
        BuildStatus::Succeeded => (ValidationStatusDto::Succeeded, None),
        BuildStatus::SucceededWithWarnings => (ValidationStatusDto::SucceededWithWarnings, None),
        BuildStatus::Failed => (ValidationStatusDto::Failed, None),
        other => (
            ValidationStatusDto::NotCompleted,
            Some(format!("{other:?}")),
        ),
    };
    ValidationBuildDto {
        entry: target.entry.clone(),
        name: target.name.clone(),
        role: target.role.clone(),
        status,
        errors: count(DiagnosticSeverity::Error),
        warnings: count(DiagnosticSeverity::Warning),
        messages: outcome
            .diagnostics
            .iter()
            .take(MESSAGES_PER_BUILD)
            .map(|diagnostic| diagnostic.message.clone())
            .collect(),
        detail,
        duration_ms,
    }
}

#[cfg(test)]
mod tests;
