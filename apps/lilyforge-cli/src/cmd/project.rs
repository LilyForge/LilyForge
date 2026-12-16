// SPDX-License-Identifier: GPL-3.0-or-later

//! `lilyforge project` — the project domain model, headlessly.

use std::collections::BTreeMap;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use camino::Utf8PathBuf;
use clap::{Args, Subcommand};
use lilycore::vfs::{CaseSensitivity, FileSystem as _, OsFileSystem, Vfs, VfsPath};
use lilyparse::ast::{self, AstNode as _};
use lilyparse::builtins::{BuiltinDb, BuiltinDbVersion};
use lilyparse::db::AnalysisHost;
use lilyparse::semantic::context_tree::Nesting;
use lilyparse::semantic::ContextTree;
use lilyparse::syntax::SyntaxElement;
use lilyproject::include::CompilationUnit;
use lilyproject::model::{EntryPointOrigin, FileRole, OpenOptions, Project};
use lilyproject::template::{self, TemplateVars};
use lilyproject::vcs::{self, VcsStatus};

use crate::ctx::Context;
use crate::exit::Exit;
use crate::json::{
    BookMetadataSummary, BookPartMetadataSummary, ContextNodeSummary, ContextTreeSummary,
    EntryPointSummary, FileRoleCount, HeaderFieldSummary, ProjectFileSummary, ProjectFilesResponse,
    ProjectIncludesResponse, ProjectInfoResponse, ProjectInitResponse, ProjectMetadataResponse,
    ProjectNewResponse, ProjectTemplatesResponse, ScoreMetadataSummary, TemplateSummary,
    UnresolvedSummary, VcsSummary,
};
use crate::output::Style;

mod generate;

/// The `project` group.
#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Write a `lilyforge.toml` for an existing directory, inferring what it can.
    Init(InitArgs),
    /// Instantiate a template into a new directory.
    New(NewArgs),
    /// Show the resolved project: manifest, entry points, toolchain, VCS status.
    Info(PathArgs),
    /// List the file index.
    Files(FilesArgs),
    /// Show the include graph.
    Includes(IncludesArgs),
    /// List the available templates.
    Templates,
    /// Generate a multi-file score and parts project from an instrumentation specification or a
    /// preset (`docs/PROJECT-GENERATION.md`).
    Generate(generate::GenerateArgs),
    /// List the instrument catalogue and the presets `generate` starts from.
    Instruments,
    /// Explore one file's header/book/score structure and inferred context hierarchy (the headless
    /// equivalent of the IDE's `project/metadata`).
    Metadata(MetadataArgs),
}

/// A path shared by several subcommands, defaulting to the current directory.
#[derive(Debug, Args)]
pub(crate) struct PathArgs {
    /// The project root. Defaults to the current directory.
    #[arg(value_name = "PATH")]
    pub(crate) path: Option<Utf8PathBuf>,
}

/// Arguments for `project init`.
#[derive(Debug, Args)]
pub(crate) struct InitArgs {
    /// The project root. Defaults to the current directory.
    #[arg(value_name = "PATH")]
    path: Option<Utf8PathBuf>,
    /// Overwrite an existing `lilyforge.toml`.
    #[arg(long)]
    force: bool,
    /// Print what would be written without writing it.
    #[arg(long)]
    dry_run: bool,
}

/// Arguments for `project new`.
#[derive(Debug, Args)]
pub(crate) struct NewArgs {
    /// Where to create the project. Must not already exist as a non-empty directory.
    #[arg(value_name = "PATH")]
    path: Utf8PathBuf,
    /// The template to instantiate.
    #[arg(long, value_name = "ID")]
    template: String,
    /// `{{title}}`.
    #[arg(long)]
    title: Option<String>,
    /// `{{composer}}`.
    #[arg(long)]
    composer: Option<String>,
    /// `{{instrument}}` — only the `solo` template uses this.
    #[arg(long)]
    instrument: Option<String>,
}

