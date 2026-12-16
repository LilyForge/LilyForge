// SPDX-License-Identifier: MIT OR Apache-2.0

//! The workspace walk. Lists a project root, respecting `.gitignore` and `files.exclude`, bounded
//! and cancellable, without ever touching the content of a file.
//!
//! This module works against [`FileSystem`] rather than [`ignore::WalkBuilder`]'s own disk-bound
//! walker, on purpose: `docs/CONVENTIONS.md`'s testing rule requires every unit test to run
//! against [`lilycore::vfs::MemoryFileSystem`], and `ignore`'s walker reads real directories. What
//! is reused from `ignore` is its `.gitignore` **pattern engine**
//! ([`ignore::gitignore::Gitignore`]) — the part that is genuinely easy to get subtly wrong — fed
//! from lines read through [`FileSystem::read`] rather than from a path on disk, so the same
//! matcher construction works identically over an in-memory tree.

use std::collections::VecDeque;
use std::time::SystemTime;

use ignore::gitignore::{Gitignore, GitignoreBuilder};
use lilycore::cancel::CancellationToken;
use lilycore::diagnostic::{CodeProducer, Diagnostic, DiagnosticCode, DiagnosticSource, Severity};
use lilycore::id::FileId;
use lilycore::span::{Span, TextSize};
use lilycore::vfs::{FileKind, FileSystem, VfsPath};

use crate::error::Result;

/// `LF1101` — a subtree could not be read (a permission error) and was skipped.
pub(crate) const SUBTREE_SKIPPED: DiagnosticCode =
    DiagnosticCode::new(CodeProducer::LilyProject, 1101);
/// `LF1102` — a symbolic link would leave the project root and was not followed.
pub(crate) const SYMLINK_NOT_FOLLOWED: DiagnosticCode =
    DiagnosticCode::new(CodeProducer::LilyProject, 1102);
/// `LF1103` — the walk stopped early because it hit a configured bound.
pub(crate) const WALK_LIMIT_HIT: DiagnosticCode =
    DiagnosticCode::new(CodeProducer::LilyProject, 1103);

/// Names never walked into, regardless of ignore rules.
pub(crate) const ALWAYS_SKIPPED_DIRS: &[&str] = &[".git", ".lilyforge"];

/// Prefix of the temp file an atomic save writes beside its target before renaming it into place
/// (`lilybridge::handlers::atomic_write`). Never indexed: it is gone by the time anything could
/// read it, so a watcher event for one is always a race against that rename, not a real file.
pub const ATOMIC_WRITE_TMP_PREFIX: &str = ".lilyforge-save-";

/// Bounds on a workspace walk, both configurable, both defaulted generously.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WalkLimits {
    /// The most files a single walk will report before it stops and records a warning
    /// diagnostic naming the bound.
    pub max_files: usize,
    /// The deepest a walk will descend from the root before it stops descending further.
    pub max_depth: usize,
}

impl Default for WalkLimits {
    fn default() -> Self {
        Self {
            max_files: 200_000,
            max_depth: 256,
        }
    }
}

/// One file found by [`walk`], before content scanning or role assignment.
#[derive(Debug, Clone)]
pub(crate) struct ScannedEntry {
    /// Its absolute path.
    pub path: VfsPath,
    /// Its size in bytes.
    pub size: u64,
    /// Its modification time, when the filesystem reports one.
    pub modified: Option<SystemTime>,
    /// Whether its extension is `.ly` or `.ily`.
    pub is_lily_source: bool,
    /// Whether `.gitignore` or `files.exclude` matched it.
    pub excluded: bool,
}

/// The result of one [`walk`].
#[derive(Debug, Default)]
pub(crate) struct ScanOutcome {
    /// Every file found, in the walk's own order (ascending per directory, depth-first).
    pub entries: Vec<ScannedEntry>,
    /// Skipped subtrees, symlink escapes and walk-limit notices.
    pub diagnostics: Vec<Diagnostic>,
}

