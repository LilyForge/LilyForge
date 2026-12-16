// SPDX-License-Identifier: GPL-3.0-or-later

//! `lilyforge transform` — headless parity with the IDE: every semantic source transformation the
//! IDE offers, planned, verified and printed as a diff, and written only when asked.
//!
//! A plan is a dry run by default. `--write` applies it — and refuses to, with exit `11`, when the
//! re-analysis of the edited source contradicts what the transformation claims. A transformation
//! that declines (an unsupported selection, ambiguous semantics, a bad parameter) exits `10` and
//! says why.

use std::sync::Arc;

use anyhow::{Context as _, Result};
use camino::{Utf8Path, Utf8PathBuf};
use clap::{Args, Subcommand, ValueEnum};
use lilycore::fileset::{
    commit_file_set, Expectation, FileChange, FileGuard, FileSetError, Rollback,
};
use lilycore::span::{TextRange, TextSize};
use lilycore::text::{LineCol, PositionEncoding, Text};
use lilycore::vfs::{CaseSensitivity, OsFileSystem, Vfs, VfsPath};
use lilyparse::builtins::BuiltinDbVersion;
use lilyparse::music::transpose::SpellingPolicy;
use lilyparse::transform::{
    catalog, collect_unit, declared_version, newest_embedded, plan, resolve_include_path,
    select_database, DatabaseSelection, Operation, Refusal, Scaffold, TransformInput,
    TransformPlan, TupletForm, UnitSource, Verification,
};
use lilyproject::model::{OpenOptions, Project};

use crate::ctx::Context;
use crate::exit::Exit;
use crate::json::{
    TransformChangeSummary, TransformDatabaseSummary, TransformListResponse,
    TransformRefusedResponse, TransformResponse, TransformWriteFailureSummary,
};

/// The `transform` group.
#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// List every transformation and the parameters it takes.
    List,
    /// Transpose the selection from one pitch to another, as `\transpose` would.
    Transpose(TransposeArgs),
    /// Transpose the selection by a named interval (`M3`, `-m2`, `P8`).
    TransposeInterval(IntervalArgs),
    /// Remove the `\relative` or `\fixed` at the cursor, writing absolute octave marks.
    ToAbsolute(TargetArgs),
    /// Wrap the absolute music at the cursor or in the selection in `\relative`.
    ToRelative(ToRelativeArgs),
    /// Rewrite the document's note names in another language.
    ChangeLanguage(LanguageArgs),
    /// Respell the selected pitches without changing how they sound.
    Respell(RespellArgs),
    /// Multiply the selection's durations by a factor.
    ScaleDurations(FactorArgs),
    /// Write every duration the selection leaves out.
    MakeDurationsExplicit(TargetArgs),
    /// Remove every duration in the selection that repeats the one before it.
    RemoveRedundantDurations(TargetArgs),
    /// Wrap the selection in `\tuplet` or `\times`.
    WrapTuplet(TupletArgs),
    /// Remove the tuplet at the cursor.
    UnwrapTuplet(TargetArgs),
    /// Join tied notes of one pitch into dotted notes.
    JoinTiedNotes(TargetArgs),
    /// Split dotted notes into tied notes.
    SplitDottedNotes(TargetArgs),
    /// Extract the selection into a new variable.
    ExtractVariable(NameArgs),
    /// Replace the `\variable` at the cursor with its value.
    InlineVariable(InlineArgs),
    /// Move the definition at the cursor into an included file.
    MoveDefinition(MoveArgs),
    /// Wrap the selection in a scaffold.
    Wrap(WrapArgs),
}

/// Where to transform, and whether to write.
#[derive(Debug, Args)]
pub(crate) struct TargetArgs {
    /// The file to transform.
    #[arg(value_name = "PATH")]
    path: Utf8PathBuf,
    /// A selection `LINE:COL-LINE:COL` or a cursor `LINE:COL`, 1-based, columns in characters.
    #[arg(long, value_name = "LINE:COL[-LINE:COL]", conflicts_with = "range")]
    at: Option<String>,
    /// A selection as a byte range `START:END`.
    #[arg(long, value_name = "START:END")]
    range: Option<String>,
    /// The file compilation starts from, when PATH is included by another. Defaults to PATH.
    #[arg(long, value_name = "PATH")]
    entry: Option<Utf8PathBuf>,
    /// Files outside this directory are never edited. Defaults to the entry file's directory.
    #[arg(long, value_name = "DIR")]
    project: Option<Utf8PathBuf>,
    /// Apply the plan. Without it, nothing is written.
    #[arg(long)]
    write: bool,
}

