// SPDX-License-Identifier: GPL-3.0-or-later

//! `lilyforge search` — the headless equivalent of the IDE's workspace search/replace: regex or
//! literal search across a project's own indexed files, with an optional apply-and-undo replace.
//! Independently re-implemented against `regex` directly rather than depending on `lilyls`, per
//! this crate's established CLI/bridge duplication convention (`cmd::grob::build_static_analysis`,
//! `cmd::project::metadata` are the precedent) — this crate's own `Command`/`Project` types differ
//! from `lilyls::LanguageServer`'s private workspace just as they always have for every other
//! command here.
//!
//! `PATTERN [PATH]`, in that order, mirrors `ripgrep`'s own well-known convention (`rg PATTERN
//! [PATH]`) rather than this crate's usual `PATH` positional plus flags — a search command's own
//! users already know that shape.
//!
//! # `--apply`/`--undo`: a per-file backup, not a session-state file
//!
//! `--replace TEXT --apply` writes each changed file with a sibling `<file>~` backup holding its
//! exact pre-replace bytes — the same convention `lilybuild::version::apply_conversion`'s own
//! `convert-ly -e` backup already uses (`cmd::convert`'s `--apply`), rather than inventing a
//! second, JSON-based undo-history mechanism. `--undo` restores every such backup found under
//! `PATH` and removes it. This crate has no long-running session the way `apps/lilyforge`'s own
//! `project/undo-replace` does (`crates/lilybridge/src/handlers.rs`'s `LiveProject::pending_undo`)
//! — a file on disk is this process's only way to remember anything between two invocations.

use std::collections::BTreeMap;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use camino::Utf8PathBuf;
use clap::Args;
use lilycore::text::Text;
use lilycore::vfs::{CaseSensitivity, OsFileSystem, Vfs, VfsPath};
use lilyproject::model::{FileRole, OpenOptions, Project};

use crate::ctx::Context;
use crate::exit::Exit;
use crate::json::{SearchMatchSummary, SearchResponse, SearchUndoResponse};
use crate::output::Output;

/// The suffix a `--replace --apply` backup is written with — matches
/// `lilybuild::version::apply_conversion`'s own `.ly~` convention (a bare `~`, not `.bak`).
const BACKUP_SUFFIX: &str = "~";

/// Arguments for `search`.
// Four independent CLI flags (`regex`, `case_sensitive`, `apply`, `undo`), not four bits of one
// state machine — `clippy::struct_excessive_bools` is aimed at the latter, matching
// `cmd::build::BuildArgs`'s own precedent.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Args)]
pub(crate) struct SearchArgs {
    /// The pattern to search for. Not needed with `--undo`.
    #[arg(value_name = "PATTERN")]
    pattern: Option<String>,
    /// The project root, or a single file. Defaults to the current directory.
    #[arg(value_name = "PATH")]
    path: Option<Utf8PathBuf>,
    /// Treat `PATTERN` as a regular expression (`regex` crate syntax) rather than a literal
    /// string.
    #[arg(long)]
    regex: bool,
    /// Match case-sensitively. Defaults to case-insensitive, matching the IDE's own default.
    #[arg(long)]
    case_sensitive: bool,
    /// Replace every match with this text. Without `--apply`, only previews what would change.
    #[arg(long, value_name = "TEXT")]
    replace: Option<String>,
    /// Actually write the replacement `--replace` describes. Refused without `--replace`.
    #[arg(long)]
    apply: bool,
    /// Restore every file a previous `--replace --apply` backed up under `PATH`, undoing it.
    #[arg(long, conflicts_with_all = ["regex", "case_sensitive", "replace", "apply"])]
    undo: bool,
}

