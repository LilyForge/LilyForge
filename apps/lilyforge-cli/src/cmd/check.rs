// SPDX-License-Identifier: GPL-3.0-or-later

//! `lilyforge check` — `lilyparse`'s full static-analysis pipeline, headlessly: parse, semantic
//! analysis, every `crate::diagnostics` conversion — **without** invoking a real LilyPond, which is
//! `lilyforge build`'s job.
//!
//! # Scope: one compilation unit per file
//!
//! Each file is checked against the `crate::index::Index` of the compilation unit it belongs to —
//! the include closure of the first entry point that reaches it, or its own closure when none does —
//! which is the unit `lilyls` analyses it in. A file several entry points include is therefore
//! judged in the first of them only.

use std::collections::BTreeMap;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use camino::Utf8PathBuf;
use clap::Args;
use lilycore::diagnostic::{self, Diagnostic, Severity};
use lilycore::id::FileId;
use lilycore::text::Text;
use lilycore::vfs::{CaseSensitivity, OsFileSystem, Vfs, VfsPath};
use lilyparse::builtins::{BuiltinDb, BuiltinDbVersion};
use lilyparse::diagnostics::analyze_file;
use lilyparse::directives::scan_directives;
use lilyparse::index::Index;
use lilyparse::parser::{parse, parse_with_builtins};
use lilyproject::model::{FileRole, OpenOptions, Project};

use crate::ctx::Context;
use crate::exit::Exit;
use crate::json::{CheckDiagnostic, CheckResponse};
use crate::output::Output;

/// Arguments for `check`.
#[derive(Debug, Args)]
pub(crate) struct CheckArgs {
    /// The project root. Defaults to the current directory.
    #[arg(value_name = "PATH")]
    path: Option<Utf8PathBuf>,
    /// Report only diagnostics at or above this severity: `error`, `warning`, `information`, or
    /// `hint` (the default — everything).
    #[arg(long, value_name = "SEVERITY")]
    filter: Option<String>,
}

/// Run `check`.
///
/// # Errors
///
/// Whatever opening the project reports, or an unrecognised `--filter` value.
pub(crate) fn run(context: &mut Context, args: &CheckArgs) -> Result<Exit> {
    let minimum = args
        .filter
        .as_deref()
        .map(parse_severity)
        .transpose()?
        .unwrap_or(Severity::Hint);

    let root = resolve_path(args.path.as_deref())?;
    let mut vfs = Vfs::new(
        Arc::new(OsFileSystem),
        CaseSensitivity::default_for_platform(),
    );
    let open_options = OpenOptions {
        scan_content: true,
        ..OpenOptions::default()
    };
    let (project, mut diagnostics) = Project::open(&root, &mut vfs, &open_options, &context.token)
        .context("cannot open the project")?;

    let Some(newest) = newest_embedded_version() else {
        anyhow::bail!("no builtin database is embedded in this build of lilyforge");
    };
    let mut sources = BTreeMap::new();
    for file in project.index().files() {
        if !matches!(
            file.role,
            FileRole::Score | FileRole::Included | FileRole::Standalone
        ) {
            continue;
        }
        let Ok(bytes) = std::fs::read(file.path.as_std_path()) else {
            continue; // reported already, as part of the scan diagnostics above.
        };
        let Ok(source) = String::from_utf8(bytes) else {
            continue;
        };
        let Ok(text) = Text::from_str(&source) else {
            continue;
        };

        let file_id = vfs.file_id(&file.path);
        let version = scan_directives(&parse(&text))
            .version
            .and_then(|directive| parse_dotted_version(directive.version.as_str()))
            .unwrap_or(newest);
        let Some(db) = BuiltinDb::for_version(version).or_else(|| BuiltinDb::for_version(newest))
        else {
            continue; // unreachable in practice; skip rather than panic if it ever were.
        };
        // The index needs the builtins' arities: without them a markup command parses as a bare
        // word, which is how a reference to an undefined identifier looks.
        let parsed = parse_with_builtins(&text, Some(db));
        sources.insert(file.id.as_raw(), (file_id, text, db, parsed));
    }

    let entry_units: Vec<_> = project
        .entry_points()
        .iter()
        .filter_map(|entry| project.compilation_unit(entry.file))
        .collect();
    let mut indexes = BTreeMap::new();
    for file in project.index().files() {
        let Some((file_id, text, db, _)) = sources.get(&file.id.as_raw()) else {
            continue;
        };

        let Some(unit) = entry_units
            .iter()
            .find(|unit| unit.files.contains(&file.id))
            .cloned()
            .or_else(|| project.compilation_unit(file.id))
        else {
            continue; // unreachable: the file is one the project listed.
        };
        let index = indexes.entry(unit.entry.as_raw()).or_insert_with(|| {
            let roots: Vec<_> = unit
                .files
                .iter()
                .filter_map(|id| sources.get(&id.as_raw()))
                .map(|(id, _, _, parsed)| (*id, parsed.syntax()))
                .collect();
            Index::build(&roots)
        });
        diagnostics.extend(analyze_file(text, *file_id, db, db.version(), index));
    }

    diagnostic::sort(&mut diagnostics);
    diagnostic::dedup(&mut diagnostics);
    diagnostics.retain(|d| d.severity <= minimum);

    let response = to_response(&project, &vfs, &diagnostics);
    let output = &context.output;
    output.json(&response)?;
    render_human(output, &response);

    let has_errors = diagnostics.iter().any(|d| d.severity == Severity::Error);
    Ok(if has_errors {
        Exit::UserInput
    } else {
        Exit::Success
    })
}