/// Arguments for `project files`.
#[derive(Debug, Args)]
pub(crate) struct FilesArgs {
    /// The project root. Defaults to the current directory.
    #[arg(value_name = "PATH")]
    path: Option<Utf8PathBuf>,
    /// Show only files with this role: `score`, `included`, `standalone`, `output`, `asset`,
    /// `excluded`.
    #[arg(long, value_name = "ROLE")]
    role: Option<String>,
    /// Include excluded files, which are omitted by default.
    #[arg(long)]
    include_excluded: bool,
}

/// Arguments for `project includes`.
#[derive(Debug, Args)]
pub(crate) struct IncludesArgs {
    /// The project root. Defaults to the current directory.
    #[arg(value_name = "PATH")]
    path: Option<Utf8PathBuf>,
    /// Which entry point to build the compilation unit from. Defaults to the project's default.
    #[arg(long, value_name = "PATH")]
    entry: Option<Utf8PathBuf>,
    /// Draw the include hierarchy rather than the flat compilation unit. Human output only.
    #[arg(long, conflicts_with = "flat")]
    tree: bool,
    /// List the flat compilation unit. The default.
    #[arg(long)]
    flat: bool,
}

/// Arguments for `project metadata`.
#[derive(Debug, Args)]
pub(crate) struct MetadataArgs {
    /// The `.ly` source file to explore.
    #[arg(value_name = "FILE")]
    file: Utf8PathBuf,
}

/// Run a `project` subcommand.
///
/// # Errors
///
/// Whatever opening or writing the project reports.
pub(crate) fn run(context: &mut Context, command: &Command) -> Result<Exit> {
    match command {
        Command::Init(args) => init(context, args),
        Command::New(args) => new(context, args),
        Command::Info(args) => info(context, args.path.as_deref()),
        Command::Files(args) => files(context, args),
        Command::Includes(args) => includes(context, args),
        Command::Templates => templates(context),
        Command::Generate(args) => generate::run(context, args),
        Command::Instruments => generate::instruments(context),
        Command::Metadata(args) => metadata(context, args),
    }
}

/// Resolve the path argument to an absolute [`VfsPath`], defaulting to the current directory and
/// joining a relative one against it — a user types `lilyforge project info ../other`, not an
/// absolute path.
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

/// Open a project at `path`, with content scanning on, using a fresh [`Vfs`] over the real
/// filesystem. The registry is discovered so that the data tree of the newest toolchain can be
/// used to resolve `\include`s reaching the LilyPond data tree — an approximation of "the
/// toolchain that satisfies the manifest's requirement", which is only known after the manifest
/// itself has been read; see `docs/PROJECTS.md`'s deviations for why.
fn open_for_read(context: &mut Context, path: Option<&camino::Utf8Path>) -> Result<(Project, Vfs)> {
    let root = resolve_path(path)?;
    let mut vfs = Vfs::new(
        Arc::new(OsFileSystem),
        CaseSensitivity::default_for_platform(),
    );
    let datadir = context
        .registry()
        .ok()
        .and_then(|registry| registry.default())
        .map(|toolchain| toolchain.datadir().clone());

    let opts = OpenOptions {
        scan_content: true,
        datadir,
        ..OpenOptions::default()
    };
    let (project, _diagnostics) = Project::open(&root, &mut vfs, &opts, &context.token)?;
    Ok((project, vfs))
}