/// Run `search`.
///
/// # Errors
///
/// Whatever opening the project reports, an unrecognised `--regex` pattern, or `--apply` without
/// `--replace`.
pub(crate) fn run(context: &mut Context, args: &SearchArgs) -> Result<Exit> {
    if args.undo {
        // `--undo` needs no `PATTERN`, so the one positional a caller gives (`lilyforge search
        // --undo PATH`) lands in `pattern`'s slot, not `path`'s — clap fills positionals in
        // declaration order regardless of which flags surround them.
        let path = args
            .path
            .as_deref()
            .or(args.pattern.as_deref().map(camino::Utf8Path::new));
        return undo(context, path);
    }
    let Some(pattern) = args.pattern.as_deref() else {
        anyhow::bail!("PATTERN is required unless --undo is given");
    };
    if args.apply && args.replace.is_none() {
        anyhow::bail!("--apply needs --replace");
    }

    let root = resolve_path(args.path.as_deref())?;
    let mut vfs = Vfs::new(
        Arc::new(OsFileSystem),
        CaseSensitivity::default_for_platform(),
    );
    let open_options = OpenOptions {
        scan_content: true,
        ..OpenOptions::default()
    };
    let (project, _diagnostics) = Project::open(&root, &mut vfs, &open_options, &context.token)
        .context("cannot open the project")?;

    let literal = if args.regex {
        pattern.to_owned()
    } else {
        regex::escape(pattern)
    };
    let matcher = regex::RegexBuilder::new(&literal)
        .case_insensitive(!args.case_sensitive)
        .build()
        .with_context(|| format!("`{pattern}` is not a valid regular expression"))?;

    let mut found_matches = Vec::new();
    let mut files_changed = Vec::new();
    for file in searchable_files(&project) {
        let Ok(source) = std::fs::read_to_string(file.path.as_std_path()) else {
            continue; // not UTF-8, or unreadable — silently skipped, like `check`'s own scan.
        };
        let Ok(text) = Text::from_str(&source) else {
            continue;
        };

        let mut file_matches = Vec::new();
        for line in 0..text.line_index().line_count() {
            let Some(line_range) = text.line_index().line_range(line) else {
                continue;
            };
            let Some(line_text) = text.slice(line_range) else {
                continue;
            };
            for found in matcher.find_iter(&line_text) {
                found_matches.push(SearchMatchSummary {
                    file: file.path.to_string(),
                    line: line + 1,
                    column: char_column(&line_text, found.start()),
                    line_text: line_text.clone(),
                });
                file_matches.push((line_range, found.start(), found.end()));
            }
        }

        if let Some(replacement) = &args.replace {
            if file_matches.is_empty() {
                continue;
            }
            let mut updated = text.to_string();
            // Applied from the end of the file backwards so an earlier splice never shifts a
            // later match's already-resolved offset.
            file_matches.sort_by(|a, b| b.0.start().cmp(&a.0.start()));
            for (line_range, start, end) in file_matches {
                let absolute_start = line_range.start().to_usize() + start;
                let absolute_end = line_range.start().to_usize() + end;
                updated.replace_range(absolute_start..absolute_end, replacement);
            }

            if args.apply {
                let backup_path = VfsPath::new(format!("{}{BACKUP_SUFFIX}", file.path))
                    .context("cannot name the backup file")?;
                std::fs::write(backup_path.as_std_path(), &source)
                    .with_context(|| format!("cannot write backup for {}", file.path))?;
                std::fs::write(file.path.as_std_path(), &updated)
                    .with_context(|| format!("cannot write {}", file.path))?;
            }
            files_changed.push(file.path.to_string());
        }
    }

    let truncated = false; // this crate has no live results panel to protect from an unbounded list.
    let response = SearchResponse {
        root: project.root().to_string(),
        pattern: pattern.to_owned(),
        regex: args.regex,
        case_sensitive: args.case_sensitive,
        matches: found_matches,
        truncated,
        files_changed: args.replace.as_ref().map(|_| files_changed),
        applied: args.apply,
    };

    let output = &context.output;
    output.json(&response)?;
    render_human(output, &response);

    Ok(Exit::Success)
}

fn undo(context: &mut Context, path: Option<&camino::Utf8Path>) -> Result<Exit> {
    let root = resolve_path(path)?;
    let mut vfs = Vfs::new(
        Arc::new(OsFileSystem),
        CaseSensitivity::default_for_platform(),
    );
    let open_options = OpenOptions {
        scan_content: true,
        ..OpenOptions::default()
    };
    let (project, _diagnostics) = Project::open(&root, &mut vfs, &open_options, &context.token)
        .context("cannot open the project")?;

    let mut files_restored = Vec::new();
    for file in searchable_files(&project) {
        let backup_path = VfsPath::new(format!("{}{BACKUP_SUFFIX}", file.path))
            .context("cannot name the backup file")?;
        if !backup_path.as_std_path().is_file() {
            continue;
        }
        let backup_bytes = std::fs::read(backup_path.as_std_path())
            .with_context(|| format!("cannot read backup for {}", file.path))?;
        std::fs::write(file.path.as_std_path(), &backup_bytes)
            .with_context(|| format!("cannot restore {}", file.path))?;
        std::fs::remove_file(backup_path.as_std_path())
            .with_context(|| format!("cannot remove backup for {}", file.path))?;
        files_restored.push(file.path.to_string());
    }

    let response = SearchUndoResponse {
        root: project.root().to_string(),
        files_restored,
    };
    let output = &context.output;
    output.json(&response)?;
    if response.files_restored.is_empty() {
        output.heading("nothing to undo");
    } else {
        output.heading(format!(
            "restored {} file(s)",
            response.files_restored.len()
        ));
        for file in &response.files_restored {
            output.line(format!("  {file}"));
        }
    }

    Ok(Exit::Success)
}

/// Every file worth searching text in — the same role filter `cmd::check` uses, since a search
/// pattern means nothing against `FileRole::Output`/`FileRole::Excluded`/binary `FileRole::Asset`
/// content.
fn searchable_files(project: &Project) -> impl Iterator<Item = &lilyproject::model::ProjectFile> {
    project.index().files().filter(|file| {
        matches!(
            file.role,
            FileRole::Score | FileRole::Included | FileRole::Standalone
        )
    })
}

/// `byte_offset`'s 1-based column within `line`, counted in Unicode scalar values — this crate's
/// own `--json` output has no Monaco on the other end to require UTF-16, unlike
/// `crates/lilybridge`'s own `project/replace-in-files`.
fn char_column(line: &str, byte_offset: usize) -> usize {
    line.get(..byte_offset)
        .map_or(1, |prefix| prefix.chars().count() + 1)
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

fn render_human(output: &Output, response: &SearchResponse) {
    if response.matches.is_empty() {
        output.heading("no matches");
        return;
    }

    let mut by_file: BTreeMap<&str, Vec<&SearchMatchSummary>> = BTreeMap::new();
    for found in &response.matches {
        by_file.entry(&found.file).or_default().push(found);
    }
    for (file, found) in by_file {
        output.heading(file);
        for m in found {
            output.line(format!("  {}:{}  {}", m.line, m.column, m.line_text.trim()));
        }
        output.blank();
    }
    output.field(14, "matches", response.matches.len().to_string());
    if let Some(files_changed) = &response.files_changed {
        output.field(
            14,
            if response.applied {
                "replaced in"
            } else {
                "would replace in"
            },
            format!("{} file(s)", files_changed.len()),
        );
    }
}