/// Walk `root`, classifying every file it contains.
///
/// Skips `.git/`, `.lilyforge/`, the output directory (`output_dir`, given relative to `root`),
/// and hidden entries unless `include_hidden`. Never descends into a symbolic link, so nothing
/// outside `root` is ever read regardless of what a link inside it points to; a link that would
/// leave `root` is additionally reported at [`Severity::Warning`] (`SYMLINK_NOT_FOLLOWED`).
///
/// # Errors
///
/// Propagates [`lilycore::error::CoreError`] from a filesystem operation other than a per-file
/// permission error, which is instead recorded as a [`SUBTREE_SKIPPED`] diagnostic and stepped
/// over.
pub(crate) fn walk(
    fs: &dyn FileSystem,
    root: &VfsPath,
    output_dir: &VfsPath,
    exclude_patterns: &[String],
    include_hidden: bool,
    limits: &WalkLimits,
    token: &CancellationToken,
) -> Result<ScanOutcome> {
    let mut outcome = ScanOutcome::default();

    let exclude_matcher = build_matcher(root, exclude_patterns);

    // (directory, depth, inherited `.gitignore` layers from root to this directory's parent)
    let mut queue: VecDeque<(VfsPath, usize, Vec<Gitignore>)> = VecDeque::new();
    queue.push_back((root.clone(), 0, Vec::new()));

    while let Some((dir, depth, mut layers)) = queue.pop_front() {
        token.check()?;

        if let Some(gitignore) = load_gitignore_layer(fs, &dir) {
            layers.push(gitignore);
        }

        let Ok(children) = fs.read_dir(&dir) else {
            outcome.diagnostics.push(diagnostic(
                SUBTREE_SKIPPED,
                Severity::Warning,
                format!("could not read {dir}; skipping this subtree"),
            ));
            continue;
        };

        for child in children {
            if outcome.entries.len() >= limits.max_files {
                outcome.diagnostics.push(diagnostic(
                    WALK_LIMIT_HIT,
                    Severity::Warning,
                    format!(
                        "the scan of {root} stopped after {} files",
                        limits.max_files
                    ),
                ));
                return Ok(outcome);
            }

            let Some(name) = child.file_name() else {
                continue;
            };
            if !include_hidden && name.starts_with('.') {
                continue;
            }

            let Ok(metadata) = fs.metadata(&child) else {
                continue;
            };

            match metadata.kind {
                FileKind::Symlink => {
                    if let Ok(resolved) = lilycore::vfs::resolve_symlinks(&child) {
                        if !resolved.starts_with(root) {
                            outcome.diagnostics.push(diagnostic(
                                SYMLINK_NOT_FOLLOWED,
                                Severity::Warning,
                                format!("{child} is a symbolic link outside the project root; not followed"),
                            ));
                        }
                    }
                    // Never traversed either way: a link's target is not this project's file.
                }
                FileKind::Directory => {
                    if ALWAYS_SKIPPED_DIRS.contains(&name) || child == *output_dir {
                        continue;
                    }
                    if depth + 1 > limits.max_depth {
                        outcome.diagnostics.push(diagnostic(
                            WALK_LIMIT_HIT,
                            Severity::Warning,
                            format!(
                                "the scan of {root} stopped descending at depth {}",
                                limits.max_depth
                            ),
                        ));
                        continue;
                    }
                    queue.push_back((child, depth + 1, layers.clone()));
                }
                FileKind::File => {
                    let excluded =
                        is_excluded(&layers, exclude_matcher.as_ref(), root, &child, false);
                    let is_lily_source = matches!(child.extension(), Some("ly" | "ily"));
                    outcome.entries.push(ScannedEntry {
                        path: child,
                        size: metadata.len,
                        modified: metadata.modified,
                        is_lily_source,
                        excluded,
                    });
                }
            }
        }
    }

    Ok(outcome)
}