fn init(context: &mut Context, args: &InitArgs) -> Result<Exit> {
    let root = resolve_path(args.path.as_deref())?;
    let manifest_path = root.join(lilyproject::manifest::MANIFEST_FILE_NAME)?;
    let filesystem = OsFileSystem;

    if filesystem.exists(&manifest_path) && !args.force && !args.dry_run {
        anyhow::bail!("{manifest_path} already exists; pass --force to overwrite it");
    }

    let dir_name = root.file_name().unwrap_or("project").to_owned();
    let manifest = lilyproject::manifest::Manifest::synthesise(&dir_name);
    let manifest_text = manifest.write(None)?;

    let written = if args.dry_run {
        false
    } else {
        std::fs::write(manifest_path.as_std_path(), &manifest_text)
            .with_context(|| format!("cannot write {manifest_path}"))?;
        true
    };

    let response = ProjectInitResponse {
        root: root.to_string(),
        path: manifest_path.to_string(),
        written,
        dry_run_content: args.dry_run.then(|| manifest_text.clone()),
    };

    let output = &context.output;
    output.json(&response)?;
    if args.dry_run {
        output.heading(format!("Would write {manifest_path}:"));
        output.line(&manifest_text);
    } else {
        output.line(format!("Wrote {manifest_path}"));
    }

    Ok(Exit::Success)
}

fn new(context: &mut Context, args: &NewArgs) -> Result<Exit> {
    let root = resolve_path(Some(&args.path))?;
    let vars = TemplateVars {
        title: args.title.clone(),
        composer: args.composer.clone(),
        instrument: args.instrument.clone(),
    };

    let written = match template::instantiate(&args.template, &root, &vars) {
        Ok(written) => written,
        Err(lilyproject::ProjectError::TemplateNotFound { id }) => {
            context.output.note(format!(
                "no template named `{id}`; run `lilyforge project templates` to list them"
            ));
            context.output.advice(Exit::UserInput, "unknown template");
            let response = ProjectNewResponse {
                root: root.to_string(),
                template: id,
                files: Vec::new(),
            };
            context.output.json(&response)?;
            return Ok(Exit::UserInput);
        }
        Err(error) => return Err(error.into()),
    };

    let response = ProjectNewResponse {
        root: root.to_string(),
        template: args.template.clone(),
        files: written.iter().map(ToString::to_string).collect(),
    };

    let output = &context.output;
    output.json(&response)?;
    output.line(format!(
        "Instantiated `{}` into {} ({} file(s)).",
        response.template,
        response.root,
        response.files.len()
    ));

    Ok(Exit::Success)
}

fn info(context: &mut Context, path: Option<&camino::Utf8Path>) -> Result<Exit> {
    let (project, _vfs) = open_for_read(context, path)?;

    let satisfying_toolchain = context
        .registry()
        .ok()
        .and_then(|registry| registry.select(&project.toolchain_requirement()))
        .map(|toolchain| toolchain.version().to_string());
    let vcs_status = vcs::vcs_status(project.root(), &context.token);
    let response = build_info_response(&project, satisfying_toolchain, &vcs_status);

    let output = &context.output;
    output.json(&response)?;
    render_info(output, &response);

    Ok(Exit::Success)
}

/// Build the `project info` response. Split out from [`info`] so that neither this nor
/// [`render_info`] individually grows past the line-count lint's budget.
fn build_info_response(
    project: &Project,
    satisfying_toolchain: Option<String>,
    vcs_status: &VcsStatus,
) -> ProjectInfoResponse {
    let mut counts: BTreeMap<&'static str, usize> = BTreeMap::new();
    for file in project.index().files() {
        *counts.entry(role_name(file.role)).or_insert(0) += 1;
    }
    let file_counts = counts
        .into_iter()
        .map(|(role, count)| FileRoleCount {
            role: role.to_owned(),
            count,
        })
        .collect();

    let default_entry = project.default_entry_point().map(|entry| entry.file);
    let entry_points = project
        .entry_points()
        .iter()
        .map(|entry| EntryPointSummary {
            path: project
                .index()
                .by_id(entry.file)
                .map(|file| file.path.to_string())
                .unwrap_or_default(),
            name: entry.name.clone(),
            origin: match entry.origin {
                EntryPointOrigin::Declared => "declared".to_owned(),
                EntryPointOrigin::Inferred => "inferred".to_owned(),
            },
            rank: entry.rank,
            default: Some(entry.file) == default_entry,
        })
        .collect();

    ProjectInfoResponse {
        root: project.root().to_string(),
        name: project.manifest().name().to_owned(),
        manifest_origin: if project.manifest().is_synthetic() {
            "synthetic".to_owned()
        } else {
            "real".to_owned()
        },
        manifest_diagnostics: 0,
        lilypond_requirement: project.toolchain_requirement().to_string(),
        satisfying_toolchain,
        file_counts,
        entry_points,
        output_dir: project.output_dir().to_string(),
        vcs: vcs_summary(vcs_status),
    }
}