/// `transform transpose`.
#[derive(Debug, Args)]
pub(crate) struct TransposeArgs {
    #[command(flatten)]
    target: TargetArgs,
    /// The first pitch, as LilyPond writes it in the document's language.
    #[arg(long)]
    from: String,
    /// The second pitch.
    #[arg(long)]
    to: String,
}

/// `transform transpose-interval`.
#[derive(Debug, Args)]
pub(crate) struct IntervalArgs {
    #[command(flatten)]
    target: TargetArgs,
    /// The interval: a direction (`+`/`-`), a quality (`P M m A d`) and a number.
    #[arg(long, allow_hyphen_values = true)]
    interval: String,
}

/// `transform to-relative`.
#[derive(Debug, Args)]
pub(crate) struct ToRelativeArgs {
    #[command(flatten)]
    target: TargetArgs,
    /// The reference pitch. Defaults to the first note's own pitch.
    #[arg(long)]
    reference: Option<String>,
}

/// `transform change-language`.
#[derive(Debug, Args)]
pub(crate) struct LanguageArgs {
    #[command(flatten)]
    target: TargetArgs,
    /// The language, as `\language` names it.
    #[arg(long)]
    language: String,
}

/// A spelling policy.
#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum PolicyArg {
    /// Naturals, else sharps.
    Sharps,
    /// Naturals, else flats.
    Flats,
    /// Remove only double accidentals and accidentals on naturals.
    Simplest,
}

/// `transform respell`.
#[derive(Debug, Args)]
pub(crate) struct RespellArgs {
    #[command(flatten)]
    target: TargetArgs,
    /// The spelling policy.
    #[arg(long, value_enum)]
    policy: PolicyArg,
}

/// `transform scale-durations`.
#[derive(Debug, Args)]
pub(crate) struct FactorArgs {
    #[command(flatten)]
    target: TargetArgs,
    /// The factor: `2`, `1/2`, `3/2`.
    #[arg(long)]
    factor: String,
}

/// A tuplet command.
#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum FormArg {
    /// `\tuplet 3/2`.
    Tuplet,
    /// `\times 2/3`.
    Times,
}

/// `transform wrap-tuplet`.
#[derive(Debug, Args)]
pub(crate) struct TupletArgs {
    #[command(flatten)]
    target: TargetArgs,
    /// The ratio as the command writes it.
    #[arg(long)]
    ratio: String,
    /// Which command to write.
    #[arg(long, value_enum, default_value = "tuplet")]
    form: FormArg,
}

/// `transform extract-variable`.
#[derive(Debug, Args)]
pub(crate) struct NameArgs {
    #[command(flatten)]
    target: TargetArgs,
    /// The new variable's name.
    #[arg(long)]
    name: String,
}

/// `transform inline-variable`.
#[derive(Debug, Args)]
pub(crate) struct InlineArgs {
    #[command(flatten)]
    target: TargetArgs,
    /// Remove the definition too; only allowed for its last use.
    #[arg(long)]
    remove_definition: bool,
}

/// `transform move-definition`.
#[derive(Debug, Args)]
pub(crate) struct MoveArgs {
    #[command(flatten)]
    target: TargetArgs,
    /// The include path to write, relative to the file.
    #[arg(long)]
    include: String,
}

