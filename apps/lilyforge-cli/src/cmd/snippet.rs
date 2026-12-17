// SPDX-License-Identifier: GPL-3.0-or-later

//! `lilyforge snippet` — the IDE's snippet library, headlessly.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context as _, Result};
use camino::Utf8PathBuf;
use clap::{Args, Subcommand, ValueEnum};
use lilycore::vfs::VfsPath;
use lilyproject::snippet::{
    load_scope_file, read_scope_file, render_body, save_scope_file, SnippetError, SnippetFile,
    SnippetId, SnippetMode, SnippetQuery, SnippetRegistry, SnippetScope,
};

use crate::ctx::Context;
use crate::exit::Exit;
use crate::json::{
    SnippetExportResponse, SnippetImportResponse, SnippetListResponse, SnippetRecoverySummary,
    SnippetRenderResponse, SnippetSummary, SnippetTabstopSummary, SnippetValidateResponse,
};

/// The `snippet` group.
#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// List effective snippets, or every definition with `--all-definitions`.
    List(ListArgs),
    /// Render one effective snippet with defaults or supplied placeholder values.
    Render(RenderArgs),
    /// Validate a portable snippet file without changing it.
    Validate(ValidateArgs),
    /// Atomically import a portable snippet file into an editable scope.
    Import(ImportArgs),
    /// Export one editable scope, optionally selecting ids.
    Export(ExportArgs),
}

/// An editable snippet scope accepted by mutating commands.
#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum EditableScopeArg {
    /// User configuration directory.
    User,
    /// `.lilyforge/workspace-snippets.json` under the workspace root.
    Workspace,
    /// `.lilyforge/snippets.json` under the project root.
    Project,
}

impl From<EditableScopeArg> for SnippetScope {
    fn from(value: EditableScopeArg) -> Self {
        match value {
            EditableScopeArg::User => Self::User,
            EditableScopeArg::Workspace => Self::Workspace,
            EditableScopeArg::Project => Self::Project,
        }
    }
}

/// Every scope accepted by listing filters.
#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum ScopeArg {
    /// Built into LilyForge.
    Builtin,
    /// User scope.
    User,
    /// Workspace scope.
    Workspace,
    /// Project scope.
    Project,
}

impl From<ScopeArg> for SnippetScope {
    fn from(value: ScopeArg) -> Self {
        match value {
            ScopeArg::Builtin => Self::Builtin,
            ScopeArg::User => Self::User,
            ScopeArg::Workspace => Self::Workspace,
            ScopeArg::Project => Self::Project,
        }
    }
}

/// Mode filter spellings.
#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum ModeArg {
    /// Music expressions.
    Music,
    /// Markup expressions.
    Markup,
    /// Lyric mode.
    Lyrics,
    /// Chord mode.
    Chordmode,
    /// Scheme.
    Scheme,
    /// File top level.
    TopLevel,
}

impl From<ModeArg> for SnippetMode {
    fn from(value: ModeArg) -> Self {
        match value {
            ModeArg::Music => Self::Music,
            ModeArg::Markup => Self::Markup,
            ModeArg::Lyrics => Self::Lyrics,
            ModeArg::Chordmode => Self::Chordmode,
            ModeArg::Scheme => Self::Scheme,
            ModeArg::TopLevel => Self::TopLevel,
        }
    }
}

/// Scope roots. Both default to the current directory, while remaining distinct stores.
#[derive(Debug, Args)]
pub(crate) struct RootArgs {
    /// Workspace root used for workspace snippets.
    #[arg(long, value_name = "PATH")]
    workspace: Option<Utf8PathBuf>,
    /// Project root used for project snippets.
    #[arg(long, value_name = "PATH")]
    project: Option<Utf8PathBuf>,
}

/// Arguments for `snippet list`.
#[derive(Debug, Args)]
pub(crate) struct ListArgs {
    /// Case-insensitive search over id, title, description and tags.
    #[arg(long)]
    text: Option<String>,
    /// Require this tag.
    #[arg(long)]
    tag: Option<String>,
    /// Require this applicability mode.
    #[arg(long, value_enum)]
    mode: Option<ModeArg>,
    /// Require this owning scope.
    #[arg(long, value_enum)]
    scope: Option<ScopeArg>,
    /// Filter against this LilyPond release.
    #[arg(long, value_name = "VERSION")]
    lilypond_version: Option<String>,
    /// Include disabled effective definitions.
    #[arg(long)]
    include_disabled: bool,
    /// Include shadowed definitions in addition to winners.
    #[arg(long)]
    all_definitions: bool,
    #[command(flatten)]
    roots: RootArgs,
}

