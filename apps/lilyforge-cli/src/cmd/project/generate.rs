// SPDX-License-Identifier: GPL-3.0-or-later

//! `lilyforge project generate` and `lilyforge project instruments` — the headless side of the
//! advanced project wizard (`docs/CLI.md` §4.5).

use anyhow::{Context as _, Result};
use camino::Utf8PathBuf;
use clap::Args;
use lilyproject::instrumentation::{
    catalog, create_project, generate, preset, presets, EnsembleSpec, GenerateOptions,
    GeneratedProject, Severity, SpecProblem, StaffSpec,
};
use serde::Serialize;

use crate::ctx::Context;
use crate::exit::Exit;
use crate::output::Style;

/// Arguments for `project generate`.
// Four independent command-line flags, not bits of one state machine — the case
// `clippy::struct_excessive_bools` does not aim at (the same reasoning as `build`'s arguments).
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Args)]
pub(crate) struct GenerateArgs {
    /// Where to create the project: a folder that does not exist yet, or an empty one. Its name
    /// is the project name unless the specification gives one.
    #[arg(value_name = "PATH", required_unless_present = "emit_spec")]
    path: Option<Utf8PathBuf>,
    /// The instrumentation specification, TOML (`.toml`) or JSON (`.json`).
    #[arg(
        long,
        value_name = "FILE",
        conflicts_with = "preset",
        required_unless_present = "preset"
    )]
    spec: Option<Utf8PathBuf>,
    /// Start from a built-in preset instead: `lilyforge project instruments` lists them.
    #[arg(long, value_name = "ID")]
    preset: Option<String>,
    /// Show what would be written without writing anything.
    #[arg(long)]
    dry_run: bool,
    /// With `--dry-run`, print every file's exact content, not only the tree.
    #[arg(long, requires = "dry_run")]
    print: bool,
    /// Print the specification as TOML and stop — the way to start editing a preset.
    #[arg(long)]
    emit_spec: bool,
    /// Also write the specification into the project as `instrumentation.toml`.
    #[arg(long)]
    save_spec: bool,
}

/// The document `project generate` emits.
#[derive(Debug, Serialize)]
#[serde(rename_all = "kebab-case")]
struct GenerateResponse {
    /// The destination, absolute, when one was given.
    root: Option<String>,
    /// Whether anything was written.
    written: bool,
    /// Every problem the specification has, errors first.
    problems: Vec<SpecProblem>,
    /// The generated project, when the specification has no errors.
    project: Option<GeneratedProject>,
    /// Why the destination refused the project, as a stable code, when it did.
    refusal: Option<String>,
}

pub(crate) fn run(context: &mut Context, args: &GenerateArgs) -> Result<Exit> {
    let spec = match read_spec(context, args)? {
        Ok(spec) => spec,
        Err(exit) => return Ok(exit),
    };

    if args.emit_spec {
        let toml = spec.to_toml()?;
        if context.output.is_json() {
            context.output.json(&spec)?;
        } else {
            print!("{toml}");
        }
        return Ok(Exit::Success);
    }

    let root = match &args.path {
        Some(path) => Some(super::resolve_path(Some(path))?),
        None => None,
    };
    let name_fallback = root
        .as_ref()
        .and_then(|root| root.file_name().map(str::to_owned))
        .unwrap_or_default();
    let options = GenerateOptions {
        name_fallback,
        save_spec: args.save_spec,
    };

    let generated = match generate(&spec, &options) {
        Ok(generated) => generated,
        Err(mut problems) => {
            problems.sort_by_key(|problem| problem.severity);
            render_problems(context, &problems);
            context.output.json(&GenerateResponse {
                root: root.as_ref().map(ToString::to_string),
                written: false,
                problems,
                project: None,
                refusal: None,
            })?;
            context.output.advice(
                Exit::UserInput,
                "the specification has errors; nothing was written",
            );
            return Ok(Exit::UserInput);
        }
    };
    render_problems(context, &generated.warnings);

    let Some(root) = root else {
        anyhow::bail!("a destination PATH is required");
    };
    if args.dry_run {
        render_tree(context, &root.to_string(), &generated, args.print, false);
        context.output.json(&GenerateResponse {
            root: Some(root.to_string()),
            written: false,
            problems: generated.warnings.clone(),
            project: Some(generated),
            refusal: None,
        })?;
        return Ok(Exit::Success);
    }

    match create_project(&generated, &root) {
        Ok(_) => {
            render_tree(context, &root.to_string(), &generated, false, true);
            context.output.json(&GenerateResponse {
                root: Some(root.to_string()),
                written: true,
                problems: generated.warnings.clone(),
                project: Some(generated),
                refusal: None,
            })?;
            Ok(Exit::Success)
        }
        Err(error) => {
            let code = error.code();
            let exit = if code == "project.create.io" {
                Exit::Failure
            } else {
                Exit::UserInput
            };
            context.output.note(error.to_string());
            context.output.json(&GenerateResponse {
                root: Some(root.to_string()),
                written: false,
                problems: generated.warnings.clone(),
                project: None,
                refusal: Some(code.to_owned()),
            })?;
            context.output.advice(exit, "the project was not created");
            Ok(exit)
        }
    }
}