/// The human rendering of `project info`.
fn render_info(output: &crate::output::Output, response: &ProjectInfoResponse) {
    output.heading(format!("{} ({})", response.name, response.manifest_origin));
    output.field(20, "root", &response.root);
    output.field(20, "lilypond", &response.lilypond_requirement);
    if let Some(toolchain) = &response.satisfying_toolchain {
        output.field(20, "satisfied by", toolchain);
    }
    output.field(20, "output dir", &response.output_dir);
    output.blank();
    output.heading("Files by role");
    for count in &response.file_counts {
        output.field(20, &count.role, count.count.to_string());
    }
    output.blank();
    output.heading("Entry points");
    if response.entry_points.is_empty() {
        output.line("  (none — a library of included files)");
    }
    for entry in &response.entry_points {
        let marker = if entry.default { "*" } else { " " };
        output.line(format!(
            "{marker} {} {} [{}, rank {}]",
            entry.name, entry.path, entry.origin, entry.rank
        ));
    }
    output.blank();
    output.heading("Version control");
    if response.vcs.available {
        output.field(
            20,
            "branch",
            response.vcs.branch.as_deref().unwrap_or("(detached)"),
        );
        output.field(20, "head", response.vcs.head.as_deref().unwrap_or("(none)"));
        output.field(20, "dirty", response.vcs.dirty.unwrap_or(false).to_string());
    } else {
        output.field(
            20,
            "status",
            response.vcs.reason.as_deref().unwrap_or("unavailable"),
        );
    }
}

fn vcs_summary(status: &VcsStatus) -> VcsSummary {
    match status {
        VcsStatus::Unavailable { reason } => VcsSummary {
            available: false,
            reason: Some(reason.clone()),
            branch: None,
            head: None,
            dirty: None,
        },
        VcsStatus::Repository(repository) => VcsSummary {
            available: true,
            reason: None,
            branch: repository.branch.clone(),
            head: repository.head_short_id.clone(),
            dirty: Some(repository.dirty),
        },
    }
}

fn role_name(role: FileRole) -> &'static str {
    match role {
        FileRole::Score => "score",
        FileRole::Included => "included",
        FileRole::Standalone => "standalone",
        FileRole::Output => "output",
        FileRole::Asset => "asset",
        FileRole::Excluded => "excluded",
    }
}

fn parse_role(name: &str) -> Result<FileRole> {
    match name {
        "score" => Ok(FileRole::Score),
        "included" => Ok(FileRole::Included),
        "standalone" => Ok(FileRole::Standalone),
        "output" => Ok(FileRole::Output),
        "asset" => Ok(FileRole::Asset),
        "excluded" => Ok(FileRole::Excluded),
        other => anyhow::bail!(
            "`{other}` is not a role; expected one of: score, included, standalone, output, asset, excluded"
        ),
    }
}

fn files(context: &mut Context, args: &FilesArgs) -> Result<Exit> {
    let (project, _vfs) = open_for_read(context, args.path.as_deref())?;
    let wanted_role = args.role.as_deref().map(parse_role).transpose()?;

    let mut files: Vec<ProjectFileSummary> = project
        .index()
        .files()
        .filter(|file| wanted_role.is_none_or(|role| file.role == role))
        .filter(|file| args.include_excluded || file.role != FileRole::Excluded)
        .map(|file| ProjectFileSummary {
            path: file.path.to_string(),
            role: role_name(file.role).to_owned(),
            is_entry_point: file.is_entry_point,
            is_included: file.is_included,
            size: file.size,
        })
        .collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));

    let response = ProjectFilesResponse {
        root: project.root().to_string(),
        files,
    };

    let output = &context.output;
    output.json(&response)?;
    output.heading(format!("{} file(s)", response.files.len()));
    for file in &response.files {
        let flags = match (file.is_entry_point, file.is_included) {
            (true, true) => " [entry, included]",
            (true, false) => " [entry]",
            (false, true) => " [included]",
            (false, false) => "",
        };
        output.line(format!("  {:<11} {}{}", file.role, file.path, flags));
    }

    Ok(Exit::Success)
}