/// Arguments for `snippet render`.
#[derive(Debug, Args)]
pub(crate) struct RenderArgs {
    /// Stable id of the effective snippet.
    id: String,
    /// Replace one placeholder, as `INDEX=TEXT`. Repeatable.
    #[arg(long = "value", value_parser = parse_value)]
    values: Vec<(u32, String)>,
    #[command(flatten)]
    roots: RootArgs,
}

/// Arguments for `snippet validate`.
#[derive(Debug, Args)]
pub(crate) struct ValidateArgs {
    /// Portable JSON file to validate.
    path: Utf8PathBuf,
}

/// Arguments for `snippet import`.
#[derive(Debug, Args)]
pub(crate) struct ImportArgs {
    /// Portable JSON file to import.
    path: Utf8PathBuf,
    /// Editable destination scope.
    #[arg(long, value_enum)]
    scope: EditableScopeArg,
    /// Replace matching ids explicitly. Title conflicts with other ids still fail.
    #[arg(long)]
    replace: bool,
    #[command(flatten)]
    roots: RootArgs,
}

/// Arguments for `snippet export`.
#[derive(Debug, Args)]
pub(crate) struct ExportArgs {
    /// Destination portable JSON file.
    path: Utf8PathBuf,
    /// Editable source scope.
    #[arg(long, value_enum)]
    scope: EditableScopeArg,
    /// Export only these stable ids. Empty exports the whole scope.
    #[arg(long = "id")]
    ids: Vec<String>,
    #[command(flatten)]
    roots: RootArgs,
}

/// Run a snippet subcommand.
///
/// # Errors
///
/// I/O failures and unusable paths. Invalid snippet input is reported as [`Exit::UserInput`].
pub(crate) fn run(context: &mut Context, command: &Command) -> Result<Exit> {
    match command {
        Command::List(args) => list(context, args),
        Command::Render(args) => render(context, args),
        Command::Validate(args) => validate(context, args),
        Command::Import(args) => import(context, args),
        Command::Export(args) => export(context, args),
    }
}

fn list(context: &Context, args: &ListArgs) -> Result<Exit> {
    let opened = open_registry(context, &args.roots)?;
    let lilypond_version = args
        .lilypond_version
        .as_deref()
        .map(str::parse)
        .transpose()
        .context("--lilypond-version is not a LilyPond release such as 2.26.0")?;
    let hits = opened.registry.search(&SnippetQuery {
        text: args.text.clone(),
        tag: args.tag.clone(),
        mode: args.mode.map(Into::into),
        scope: args.scope.map(Into::into),
        lilypond_version,
        include_disabled: args.include_disabled,
        include_shadowed: args.all_definitions,
    });
    let response = SnippetListResponse {
        total: hits.len(),
        snippets: hits.into_iter().map(summarise).collect(),
        recoveries: opened.recoveries,
    };
    context.output.json(&response)?;
    for snippet in &response.snippets {
        let state = if snippet.effective {
            if snippet.enabled {
                ""
            } else {
                " (disabled)"
            }
        } else {
            " (shadowed)"
        };
        context.output.line(format!(
            "  {:12}  {:24}  {}{}",
            snippet.scope, snippet.id, snippet.title, state
        ));
    }
    for recovery in &response.recoveries {
        context.output.note(format!(
            "{} snippets recovered empty; invalid original preserved at {} ({})",
            recovery.scope, recovery.preserved, recovery.reason
        ));
    }
    Ok(Exit::Success)
}

fn render(context: &Context, args: &RenderArgs) -> Result<Exit> {
    let opened = open_registry(context, &args.roots)?;
    let id = SnippetId::new(&args.id).context("the snippet id is invalid")?;
    let Some(definition) = opened.registry.effective(&id) else {
        context.output.line(format!("No snippet named `{id}`."));
        return Ok(Exit::NotFound);
    };
    if !definition.snippet.enabled {
        context.output.line(format!(
            "`{id}` is disabled by its {:?} definition.",
            definition.scope
        ));
        return Ok(Exit::NotFound);
    }
    let preview = render_body(
        &definition.snippet.body,
        &args.values.iter().cloned().collect::<BTreeMap<_, _>>(),
    )
    .context("the snippet body is invalid")?;
    let response = SnippetRenderResponse {
        id: id.to_string(),
        scope: scope_name(definition.scope).to_owned(),
        text: preview.text,
        tabstops: preview
            .tabstops
            .into_iter()
            .map(|tabstop| SnippetTabstopSummary {
                index: tabstop.index,
                default: tabstop.default,
                occurrences: tabstop.occurrences,
            })
            .collect(),
    };
    context.output.json(&response)?;
    context.output.line(&response.text);
    Ok(Exit::Success)
}