fn resolve_path(path: Option<&camino::Utf8Path>) -> Result<VfsPath> {
    let cwd = std::env::current_dir().context("cannot read the current directory")?;
    let cwd = Utf8PathBuf::from_path_buf(cwd)
        .map_err(|path| anyhow::anyhow!("{} is not valid UTF-8", path.display()))?;

    match path {
        Some(path) if path.is_absolute() => Ok(VfsPath::new(path)?),
        Some(path) => Ok(VfsPath::new(&cwd)?.join(path)?),
        None => Ok(VfsPath::new(&cwd)?),
    }
}

fn parse_severity(name: &str) -> Result<Severity> {
    match name.to_ascii_lowercase().as_str() {
        "error" => Ok(Severity::Error),
        "warning" => Ok(Severity::Warning),
        "information" => Ok(Severity::Information),
        "hint" => Ok(Severity::Hint),
        other => anyhow::bail!(
            "`{other}` is not a severity; expected one of: error, warning, information, hint"
        ),
    }
}

/// The newest LilyPond version this build's embedded `BuiltinDb` knows about — `2.26.0` and
/// `2.24.4` are the only two embedded (`crates/lilyparse/data/`), so this is the larger of them,
/// found without hard-coding either.
fn newest_embedded_version() -> Option<BuiltinDbVersion> {
    BuiltinDb::for_version(BuiltinDbVersion::new(u16::MAX, u16::MAX, u16::MAX))
        .map(BuiltinDb::version)
}

/// A minimal `major.minor[.patch]` parse, matching
/// `lilyparse::diagnostics::convert`'s own private one — kept separate rather than shared because
/// this crate has its own version type (`lilytool::LilyPondVersion`) and this one exists only to
/// pick a `BuiltinDb`, not to validate a manifest requirement.
fn parse_dotted_version(text: &str) -> Option<BuiltinDbVersion> {
    let mut parts = text.split('.');
    let major = parts.next()?.trim().parse().ok()?;
    let minor = parts.next()?.trim().parse().ok()?;
    let patch = match parts.next() {
        Some(patch) => patch.trim().parse().ok()?,
        None => 0,
    };
    Some(BuiltinDbVersion::new(major, minor, patch))
}

fn to_response(project: &Project, vfs: &Vfs, diagnostics: &[Diagnostic]) -> CheckResponse {
    let path_of =
        |file: FileId| -> String { vfs.path(file).map(ToString::to_string).unwrap_or_default() };
    CheckResponse {
        root: project.root().to_string(),
        diagnostics: diagnostics
            .iter()
            .map(|d| CheckDiagnostic {
                severity: severity_name(d.severity).to_owned(),
                code: d.code.to_string(),
                message: d.message.clone(),
                file: path_of(d.primary.file),
                start: d.primary.range.start().to_u32(),
                end: d.primary.range.end().to_u32(),
            })
            .collect(),
        error_count: diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .count(),
    }
}

const fn severity_name(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Information => "information",
        Severity::Hint => "hint",
    }
}

fn render_human(output: &Output, response: &CheckResponse) {
    if response.diagnostics.is_empty() {
        output.heading("No diagnostics.");
        return;
    }

    let mut by_file: BTreeMap<&str, Vec<&CheckDiagnostic>> = BTreeMap::new();
    for diagnostic in &response.diagnostics {
        by_file
            .entry(&diagnostic.file)
            .or_default()
            .push(diagnostic);
    }
    for (file, diagnostics) in by_file {
        output.heading(file);
        for diagnostic in diagnostics {
            output.line(format!(
                "  {}:{} {} [{}] {}",
                diagnostic.start,
                diagnostic.end,
                diagnostic.severity,
                diagnostic.code,
                diagnostic.message
            ));
        }
        output.blank();
    }
    output.field(14, "diagnostics", response.diagnostics.len().to_string());
    output.field(14, "errors", response.error_count.to_string());
}