fn includes(context: &mut Context, args: &IncludesArgs) -> Result<Exit> {
    let (project, _vfs) = open_for_read(context, args.path.as_deref())?;

    let entry_id = match &args.entry {
        Some(relative) => project
            .index()
            .files()
            .find(|file| file.path.as_str().ends_with(relative.as_str()))
            .map(|file| file.id)
            .ok_or_else(|| anyhow::anyhow!("no file matching `{relative}` in this project"))?,
        None => project
            .default_entry_point()
            .map(|entry| entry.file)
            .ok_or_else(|| anyhow::anyhow!("this project has no entry point; pass --entry"))?,
    };

    let Some(unit) = project.compilation_unit(entry_id) else {
        anyhow::bail!("that entry point is not part of this project");
    };

    let response = to_includes_response(&project, &unit);
    let output = &context.output;
    output.json(&response)?;

    if args.tree {
        output.heading(format!("Include tree from {}", response.entry));
        print_tree(
            context,
            &project,
            entry_id,
            0,
            &mut std::collections::HashSet::new(),
        );
    } else {
        output.heading(format!(
            "Compilation unit for {} ({} file(s))",
            response.entry,
            response.files.len()
        ));
        for path in &response.files {
            output.line(format!("  {path}"));
        }
    }

    if !response.system_includes.is_empty() {
        output.blank();
        output.heading("Resolved into the LilyPond data tree");
        for path in &response.system_includes {
            output.line(format!("  {path}"));
        }
    }

    if !response.unresolved.is_empty() {
        output.blank();
        output.heading(output.styled(Style::Yellow, "Unresolved"));
        for unresolved in &response.unresolved {
            output.line(format!(
                "  {} includes `{}`, searched:",
                unresolved.from, unresolved.spelling
            ));
            for searched in &unresolved.searched {
                output.line(format!("    {searched}"));
            }
        }
    }

    Ok(Exit::Success)
}

fn to_includes_response(project: &Project, unit: &CompilationUnit) -> ProjectIncludesResponse {
    let path_of = |id| {
        project
            .index()
            .by_id(id)
            .map(|file| file.path.to_string())
            .unwrap_or_default()
    };

    ProjectIncludesResponse {
        root: project.root().to_string(),
        entry: path_of(unit.entry),
        files: unit.files.iter().map(|&id| path_of(id)).collect(),
        system_includes: unit
            .system_includes
            .iter()
            .map(ToString::to_string)
            .collect(),
        unresolved: unit
            .unresolved
            .iter()
            .map(|entry| UnresolvedSummary {
                from: path_of(entry.from),
                spelling: entry.site.spelling.clone(),
                searched: entry.searched.iter().map(ToString::to_string).collect(),
            })
            .collect(),
    }
}

fn print_tree(
    context: &Context,
    project: &Project,
    file: lilyproject::model::ProjectFileId,
    depth: usize,
    seen: &mut std::collections::HashSet<lilyproject::model::ProjectFileId>,
) {
    let Some(current) = project.index().by_id(file) else {
        return;
    };
    let indent = "  ".repeat(depth);
    let marker = if seen.contains(&file) {
        " (already shown)"
    } else {
        ""
    };
    context
        .output
        .line(format!("{indent}{}{marker}", current.path));
    if !seen.insert(file) {
        return;
    }
    for edge in project.index().include_graph().includes_of(file) {
        print_tree(context, project, edge.to, depth + 1, seen);
    }
}