fn validate(context: &Context, args: &ValidateArgs) -> Result<Exit> {
    let path = VfsPath::new(&args.path).context("snippet path must be absolute")?;
    let text = std::fs::read_to_string(path.as_std_path())
        .with_context(|| format!("cannot read {path}"))?;
    let result = SnippetFile::parse(&text);
    let problems = result.as_ref().err().map_or_else(Vec::new, error_messages);
    let response = SnippetValidateResponse {
        path: path.to_string(),
        valid: result.is_ok(),
        problems,
    };
    context.output.json(&response)?;
    if response.valid {
        context
            .output
            .line(format!("{path} is a valid snippet file."));
        Ok(Exit::Success)
    } else {
        for problem in &response.problems {
            context.output.line(format!("  {problem}"));
        }
        Ok(Exit::UserInput)
    }
}

fn import(context: &Context, args: &ImportArgs) -> Result<Exit> {
    let source = VfsPath::new(&args.path).context("import path must be absolute")?;
    let text = std::fs::read_to_string(source.as_std_path())
        .with_context(|| format!("cannot read {source}"))?;
    let incoming = match SnippetFile::parse(&text) {
        Ok(file) => file,
        Err(error) => return Ok(report_snippet_input(context, &error)),
    };
    let scope: SnippetScope = args.scope.into();
    let destination = scope_path(context, &args.roots, scope)?;
    let mut loaded = load_scope_file(&destination)?;
    let imported = match loaded.file.import(scope, &incoming, args.replace) {
        Ok(count) => count,
        Err(error) => return Ok(report_snippet_input(context, &error)),
    };
    save_scope_file(&destination, &loaded.file)?;
    let response = SnippetImportResponse {
        scope: scope_name(scope).to_owned(),
        imported,
        destination: destination.to_string(),
        recovered_from: loaded.recovered_from.take().map(|path| path.to_string()),
    };
    context.output.json(&response)?;
    context.output.line(format!(
        "Imported {imported} snippet(s) into {} at {destination}.",
        scope_name(scope)
    ));
    Ok(Exit::Success)
}

fn export(context: &Context, args: &ExportArgs) -> Result<Exit> {
    let destination = VfsPath::new(&args.path).context("export path must be absolute")?;
    let scope: SnippetScope = args.scope.into();
    let source = scope_path(context, &args.roots, scope)?;
    let loaded = load_scope_file(&source)?;
    let mut ids = BTreeSet::new();
    for id in &args.ids {
        ids.insert(SnippetId::new(id).context("an --id value is invalid")?);
    }
    let file = loaded.file.export(&ids);
    if !ids.is_empty() && file.snippets.len() != ids.len() {
        let present: BTreeSet<_> = file
            .snippets
            .iter()
            .map(|snippet| snippet.id.clone())
            .collect();
        let missing = ids
            .difference(&present)
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        context.output.line(format!("No snippet named: {missing}."));
        return Ok(Exit::NotFound);
    }
    save_scope_file(&destination, &file)?;
    let response = SnippetExportResponse {
        scope: scope_name(scope).to_owned(),
        exported: file.snippets.len(),
        destination: destination.to_string(),
    };
    context.output.json(&response)?;
    context.output.line(format!(
        "Exported {} snippet(s) from {} to {destination}.",
        response.exported, response.scope
    ));
    Ok(Exit::Success)
}

struct OpenedRegistry {
    registry: SnippetRegistry,
    recoveries: Vec<SnippetRecoverySummary>,
}

fn open_registry(context: &Context, roots: &RootArgs) -> Result<OpenedRegistry> {
    let scopes = [
        SnippetScope::User,
        SnippetScope::Workspace,
        SnippetScope::Project,
    ];
    let mut files = Vec::new();
    let mut recoveries = Vec::new();
    for scope in scopes {
        let path = scope_path(context, roots, scope)?;
        let loaded = read_scope_file(&path)?;
        if let (Some(preserved), Some(reason)) = (
            loaded.recovered_from.as_ref(),
            loaded.recovery_problem.as_ref(),
        ) {
            recoveries.push(SnippetRecoverySummary {
                scope: scope_name(scope).to_owned(),
                preserved: preserved.to_string(),
                reason: reason.clone(),
            });
        }
        files.push(loaded.file);
    }
    let mut files = files.into_iter();
    let user = files.next().unwrap_or_default();
    let workspace = files.next().unwrap_or_default();
    let project = files.next().unwrap_or_default();
    Ok(OpenedRegistry {
        registry: SnippetRegistry::resolve(user, workspace, project),
        recoveries,
    })
}