/// `transform wrap`: exactly one scaffold.
#[derive(Debug, Args)]
#[group(id = "scaffold", required = true, multiple = false)]
pub(crate) struct WrapArgs {
    #[command(flatten)]
    target: TargetArgs,
    /// `\relative`, with this reference pitch, or the first note's when empty.
    #[arg(long, group = "scaffold", num_args = 0..=1, default_missing_value = "")]
    relative: Option<String>,
    /// `\transpose FROM TO`.
    #[arg(long, group = "scaffold", num_args = 2, value_names = ["FROM", "TO"])]
    transpose: Option<Vec<String>>,
    /// `\repeat KIND COUNT`.
    #[arg(long, group = "scaffold", num_args = 2, value_names = ["KIND", "COUNT"])]
    repeat: Option<Vec<String>>,
    /// `\tag #'NAME`.
    #[arg(long, group = "scaffold")]
    tag: Option<String>,
    /// `\new Voice`, named when a name is given.
    #[arg(long, group = "scaffold", num_args = 0..=1, default_missing_value = "")]
    voice: Option<String>,
    /// `\new CONTEXT`.
    #[arg(long, group = "scaffold")]
    context: Option<String>,
    /// The name of the context `--context` creates.
    #[arg(long, requires = "context")]
    name: Option<String>,
}

/// Run `transform`.
///
/// # Errors
///
/// When a file cannot be read or written, or a position is malformed.
pub(crate) fn run(context: &mut Context, command: &Command) -> Result<Exit> {
    let (target, operation) = match command {
        Command::List => return list(context),
        Command::Transpose(args) => (
            &args.target,
            Operation::Transpose {
                from: args.from.clone(),
                to: args.to.clone(),
            },
        ),
        Command::TransposeInterval(args) => (
            &args.target,
            Operation::TransposeInterval {
                interval: args.interval.clone(),
            },
        ),
        Command::ToAbsolute(args) => (args, Operation::ToAbsolute),
        Command::ToRelative(args) => (
            &args.target,
            Operation::ToRelative {
                reference: args.reference.clone(),
            },
        ),
        Command::ChangeLanguage(args) => (
            &args.target,
            Operation::ChangeLanguage {
                language: args.language.clone(),
            },
        ),
        Command::Respell(args) => (
            &args.target,
            Operation::Respell {
                policy: match args.policy {
                    PolicyArg::Sharps => SpellingPolicy::Sharps,
                    PolicyArg::Flats => SpellingPolicy::Flats,
                    PolicyArg::Simplest => SpellingPolicy::Simplest,
                },
            },
        ),
        Command::ScaleDurations(args) => (
            &args.target,
            Operation::ScaleDurations {
                factor: args.factor.clone(),
            },
        ),
        Command::MakeDurationsExplicit(args) => (args, Operation::MakeDurationsExplicit),
        Command::RemoveRedundantDurations(args) => (args, Operation::RemoveRedundantDurations),
        Command::WrapTuplet(args) => (
            &args.target,
            Operation::WrapTuplet {
                ratio: args.ratio.clone(),
                form: match args.form {
                    FormArg::Tuplet => TupletForm::Tuplet,
                    FormArg::Times => TupletForm::Times,
                },
            },
        ),
        Command::UnwrapTuplet(args) => (args, Operation::UnwrapTuplet),
        Command::JoinTiedNotes(args) => (args, Operation::JoinTiedNotes),
        Command::SplitDottedNotes(args) => (args, Operation::SplitDottedNotes),
        Command::ExtractVariable(args) => (
            &args.target,
            Operation::ExtractVariable {
                name: args.name.clone(),
            },
        ),
        Command::InlineVariable(args) => (
            &args.target,
            Operation::InlineVariable {
                remove_definition: args.remove_definition,
            },
        ),
        Command::MoveDefinition(args) => (
            &args.target,
            Operation::MoveDefinition {
                include: args.include.clone(),
            },
        ),
        Command::Wrap(args) => (&args.target, Operation::Wrap(scaffold(args)?)),
    };
    transform(context, target, &operation)
}