/// The specification `--spec` or `--preset` names, or the exit code for why there is none.
fn read_spec(context: &Context, args: &GenerateArgs) -> Result<Result<EnsembleSpec, Exit>> {
    Ok(Ok(match (&args.spec, &args.preset) {
        (Some(path), _) => {
            let text =
                std::fs::read_to_string(path).with_context(|| format!("cannot read {path}"))?;
            let parsed = if path.extension() == Some("json") {
                EnsembleSpec::from_json(&text)
            } else {
                EnsembleSpec::from_toml(&text)
            };
            match parsed {
                Ok(spec) => spec,
                Err(error) => {
                    context.output.note(format!("{path}: {error}"));
                    context
                        .output
                        .advice(Exit::UserInput, "the specification could not be read");
                    return Ok(Err(Exit::UserInput));
                }
            }
        }
        (None, Some(id)) => {
            let Some(spec) = preset(id) else {
                context.output.note(format!(
                    "no preset named `{id}`; run `lilyforge project instruments` to list them"
                ));
                context.output.advice(Exit::NotFound, "unknown preset");
                return Ok(Err(Exit::NotFound));
            };
            spec
        }
        (None, None) => anyhow::bail!("give --spec FILE or --preset ID"),
    }))
}

fn render_problems(context: &Context, problems: &[SpecProblem]) {
    let output = &context.output;
    for problem in problems {
        let label = match problem.severity {
            Severity::Error => output.styled(Style::Red, "error:"),
            Severity::Warning => output.styled(Style::Yellow, "warning:"),
        };
        output.note(format!(
            "{label} {} — {} [{}]",
            problem.path, problem.message, problem.code
        ));
    }
}

fn render_tree(
    context: &Context,
    root: &str,
    generated: &GeneratedProject,
    contents: bool,
    written: bool,
) {
    let output = &context.output;
    let verb = if written { "Created" } else { "Would create" };
    output.heading(format!("{verb} {root} ({} files)", generated.files.len()));
    for file in &generated.files {
        output.line(format!(
            "  {:<40} {} lines",
            file.path,
            file.contents.lines().count()
        ));
    }
    output.blank();
    output.heading("Targets");
    for target in &generated.targets {
        let default = if target.default { "  (default)" } else { "" };
        output.line(format!(
            "  {:<12} {:<32} {}{default}",
            target.role, target.entry, target.name
        ));
    }
    if contents {
        for file in &generated.files {
            output.blank();
            output.heading(format!("── {} ──", file.path));
            output.line(file.contents.trim_end());
        }
    }
    if written {
        output.blank();
        output.line(format!("Build it with `lilyforge build {root}`."));
    }
}

/// The document `project instruments` emits.
#[derive(Debug, Serialize)]
#[serde(rename_all = "kebab-case")]
struct InstrumentsResponse {
    instruments: Vec<InstrumentSummary>,
    presets: Vec<PresetSummary>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "kebab-case")]
struct InstrumentSummary {
    id: &'static str,
    family: lilyproject::instrumentation::Family,
    spec: lilyproject::instrumentation::InstrumentSpec,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "kebab-case")]
struct PresetSummary {
    id: &'static str,
    name: &'static str,
    description: &'static str,
}

pub(crate) fn instruments(context: &mut Context) -> Result<Exit> {
    let response = InstrumentsResponse {
        instruments: catalog()
            .into_iter()
            .map(|entry| InstrumentSummary {
                id: entry.id,
                family: entry.family,
                spec: entry.spec,
            })
            .collect(),
        presets: presets()
            .into_iter()
            .map(|preset| PresetSummary {
                id: preset.id,
                name: preset.name,
                description: preset.description,
            })
            .collect(),
    };
    let output = &context.output;
    output.json(&response)?;
    output.heading("Instruments");
    for entry in &response.instruments {
        let staff = match &entry.spec.staff {
            StaffSpec::Single { clef } => format!("staff, {clef} clef"),
            StaffSpec::Grand { staves } => format!("{} staves", staves.len()),
            StaffSpec::Percussion { lines } => format!("percussion, {lines} line(s)"),
            StaffSpec::Tablature { tuning, .. } => format!("tablature, {tuning} tuning"),
            StaffSpec::Vocal { clef, .. } => format!("voice, {clef} clef"),
        };
        let transposition = entry
            .spec
            .transposition
            .as_deref()
            .map_or_else(String::new, |pitch| format!(", sounds {pitch}"));
        output.line(format!(
            "  {:<16} {:<22} {staff}{transposition}",
            entry.id, entry.spec.name
        ));
    }
    output.blank();
    output.heading("Presets");
    for preset in &response.presets {
        output.line(format!(
            "  {:<16} {} — {}",
            preset.id, preset.name, preset.description
        ));
    }
    Ok(Exit::Success)
}