/// `"2.26.0"` -> a [`BuiltinDbVersion`], for building the context tree against the file's own
/// declared `\version`. `None` for anything this crate cannot parse — degrades to no context
/// tree, never a panic or a tree built against a guessed version.
fn parse_builtin_version(text: &str) -> Option<BuiltinDbVersion> {
    let mut parts = text.splitn(3, '.');
    let major: u16 = parts.next()?.parse().ok()?;
    let minor: u16 = parts.next()?.parse().ok()?;
    let patch: u16 = parts.next().unwrap_or("0").parse().unwrap_or(0);
    Some(BuiltinDbVersion::new(major, minor, patch))
}

/// The exact source text a [`SyntaxElement`] covers — mirrors
/// `crates/lilybridge/src/dto/metadata.rs`'s own `element_text`, independently, per this crate's
/// established convention of re-implementing bridge projections rather than sharing code with
/// `lilybridge` (see `build_static_analysis` in `cmd/grob.rs` for the precedent).
fn element_text(element: &SyntaxElement) -> String {
    match element {
        SyntaxElement::Node(node) => node.text(),
        SyntaxElement::Token(token) => token.text().to_owned(),
    }
}

/// Project every [`ast::Assignment`] a `fields()` iterator yields into [`HeaderFieldSummary`]s,
/// in source order.
fn project_fields(fields: impl Iterator<Item = ast::Assignment>) -> Vec<HeaderFieldSummary> {
    fields
        .filter_map(|assignment| {
            let name = assignment.name()?.text().to_owned();
            let value = assignment
                .value()
                .map(|value| element_text(&value))
                .unwrap_or_default();
            Some(HeaderFieldSummary { name, value })
        })
        .collect()
}

fn score_metadata(score: &ast::Score) -> ScoreMetadataSummary {
    ScoreMetadataSummary {
        header: score
            .header()
            .map(|header| project_fields(header.fields()))
            .unwrap_or_default(),
        paper: score
            .paper()
            .map(|paper| project_fields(paper.fields()))
            .unwrap_or_default(),
        layout: score
            .layout()
            .map(|layout| project_fields(layout.fields()))
            .unwrap_or_default(),
    }
}

fn book_part_metadata(part: &ast::BookPart) -> BookPartMetadataSummary {
    BookPartMetadataSummary {
        header: part
            .header()
            .map(|header| project_fields(header.fields()))
            .unwrap_or_default(),
        paper: part
            .paper()
            .map(|paper| project_fields(paper.fields()))
            .unwrap_or_default(),
        layout: part
            .layout()
            .map(|layout| project_fields(layout.fields()))
            .unwrap_or_default(),
        scores: part.scores().map(|score| score_metadata(&score)).collect(),
    }
}

fn book_metadata(book: &ast::Book) -> BookMetadataSummary {
    BookMetadataSummary {
        header: book
            .header()
            .map(|header| project_fields(header.fields()))
            .unwrap_or_default(),
        paper: book
            .paper()
            .map(|paper| project_fields(paper.fields()))
            .unwrap_or_default(),
        layout: book
            .layout()
            .map(|layout| project_fields(layout.fields()))
            .unwrap_or_default(),
        book_parts: book
            .book_parts()
            .map(|part| book_part_metadata(&part))
            .collect(),
        scores: book.scores().map(|score| score_metadata(&score)).collect(),
    }
}