fn scaffold(args: &WrapArgs) -> Result<Scaffold> {
    let optional = |value: &Option<String>| value.clone().filter(|value| !value.is_empty());
    if args.relative.is_some() {
        return Ok(Scaffold::Relative {
            reference: optional(&args.relative),
        });
    }
    if let Some([from, to]) = args.transpose.as_deref() {
        return Ok(Scaffold::Transpose {
            from: from.clone(),
            to: to.clone(),
        });
    }
    if let Some([kind, count]) = args.repeat.as_deref() {
        let count = count
            .parse()
            .with_context(|| format!("`{count}` is not a repeat count"))?;
        return Ok(Scaffold::Repeat {
            kind: kind.clone(),
            count,
        });
    }
    if let Some(name) = &args.tag {
        return Ok(Scaffold::Tag { name: name.clone() });
    }
    if args.voice.is_some() {
        return Ok(Scaffold::Voice {
            name: optional(&args.voice),
        });
    }
    if let Some(context) = &args.context {
        return Ok(Scaffold::Context {
            context: context.clone(),
            name: args.name.clone(),
        });
    }
    anyhow::bail!("name a scaffold: --relative, --transpose, --repeat, --tag, --voice or --context")
}

fn list(context: &Context) -> Result<Exit> {
    let operations = catalog::operations();
    context.output.json(&TransformListResponse {
        operations: operations.clone(),
    })?;
    for operation in &operations {
        let parameters: Vec<String> = operation
            .parameters
            .iter()
            .map(|parameter| {
                if parameter.required {
                    format!("--{}", kebab(parameter.name))
                } else {
                    format!("[--{}]", kebab(parameter.name))
                }
            })
            .collect();
        context.output.line(format!(
            "{:<28} {:<10} {}  {}",
            operation.id,
            operation.family,
            operation.title,
            parameters.join(" ")
        ));
    }
    Ok(Exit::Success)
}