fn scope_path(context: &Context, roots: &RootArgs, scope: SnippetScope) -> Result<VfsPath> {
    match scope {
        SnippetScope::Builtin => anyhow::bail!("builtin snippets do not have an editable file"),
        SnippetScope::User => context
            .dirs
            .config_dir()
            .join("snippets.json")
            .context("cannot form the user snippet path"),
        SnippetScope::Workspace => root_path(roots.workspace.as_ref())?
            .join(".lilyforge/workspace-snippets.json")
            .context("cannot form the workspace snippet path"),
        SnippetScope::Project => root_path(roots.project.as_ref())?
            .join(".lilyforge/snippets.json")
            .context("cannot form the project snippet path"),
    }
}

fn root_path(explicit: Option<&Utf8PathBuf>) -> Result<VfsPath> {
    let path = match explicit {
        Some(path) => path.clone(),
        None => Utf8PathBuf::from_path_buf(std::env::current_dir()?)
            .map_err(|_| anyhow::anyhow!("the current directory is not UTF-8"))?,
    };
    VfsPath::new(path).context("scope root must be absolute")
}

fn summarise(definition: &lilyproject::snippet::SnippetDefinition) -> SnippetSummary {
    let snippet = &definition.snippet;
    SnippetSummary {
        id: snippet.id.to_string(),
        title: snippet.title.clone(),
        description: snippet.description.clone(),
        scope: scope_name(definition.scope).to_owned(),
        effective: definition.effective,
        shadowed_by: definition
            .shadowed_by
            .map(scope_name)
            .map(ToOwned::to_owned),
        enabled: snippet.enabled,
        modes: snippet.modes.iter().map(|mode| enum_name(*mode)).collect(),
        tags: snippet.tags.iter().cloned().collect(),
        lilypond_version: snippet.lilypond_version.clone(),
        quick_insert: snippet
            .quick_insert
            .iter()
            .map(|group| kebab_debug(*group))
            .collect(),
        follow_up: snippet.follow_up.map(kebab_debug),
    }
}

fn enum_name(mode: SnippetMode) -> String {
    match mode {
        SnippetMode::Music => "music",
        SnippetMode::Markup => "markup",
        SnippetMode::Lyrics => "lyrics",
        SnippetMode::Chordmode => "chordmode",
        SnippetMode::Scheme => "scheme",
        SnippetMode::TopLevel => "top-level",
    }
    .to_owned()
}

fn kebab_debug(value: impl std::fmt::Debug) -> String {
    let debug = format!("{value:?}");
    let mut result = String::new();
    for (index, character) in debug.chars().enumerate() {
        if character.is_ascii_uppercase() && index > 0 {
            result.push('-');
        }
        result.push(character.to_ascii_lowercase());
    }
    result
}

fn scope_name(scope: SnippetScope) -> &'static str {
    match scope {
        SnippetScope::Builtin => "builtin",
        SnippetScope::User => "user",
        SnippetScope::Workspace => "workspace",
        SnippetScope::Project => "project",
    }
}

fn parse_value(text: &str) -> Result<(u32, String), String> {
    let (index, value) = text
        .split_once('=')
        .ok_or_else(|| "expected INDEX=TEXT".to_owned())?;
    let index = index
        .parse::<u32>()
        .map_err(|_| "placeholder index must be a non-negative integer".to_owned())?;
    Ok((index, value.to_owned()))
}

fn error_messages(error: &SnippetError) -> Vec<String> {
    match error {
        SnippetError::InvalidDocument { problems, .. } => problems
            .iter()
            .map(|problem| {
                let id = problem
                    .snippet_id
                    .as_deref()
                    .map_or_else(String::new, |id| format!("{id}: "));
                let offset = problem
                    .offset
                    .map_or_else(String::new, |offset| format!(" at byte {offset}"));
                format!("{id}{}{offset}: {}", problem.field, problem.message)
            })
            .collect(),
        _ => vec![error.to_string()],
    }
}

fn report_snippet_input(context: &Context, error: &SnippetError) -> Exit {
    for message in error_messages(error) {
        context.output.line(format!("  {message}"));
    }
    Exit::UserInput
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn placeholder_values_split_only_once() {
        assert_eq!(parse_value("2=a=b").unwrap(), (2, "a=b".to_owned()));
        assert!(parse_value("nope").is_err());
    }

    #[test]
    fn mode_and_scope_names_are_wire_stable() {
        assert_eq!(enum_name(SnippetMode::TopLevel), "top-level");
        assert_eq!(scope_name(SnippetScope::Workspace), "workspace");
    }
}