fn is_excluded(
    layers: &[Gitignore],
    exclude: Option<&Gitignore>,
    root: &VfsPath,
    path: &VfsPath,
    is_dir: bool,
) -> bool {
    let relative = path
        .strip_prefix(root)
        .unwrap_or_else(|| path.as_utf8_path().to_path_buf());
    let mut ignored = false;
    for layer in layers {
        match layer.matched(&relative, is_dir) {
            ignore::Match::Ignore(_) => ignored = true,
            ignore::Match::Whitelist(_) => ignored = false,
            ignore::Match::None => {}
        }
    }
    if let Some(exclude) = exclude {
        match exclude.matched(&relative, is_dir) {
            ignore::Match::Ignore(_) => ignored = true,
            ignore::Match::Whitelist(_) => ignored = false,
            ignore::Match::None => {}
        }
    }
    ignored
}

fn build_matcher(root: &VfsPath, patterns: &[String]) -> Option<Gitignore> {
    if patterns.is_empty() {
        return None;
    }
    let mut builder = GitignoreBuilder::new(root.as_std_path());
    for pattern in patterns {
        let _ = builder.add_line(None, pattern);
    }
    builder.build().ok()
}

fn load_gitignore_layer(fs: &dyn FileSystem, dir: &VfsPath) -> Option<Gitignore> {
    let mut builder: Option<GitignoreBuilder> = None;
    for name in [".gitignore", ".ignore"] {
        let Ok(path) = dir.join(name) else { continue };
        if !fs.exists(&path) {
            continue;
        }
        let Ok(bytes) = fs.read(&path) else { continue };
        let Ok(content) = String::from_utf8(bytes) else {
            continue;
        };
        let builder = builder.get_or_insert_with(|| GitignoreBuilder::new(dir.as_std_path()));
        for line in content.lines() {
            let _ = builder.add_line(None, line);
        }
    }
    builder.and_then(|builder| builder.build().ok())
}