fn kebab(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_uppercase() {
            out.push('-');
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

fn absolute(path: &Utf8Path) -> Result<VfsPath> {
    let cwd = std::env::current_dir().context("cannot read the current directory")?;
    let cwd = Utf8PathBuf::from_path_buf(cwd)
        .map_err(|path| anyhow::anyhow!("{} is not valid UTF-8", path.display()))?;
    Ok(if path.is_absolute() {
        VfsPath::new(path)?
    } else {
        VfsPath::new(&cwd)?.join(path)?
    })
}

/// A key's spelling for a person: relative to the current directory when it is inside it.
fn display(key: &str) -> String {
    let Ok(cwd) = std::env::current_dir() else {
        return key.to_owned();
    };
    let Some(cwd) = cwd.to_str().and_then(|cwd| VfsPath::new(cwd).ok()) else {
        return key.to_owned();
    };
    key.strip_prefix(cwd.as_str())
        .and_then(|rest| rest.strip_prefix('/'))
        .map_or_else(|| key.to_owned(), str::to_owned)
}

/// The selection `--at` or `--range` names, or an empty range at the start.
fn selection(target: &TargetArgs, text: &str) -> Result<TextRange> {
    if let Some(range) = &target.range {
        let (start, end) = range
            .split_once(':')
            .with_context(|| format!("--range must be START:END, got `{range}`"))?;
        let start: u32 = start
            .parse()
            .with_context(|| format!("`{start}` is not a byte offset"))?;
        let end: u32 = end
            .parse()
            .with_context(|| format!("`{end}` is not a byte offset"))?;
        return TextRange::new(TextSize::new(start), TextSize::new(end))
            .map_err(|error| anyhow::anyhow!("invalid --range: {error}"));
    }
    let Some(at) = &target.at else {
        return Ok(TextRange::empty(TextSize::new(0)));
    };
    let parsed = Text::from_str(text)?;
    let position = |spec: &str| -> Result<TextSize> {
        let (line, column) = spec
            .split_once(':')
            .with_context(|| format!("a position is LINE:COL, got `{spec}`"))?;
        let line: u32 = line
            .parse()
            .with_context(|| format!("`{line}` is not a line number"))?;
        let column: u32 = column
            .parse()
            .with_context(|| format!("`{column}` is not a column"))?;
        anyhow::ensure!(line >= 1 && column >= 1, "lines and columns start at 1");
        parsed
            .line_index()
            .line_col_to_offset(LineCol::new(line - 1, column - 1), PositionEncoding::Utf32)
            .with_context(|| format!("{spec} is not a position in the file"))
    };
    match at.split_once('-') {
        Some((start, end)) => TextRange::new(position(start)?, position(end)?)
            .map_err(|error| anyhow::anyhow!("invalid --at: {error}")),
        None => Ok(TextRange::empty(position(at)?)),
    }
}

/// The project's entry points, most prominent first, as absolute keys; empty when `root` is not a
/// project LilyForge can open.
fn entry_points(context: &Context, root: &VfsPath) -> Vec<String> {
    let mut vfs = Vfs::new(
        Arc::new(OsFileSystem),
        CaseSensitivity::default_for_platform(),
    );
    let options = OpenOptions {
        scan_content: true,
        ..OpenOptions::default()
    };
    let Ok((project, _)) = Project::open(root, &mut vfs, &options, &context.token) else {
        return Vec::new();
    };
    project
        .entry_points()
        .iter()
        .filter_map(|entry| project.index().by_id(entry.file))
        .map(|file| file.path.as_str().to_owned())
        .collect()
}

/// The release for a unit whose entry is `entry_text`: the policy the IDE uses too, with the
/// installation this machine would build with asked only when the entry declares no `\version`.
fn database(context: &mut Context, entry_text: &str) -> Result<DatabaseSelection> {
    let toolchain = if declared_version(entry_text).is_none() {
        context.registry().ok().and_then(|registry| {
            registry.default().map(|toolchain| {
                let version = toolchain.version();
                BuiltinDbVersion::new(version.major, version.minor, version.patch)
            })
        })
    } else {
        None
    };
    select_database(entry_text, &|| toolchain)
        .context("the builtin database embeds no LilyPond release")
}

/// How many directories above a file a folder without a manifest is searched for the score that
/// includes it.
const PLAIN_FOLDER_DEPTH: usize = 4;

/// The directories above `start` (itself first) a folder without a manifest may be searched:
/// never beyond a version-control or LilyForge workspace root, the home directory or the
/// filesystem root, and at most [`PLAIN_FOLDER_DEPTH`] levels up.
fn plain_folder_ancestors(start: &VfsPath) -> Vec<VfsPath> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .and_then(|home| Utf8PathBuf::from_path_buf(home.into()).ok())
        .and_then(|home| VfsPath::new(home).ok());
    let mut ancestors = Vec::new();
    let mut directory = Some(start.clone());
    while let Some(candidate) = directory {
        if candidate.is_root() || Some(&candidate) == home.as_ref() {
            break;
        }
        ancestors.push(candidate.clone());
        let boundary = [
            ".git",
            ".hg",
            ".svn",
            lilycore::config::ConfigDirs::WORKSPACE_CONFIG_DIR,
        ]
        .iter()
        .any(|marker| {
            candidate
                .join(marker)
                .is_ok_and(|path| path.as_std_path().exists())
        });
        if boundary || ancestors.len() > PLAIN_FOLDER_DEPTH {
            break;
        }
        directory = candidate.parent();
    }
    ancestors
}

/// The `.ly` files directly inside `directory`, in name order.
fn scores_in(directory: &VfsPath) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(directory.as_std_path()) else {
        return Vec::new();
    };
    let mut scores: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| {
            let path = Utf8PathBuf::from_path_buf(entry.path()).ok()?;
            (path.extension() == Some("ly")).then(|| path.into_string())
        })
        .collect();
    scores.sort();
    scores
}