fn metadata(context: &mut Context, args: &MetadataArgs) -> Result<Exit> {
    let path = resolve_path(Some(&args.file))?;
    let source_text = std::fs::read_to_string(path.as_std_path())
        .with_context(|| format!("cannot read {path}"))?;
    let text = lilycore::text::Text::from_str(&source_text)
        .with_context(|| format!("{path} is not readable as text"))?;

    let mut vfs = Vfs::new(
        Arc::new(OsFileSystem),
        CaseSensitivity::default_for_platform(),
    );
    let file_id = vfs.file_id(&path);

    let mut host = AnalysisHost::new();
    host.set_file_text(file_id, text.clone());
    let snapshot = host.snapshot();
    let Some(parse) = snapshot.parse(file_id, &context.token) else {
        context
            .output
            .note(format!("{path} could not be parsed at all"));
        context.output.advice(Exit::UserInput, "unparseable file");
        context.output.json(&ProjectMetadataResponse {
            file_assignments: Vec::new(),
            books: Vec::new(),
            top_level_scores: Vec::new(),
            context_tree: None,
        })?;
        return Ok(Exit::UserInput);
    };
    let Some(root) = ast::SourceFile::cast(parse.syntax()) else {
        context
            .output
            .note(format!("{path} did not parse as a LilyPond source file"));
        context.output.advice(Exit::UserInput, "unparseable file");
        context.output.json(&ProjectMetadataResponse {
            file_assignments: Vec::new(),
            books: Vec::new(),
            top_level_scores: Vec::new(),
            context_tree: None,
        })?;
        return Ok(Exit::UserInput);
    };

    // The context tree needs a real `BuiltinDb`, which needs the file's own declared `\version`
    // — never guessed or defaulted to a version the file did not actually declare. No
    // `BuiltinDb` for that version (or no `\version` at all) is an honest absent tree.
    let context_tree = root
        .version()
        .and_then(|directive| directive.version())
        .map(|version| version.value())
        .and_then(|version| parse_builtin_version(&version))
        .and_then(BuiltinDb::for_version)
        .map(|builtin_db| {
            let tree = ContextTree::build(root.syntax(), builtin_db);
            ContextTreeSummary {
                nodes: tree
                    .nodes
                    .iter()
                    .map(|node| {
                        let position = text.line_index().offset_to_line_col(
                            node.span.start(),
                            lilycore::text::PositionEncoding::Utf32,
                        );
                        ContextNodeSummary {
                            context_type: node.context_type.clone(),
                            name: node.name.clone(),
                            line: position.map(|line_col| line_col.line as usize + 1),
                            column: position.map(|line_col| line_col.col as usize + 1),
                            parent: node.parent,
                            nesting: match &node.nesting {
                                Nesting::NoParentToCheck => "no-parent-to-check".to_owned(),
                                Nesting::Accepted => "accepted".to_owned(),
                                Nesting::Unexpected => "unexpected".to_owned(),
                                Nesting::UnknownContextType(context_type) => {
                                    format!("unknown-context-type: {context_type}")
                                }
                                Nesting::ParentTypeUnknown(context_type) => {
                                    format!("parent-type-unknown: {context_type}")
                                }
                            },
                        }
                    })
                    .collect(),
            }
        });

    let response = ProjectMetadataResponse {
        file_assignments: project_fields(root.assignments()),
        books: root.books().map(|book| book_metadata(&book)).collect(),
        top_level_scores: root.scores().map(|score| score_metadata(&score)).collect(),
        context_tree,
    };

    let output = &context.output;
    output.json(&response)?;
    output.line(format!(
        "{} file-level field(s), {} book(s), {} top-level score(s){}",
        response.file_assignments.len(),
        response.books.len(),
        response.top_level_scores.len(),
        response.context_tree.as_ref().map_or_else(
            || ", no context tree (unrecognised or missing \\version)".to_owned(),
            |tree| format!(", {} context node(s)", tree.nodes.len())
        )
    ));

    Ok(Exit::Success)
}

fn templates(context: &mut Context) -> Result<Exit> {
    let response = ProjectTemplatesResponse {
        templates: template::templates()
            .iter()
            .map(|template| TemplateSummary {
                id: template.id.to_owned(),
                name: template.name.to_owned(),
                description: template.description.to_owned(),
            })
            .collect(),
    };

    let output = &context.output;
    output.json(&response)?;
    for template in &response.templates {
        output.line(format!(
            "{:<12} {} — {}",
            template.id, template.name, template.description
        ));
    }

    Ok(Exit::Success)
}