fn diagnostic(code: DiagnosticCode, severity: Severity, message: String) -> Diagnostic {
    // A scan-level notice has no single offending file, so it carries an empty span against the
    // synthetic file id `0`; callers that want it attached to a real file wrap it themselves.
    Diagnostic {
        severity,
        code,
        message,
        primary: Span::empty(FileId::from_raw(0), TextSize::ZERO),
        related: Vec::new(),
        source: DiagnosticSource::LilyProject,
        fixes: Vec::new(),
        tags: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use lilycore::vfs::MemoryFileSystem;

    use super::*;

    fn root_and_output() -> (VfsPath, VfsPath) {
        (
            VfsPath::new("/proj").unwrap(),
            VfsPath::new("/proj/out").unwrap(),
        )
    }

    #[test]
    fn finds_ly_and_ily_files_and_classifies_everything_else_as_not_a_lily_source() {
        let fs = MemoryFileSystem::new();
        fs.insert_str(VfsPath::new("/proj/score.ly").unwrap(), "");
        fs.insert_str(VfsPath::new("/proj/lib/melody.ily").unwrap(), "");
        fs.insert_str(VfsPath::new("/proj/cover.png").unwrap(), "");
        let (root, output) = root_and_output();
        let token = CancellationToken::new();
        let outcome = walk(
            &fs,
            &root,
            &output,
            &[],
            false,
            &WalkLimits::default(),
            &token,
        )
        .unwrap();
        let sources: Vec<_> = outcome
            .entries
            .iter()
            .filter(|e| e.is_lily_source)
            .map(|e| e.path.as_str())
            .collect();
        assert_eq!(sources.len(), 2, "{:?}", outcome.entries);
        assert!(outcome
            .entries
            .iter()
            .any(|e| e.path.as_str() == "/proj/cover.png" && !e.is_lily_source));
    }

    #[test]
    fn respects_gitignore_and_files_exclude_together() {
        let fs = MemoryFileSystem::new();
        fs.insert_str(VfsPath::new("/proj/.gitignore").unwrap(), "ignored.ly\n");
        fs.insert_str(VfsPath::new("/proj/ignored.ly").unwrap(), "");
        fs.insert_str(VfsPath::new("/proj/kept.ly").unwrap(), "");
        fs.insert_str(VfsPath::new("/proj/draft.bak").unwrap(), "");
        let (root, output) = root_and_output();
        let token = CancellationToken::new();
        let outcome = walk(
            &fs,
            &root,
            &output,
            &["*.bak".to_owned()],
            false,
            &WalkLimits::default(),
            &token,
        )
        .unwrap();

        let excluded: std::collections::BTreeSet<_> = outcome
            .entries
            .iter()
            .filter(|e| e.excluded)
            .map(|e| e.path.as_str().to_owned())
            .collect();
        assert!(excluded.contains("/proj/ignored.ly"));
        assert!(excluded.contains("/proj/draft.bak"));
        assert!(!excluded.contains("/proj/kept.ly"));
    }

    #[test]
    fn skips_the_git_directory_and_the_output_directory() {
        let fs = MemoryFileSystem::new();
        fs.insert_str(VfsPath::new("/proj/.git/HEAD").unwrap(), "");
        fs.insert_str(VfsPath::new("/proj/out/score.pdf").unwrap(), "");
        fs.insert_str(VfsPath::new("/proj/score.ly").unwrap(), "");
        let (root, output) = root_and_output();
        let token = CancellationToken::new();
        let outcome = walk(
            &fs,
            &root,
            &output,
            &[],
            false,
            &WalkLimits::default(),
            &token,
        )
        .unwrap();
        assert_eq!(outcome.entries.len(), 1);
        assert_eq!(outcome.entries[0].path.as_str(), "/proj/score.ly");
    }

    #[test]
    fn skips_hidden_entries_unless_asked_to_include_them() {
        let fs = MemoryFileSystem::new();
        fs.insert_str(VfsPath::new("/proj/.hidden.ly").unwrap(), "");
        fs.insert_str(VfsPath::new("/proj/visible.ly").unwrap(), "");
        let (root, output) = root_and_output();
        let token = CancellationToken::new();

        let without = walk(
            &fs,
            &root,
            &output,
            &[],
            false,
            &WalkLimits::default(),
            &token,
        )
        .unwrap();
        assert_eq!(without.entries.len(), 1);

        let with = walk(
            &fs,
            &root,
            &output,
            &[],
            true,
            &WalkLimits::default(),
            &token,
        )
        .unwrap();
        assert_eq!(with.entries.len(), 2);
    }

    #[test]
    fn a_file_count_limit_is_reported_and_the_walk_stops() {
        let fs = MemoryFileSystem::new();
        for i in 0..10 {
            fs.insert_str(VfsPath::new(format!("/proj/f{i}.ly")).unwrap(), "");
        }
        let (root, output) = root_and_output();
        let token = CancellationToken::new();
        let limits = WalkLimits {
            max_files: 3,
            max_depth: 256,
        };
        let outcome = walk(&fs, &root, &output, &[], false, &limits, &token).unwrap();
        assert_eq!(outcome.entries.len(), 3);
        assert!(outcome.diagnostics.iter().any(|d| d.code == WALK_LIMIT_HIT));
    }

    #[test]
    fn cancellation_is_observed() {
        let fs = MemoryFileSystem::new();
        fs.insert_str(VfsPath::new("/proj/a.ly").unwrap(), "");
        let (root, output) = root_and_output();
        let token = CancellationToken::new();
        token.cancel();
        let error = walk(
            &fs,
            &root,
            &output,
            &[],
            false,
            &WalkLimits::default(),
            &token,
        )
        .unwrap_err();
        assert!(matches!(error, crate::error::ProjectError::Cancelled));
    }
}