/// The project a transformation of `path` belongs to, and the files its unit's entry may be, in
/// order. The policy, stated in `docs/CLI.md` §4.19:
///
/// 1. `--project DIR`;
/// 2. else, with `--entry`, the nearest directory at or above the entry holding a `lilyforge.toml`
///    (`lilyproject::manifest::find_manifest_root`, as the IDE's project is), else the entry's
///    directory;
/// 3. else the nearest directory at or above `path` holding a `lilyforge.toml`;
/// 4. else a folder without a manifest: the nearest of `path`'s directory and its ancestors
///    ([`plain_folder_ancestors`]) with a `.ly` file directly inside it whose includes reach
///    `path`, else `path`'s own directory.
///
/// The candidates are `--entry` alone when given, else the project's entry points, then the `.ly`
/// file step 4 found.
fn project_and_candidates(
    context: &Context,
    target: &TargetArgs,
    path: &VfsPath,
    explicit_entry: Option<&VfsPath>,
    source: &UnitSource<'_>,
    newest: &lilyparse::builtins::BuiltinDb,
) -> Result<(VfsPath, Vec<String>)> {
    let filesystem = OsFileSystem;
    let directory = path.parent().context("the file has no directory")?;
    if let Some(project) = &target.project {
        let project = absolute(project)?;
        let candidates = match explicit_entry {
            Some(entry) => vec![entry.as_str().to_owned()],
            None => entry_points(context, &project),
        };
        return Ok((project, candidates));
    }
    if let Some(entry) = explicit_entry {
        let entry_directory = entry.parent().context("the entry file has no directory")?;
        let project = lilyproject::manifest::find_manifest_root(&entry_directory, &filesystem)
            .unwrap_or(entry_directory);
        return Ok((project, vec![entry.as_str().to_owned()]));
    }
    if let Some(project) = lilyproject::manifest::find_manifest_root(&directory, &filesystem) {
        let candidates = entry_points(context, &project);
        return Ok((project, candidates));
    }
    for ancestor in plain_folder_ancestors(&directory) {
        let scores = scores_in(&ancestor);
        let scores: Vec<&str> = scores.iter().map(String::as_str).collect();
        if let Some((documents, _)) = collect_unit(&scores, path.as_str(), source, newest) {
            if documents[0].key != path.as_str() {
                let mut candidates = entry_points(context, &ancestor);
                candidates.push(documents[0].key.clone());
                return Ok((ancestor, candidates));
            }
        }
    }
    let candidates = entry_points(context, &directory);
    Ok((directory, candidates))
}

fn transform(context: &mut Context, target: &TargetArgs, operation: &Operation) -> Result<Exit> {
    let path = absolute(&target.path)?;
    let explicit_entry = target.entry.as_deref().map(absolute).transpose()?;
    let key = path.as_str().to_owned();

    let read = |key: &str| std::fs::read_to_string(key).ok();
    let exists = |key: &str| std::path::Path::new(key).is_file();
    let unit_resolve = |entry: &str, from: &str, include: &str| {
        resolve_include_path(from, include, Some(entry), &exists)
    };
    let everything = |_: &str| true;
    let newest = newest_embedded().context("the builtin database embeds no LilyPond release")?;
    // Which project, and which entry: the same unit the IDE would plan in.
    let (project, candidates) = project_and_candidates(
        context,
        target,
        &path,
        explicit_entry.as_ref(),
        &UnitSource {
            read: &read,
            resolve: &unit_resolve,
            owned: &everything,
        },
        newest,
    )?;
    let candidate_refs: Vec<&str> = candidates.iter().map(String::as_str).collect();
    let owned =
        |key: &str| VfsPath::new(key).is_ok_and(|candidate| candidate.starts_with(&project));
    let source = UnitSource {
        read: &read,
        resolve: &unit_resolve,
        owned: &owned,
    };
    let (documents, document) = collect_unit(&candidate_refs, &key, &source, newest)
        .with_context(|| format!("cannot read {}", display(&key)))?;
    let entry_key = documents[0].key.clone();
    let resolve =
        |from: &str, include: &str| resolve_include_path(from, include, Some(&entry_key), &exists);
    let selection_db = database(context, &documents[0].text)?;
    let summary = database_summary(&selection_db, &documents[0].key);
    let selection = selection(target, &documents[document].text)?;
    let input = TransformInput {
        documents: &documents,
        entry: 0,
        document,
        selection,
        db: selection_db.db,
        resolve_include: &resolve,
    };
    match plan(input, operation) {
        Ok(planned) => report(context, &planned, target.write, &summary),
        Err(refusal) => refused(context, &refusal, &summary),
    }
}

fn database_summary(selection: &DatabaseSelection, entry: &str) -> TransformDatabaseSummary {
    let report = selection.report();
    TransformDatabaseSummary {
        version: report.version,
        requested: report.requested,
        source: report.source,
        exact: report.exact,
        entry: display(entry),
    }
}

fn database_line(summary: &TransformDatabaseSummary) -> String {
    let source = match summary.source {
        lilyparse::transform::DatabaseSource::EntryDirective => {
            format!("the \\version of {}", summary.entry)
        }
        lilyparse::transform::DatabaseSource::Toolchain => "the active LilyPond".to_owned(),
        lilyparse::transform::DatabaseSource::NewestEmbedded => {
            "no \\version and no LilyPond: the newest embedded release".to_owned()
        }
    };
    match (&summary.requested, summary.exact) {
        (Some(requested), false) => format!(
            "  LilyPond {} (from {source}; {requested} is not embedded, so the nearest release answers)",
            summary.version
        ),
        _ => format!("  LilyPond {} (from {source})", summary.version),
    }
}

/// Write every change as one set: verified, staged, committed, rolled back on failure.
fn write_changes(planned: &TransformPlan) -> WriteOutcome {
    let changes: Vec<FileChange> = planned
        .changes
        .iter()
        .filter_map(|change| {
            Some(FileChange {
                path: VfsPath::new(&change.key).ok()?,
                expected: if change.document.is_none() {
                    Expectation::Absent
                } else {
                    Expectation::Revision(change.base_revision.clone())
                },
                contents: change.new_text.as_bytes().to_vec(),
            })
        })
        .collect();
    // Every other document the plan read must still be what it read: a changed `\language` or
    // definition would make the edits mean something else.
    let guards: Vec<FileGuard> = planned
        .unit_revisions
        .iter()
        .filter(|dependency| {
            !planned
                .changes
                .iter()
                .any(|change| change.key == dependency.key)
        })
        .filter_map(|dependency| {
            Some(FileGuard {
                path: VfsPath::new(&dependency.key).ok()?,
                expected: if dependency.revision.is_empty() {
                    Expectation::Absent
                } else {
                    Expectation::Revision(dependency.revision.clone())
                },
            })
        })
        .collect();
    let revision = |bytes: &[u8]| lilyparse::transform::revision(&String::from_utf8_lossy(bytes));
    match commit_file_set(
        &changes,
        &guards,
        &revision,
        lilyproject::ATOMIC_WRITE_TMP_PREFIX,
    ) {
        Ok(_) => WriteOutcome::Written,
        Err(FileSetError::Stale {
            path,
            reason,
            pre_commit,
        }) => {
            let read = if guards.iter().any(|guard| guard.path == path) {
                ", which the transformation read,"
            } else {
                ""
            };
            let when = if pre_commit {
                "changed while the files were being written"
            } else {
                "is not what the transformation was planned against"
            };
            WriteOutcome::Refused(format!(
                "{}{read} {when} ({reason:?}); nothing was written",
                display(path.as_str())
            ))
        }
        Err(FileSetError::Staging { path, error }) => {
            WriteOutcome::Failed(TransformWriteFailureSummary {
                path: display(path.as_str()),
                message: format!("{error:#}"),
                restored: true,
                unrestored: Vec::new(),
            })
        }
        Err(FileSetError::Commit {
            path,
            error,
            rollback,
        }) => WriteOutcome::Failed(TransformWriteFailureSummary {
            path: display(path.as_str()),
            message: format!("{error:#}"),
            restored: rollback == Rollback::Restored,
            unrestored: match rollback {
                Rollback::Restored => Vec::new(),
                Rollback::Incomplete { unrestored } => unrestored
                    .iter()
                    .map(|path| display(path.as_str()))
                    .collect(),
            },
        }),
    }
}

/// What `--write` did.
enum WriteOutcome {
    /// Not asked for, or verification failed.
    NotAttempted,
    /// Every change is on disk.
    Written,
    /// A file is not what the plan was made against; nothing was written.
    Refused(String),
    /// A write failed; the summary says whether everything was restored.
    Failed(TransformWriteFailureSummary),
}

fn refused(
    context: &Context,
    refusal: &Refusal,
    database: &TransformDatabaseSummary,
) -> Result<Exit> {
    context.output.json(&TransformRefusedResponse {
        refused: true,
        database: database.clone(),
        kind: refusal.kind,
        code: refusal.code.clone(),
        message: refusal.message.clone(),
        range: refusal
            .location
            .map(|location| [location.range.start, location.range.end]),
    })?;
    context.output.line(format!("refused: {}", refusal.message));
    context.output.line(database_line(database));
    context
        .output
        .advice(Exit::TransformRefused, "the file is unchanged");
    Ok(Exit::TransformRefused)
}

fn report(
    context: &Context,
    planned: &TransformPlan,
    write: bool,
    database: &TransformDatabaseSummary,
) -> Result<Exit> {
    let failed = matches!(planned.verification, Verification::Failed { .. });
    let outcome = if write && !failed {
        write_changes(planned)
    } else {
        WriteOutcome::NotAttempted
    };
    let mut diff = planned.diff.clone();
    for change in &planned.changes {
        diff = diff.replace(&change.key, &display(&change.key));
    }
    context.output.json(&TransformResponse {
        operation: planned.operation.id().to_owned(),
        title: planned.title.clone(),
        summary: planned.summary.clone(),
        assumptions: planned
            .assumptions
            .iter()
            .map(|assumption| assumption.message.clone())
            .collect(),
        verification: planned.verification.clone(),
        changes: planned
            .changes
            .iter()
            .map(|change| TransformChangeSummary {
                path: display(&change.key),
                created: change.document.is_none(),
                edits: change.edits.len(),
            })
            .collect(),
        diff: diff.clone(),
        written: matches!(outcome, WriteOutcome::Written),
        database: database.clone(),
        write_refusal: match &outcome {
            WriteOutcome::Refused(message) => Some(message.clone()),
            _ => None,
        },
        write_failure: match &outcome {
            WriteOutcome::Failed(failure) => Some(failure.clone()),
            _ => None,
        },
    })?;
    context.output.line(&planned.title);
    context.output.line(database_line(database));
    for line in &planned.summary {
        context.output.line(format!("  {line}"));
    }
    for assumption in &planned.assumptions {
        context
            .output
            .line(format!("  assumes: {}", assumption.message));
    }
    context.output.line(match &planned.verification {
        Verification::Verified { events } => {
            format!("  verified: {events} events re-analysed and unchanged in meaning")
        }
        Verification::Inconclusive { events, reason } => {
            format!("  inconclusive: {events} events compared; {reason}")
        }
        Verification::NotClaimed { reason } => format!("  not claimed: {reason}"),
        Verification::Failed { mismatches } => format!(
            "  FAILED: {} events differ from the claim",
            mismatches.len()
        ),
    });
    if let Verification::Failed { mismatches } = &planned.verification {
        for mismatch in mismatches {
            context.output.line(format!(
                "    {} event {}: expected {}, found {}",
                mismatch.root,
                mismatch.event + 1,
                mismatch.expected,
                mismatch.found
            ));
        }
    }
    context.output.line(diff.trim_end_matches('\n'));
    if failed {
        context.output.advice(
            Exit::VerificationFailed,
            "re-analysis contradicts the transformation; nothing was written",
        );
        return Ok(Exit::VerificationFailed);
    }
    Ok(written(context, planned, outcome))
}

fn written(context: &Context, planned: &TransformPlan, outcome: WriteOutcome) -> Exit {
    match outcome {
        WriteOutcome::NotAttempted => {}
        WriteOutcome::Refused(message) => {
            context.output.advice(Exit::TransformRefused, message);
            return Exit::TransformRefused;
        }
        WriteOutcome::Failed(failure) => {
            let outcome = if failure.restored {
                "every file is as it was before".to_owned()
            } else {
                format!(
                    "these files could not be restored and must be checked: {}",
                    failure.unrestored.join(", ")
                )
            };
            context.output.advice(
                Exit::Failure,
                format!(
                    "cannot write {}: {}; {outcome}",
                    failure.path, failure.message
                ),
            );
            return Exit::Failure;
        }
        WriteOutcome::Written => {
            context.output.line(format!(
                "Wrote {}",
                planned
                    .changes
                    .iter()
                    .map(|change| display(&change.key))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    }
    Exit::Success
}
