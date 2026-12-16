// SPDX-License-Identifier: MIT OR Apache-2.0

//! `\include` and `\version`: the scanner, the include graph and LilyPond's own resolution order,
//! cycle detection, and entry-point inference (`docs/PROJECTS.md` §3).
//!
//! # What this module is allowed to know about LilyPond syntax
//!
//! `docs/ARCHITECTURE.md` §3.4 permits `lilyproject` to parse LilyPond "beyond what is needed to
//! find `\include` and `\version`" — and no further. [`CstScanner`] therefore reads only
//! [`lilyparse::ast::IncludeDirective`] and [`lilyparse::ast::VersionDirective`] out of the tree
//! `lilyparse::parse` builds, plus a presence check for `\score`/`\book`, and nothing else. It does
//! **not** attempt `#(ly:parser-include-string …)` or an include built by string concatenation:
//! both are undecidable without *evaluating* the file, which is a semantic operation ADR-0002
//! forbids this crate (and `lilyparse` itself) from performing. [`CstScanner`] replaced the
//! original `LineScanner` — a hand-written, character-level scanner with the same four-token
//! vocabulary and the same declared limitations — once `lilyparse` could parse incrementally; see
//! [`CstScanner`]'s own documentation for exactly how the two compare.
//!
//! [`IncludeScanner`] is the seam that replacement used: [`CstScanner`] is a second implementation
//! of the same trait, verified to produce an identical [`IncludeGraph`] for every fixture in the
//! corpus.
//!
//! # The resolution order, empirically
//!
//! Measured on GNU LilyPond 2.26.0 (`docs/PROJECTS.md` reproduces the transcript): given a
//! `-I lib` compiled from a working directory, an unresolved `\include` prints
//!
//! ```text
//! (search path: `<including-dir>:<working-dir>:<datadir>/ly:<datadir>/ps:<datadir>/scm:
//!               <datadir>/fonts/otf/:<datadir>/fonts/svg/:lib`)
//! ```
//!
//! Three consequences `search_order` (in this module) encodes: the including file's own directory is searched
//! first, then the *process* working directory (not the root entry point's directory — the two
//! coincide on a developer's machine and diverge on a build server), then the five data-tree
//! directories, and only then the `-I` entries, in the order given, **last** — so a `-I` directory
//! can never shadow a file the data tree already provides. `-I` entries must be absolute: LilyPond
//! stores them verbatim and a relative one resolves nothing, which is why
//! [`crate::model::Project::include_paths`] always returns absolute paths.

use std::collections::{HashMap, HashSet};

use camino::Utf8PathBuf;
use lilycore::diagnostic::{CodeProducer, Diagnostic, DiagnosticCode, DiagnosticSource, Severity};
use lilycore::span::{Span, TextSize};
use lilycore::text::Text;
use lilycore::vfs::{FileSystem, VfsPath};
use lilytool::identify::LilyPondVersion;

use crate::manifest::Manifest;
use crate::model::{EntryPoint, EntryPointOrigin, ProjectFileId};

/// `LF2001` — the scanner saw a construct beyond what it is permitted to follow.
pub const UNFOLLOWABLE_CONSTRUCT: DiagnosticCode =
    DiagnosticCode::new(CodeProducer::LilyProject, 2001);
/// `LF2002` — a `\version` statement repeats or is malformed.
pub const VERSION_NOTE: DiagnosticCode = DiagnosticCode::new(CodeProducer::LilyProject, 2002);
/// `LF3001` — an include cycle.
pub const INCLUDE_CYCLE: DiagnosticCode = DiagnosticCode::new(CodeProducer::LilyProject, 3001);
/// `LF3002` — an `\include` that did not resolve to any file.
///
/// An unresolved include as a diagnostic. [`UnresolvedInclude`] is data first — collected into
/// [`IncludeGraph::unresolved`] and surfaced to `lilyforge project includes`'s `--json` output —
/// and this is the one place it becomes a [`Diagnostic`]. Grouped with [`INCLUDE_CYCLE`] under
/// `LF30xx` because both are properties of the include *graph* itself, discovered once resolution
/// is complete, rather than of one file's content the way `LF2xxx` is.
pub const UNRESOLVED_INCLUDE: DiagnosticCode = DiagnosticCode::new(CodeProducer::LilyProject, 3002);

/// One `\include "…"` found by an [`IncludeScanner`].
#[derive(Debug, Clone)]
pub struct IncludeSite {
    /// The included name, unescaped, exactly as it would be looked up on disk.
    pub spelling: String,
    /// The span of the string literal itself — not the whole `\include` statement, so that `lilyls`
    /// can turn it into a document link.
    pub span: Span,
    /// `false` when the site was found beside a construct the scanner could not fully understand
    /// (an `\include` not immediately followed by a string literal, for instance), so that the
    /// site is reported but the caller knows to treat it with less certainty.
    pub confident: bool,
}

/// What one content scan of a file found.
#[derive(Debug, Clone, Default)]
pub struct ScanResult {
    /// The first `\version` statement, if any, and where it is.
    pub version: Option<(LilyPondVersion, Span)>,
    /// Every `\include` site found, in source order.
    pub includes: Vec<IncludeSite>,
    /// Whether a `\score` or `\book` token appears anywhere in the file.
    pub has_score_or_book: bool,
    /// Low-severity notes: a construct the scanner could not follow, a repeated `\version`, a
    /// malformed version string.
    pub notes: Vec<Diagnostic>,
}

/// Something that can find `\include` and `\version` in a LilyPond source file.
///
/// Implementations must not panic on any input, including invalid UTF-8 reaching them as
/// already-lossily-decoded text and a file with no LilyPond structure in it at all.
pub trait IncludeScanner {
    /// Scan `text` for `\include`, `\version`, and the presence of `\score`/`\book`.
    fn scan(&self, text: &Text) -> ScanResult;
}

/// A CST-based [`IncludeScanner`], replacing `LineScanner`: parses the file with
/// [`lilyparse::parse`] and reads its typed AST rather than scanning characters by hand.
///
/// `\include` sites are [`lilyparse::directives::scan_directives`]'s own output, translated
/// one-for-one into this crate's [`IncludeSite`] shape. `\version` handling is *not* delegated to
/// `scan_directives`: that function's contract deliberately reports only the first syntactically
/// complete `\version` with no validation and no notes (see its own module documentation for why —
/// `lilyparse` cannot depend on `lilytool`'s version parser). `LineScanner`'s fuller behaviour —
/// the first `\version` that actually *parses* wins, a second one is noted, an unparseable one is
/// noted — is reproduced here instead, by walking every [`lilyparse::ast::VersionDirective`]
/// directly, so a project opened with `CstScanner` sees the identical `(LilyPondVersion, Span)`
/// (or `None`) and the identical [`VERSION_NOTE`] notes `LineScanner` would have produced.
///
/// Two genuine improvements over `LineScanner`, both by construction rather than by extra logic:
/// an `\include`-looking string inside a comment or a string literal is never seen at all, because
/// the parser never produces an [`lilyparse::syntax::SyntaxKind::IncludeStmt`] node from text
/// inside a [`lilyparse::syntax::SyntaxKind::LineComment`]/
/// [`lilyparse::syntax::SyntaxKind::BlockComment`]/[`lilyparse::syntax::SyntaxKind::String`] token
/// or a [`lilyparse::syntax::SyntaxKind::SchemeExpr`] subtree; and a comment between `\include`
/// and its string (`\include % why\n"x.ily"`) no longer defeats recognition, since
/// `crate::parser`'s trivia handling treats a comment exactly as insignificantly as whitespace,
/// which is what real LilyPond does and `LineScanner`'s character-level whitespace check did not
/// quite capture. See `docs/PROJECTS.md` §3.1 for both, recorded as intentional.
#[derive(Debug, Clone, Copy, Default)]
pub struct CstScanner;

impl IncludeScanner for CstScanner {
    fn scan(&self, text: &Text) -> ScanResult {
        let parsed = lilyparse::parser::parse(text);
        let directives = lilyparse::directives::scan_directives(&parsed);

        let includes = directives
            .includes
            .into_iter()
            .map(|site| IncludeSite {
                spelling: site.spelling,
                span: Span::new(FILE_PLACEHOLDER, site.span),
                confident: true,
            })
            .collect();
        let has_score_or_book = parsed.syntax().descendants().any(|node| {
            matches!(
                node.kind(),
                lilyparse::syntax::SyntaxKind::ScoreBlock
                    | lilyparse::syntax::SyntaxKind::BookBlock
            )
        });

        let mut result = ScanResult {
            includes,
            has_score_or_book,
            version: None,
            notes: Vec::new(),
        };
        note_unfollowable_includes(&parsed, &mut result);
        resolve_version(&parsed, &mut result);
        result
    }
}

/// Every [`lilyparse::ast::IncludeDirective`] with no string child — `LineScanner`'s
/// [`UNFOLLOWABLE_CONSTRUCT`] case, found here by the same test `crate::directives`'s own
/// `IncludeDirective::path` already applies: not well-formed enough to be one of
/// [`ScanResult::includes`].
fn note_unfollowable_includes(parsed: &lilyparse::parser::Parse, result: &mut ScanResult) {
    use lilyparse::ast::AstNode as _;

    for node in parsed.syntax().descendants() {
        let Some(directive) = lilyparse::ast::IncludeDirective::cast(node) else {
            continue;
        };
        if directive.path().is_none() {
            let offset = directive.syntax().text_range().start().to_u32();
            result.notes.push(unfollowable(
                offset,
                "`\\include` not immediately followed by a string literal",
            ));
        }
    }
}

/// Walks every [`lilyparse::ast::VersionDirective`] in source order, reproducing
/// `LineScanner`'s "first one that parses wins" state machine.
fn resolve_version(parsed: &lilyparse::parser::Parse, result: &mut ScanResult) {
    use lilyparse::ast::{AstNode as _, AstToken as _};

    let mut version_already_seen = false;
    for node in parsed.syntax().descendants() {
        let Some(directive) = lilyparse::ast::VersionDirective::cast(node) else {
            continue;
        };
        let Some(text) = directive.version() else {
            continue; // `\version` with no string at all: `LineScanner` never records this either.
        };
        let offset = directive.syntax().text_range().start().to_u32();
        let span = Span::new(FILE_PLACEHOLDER, text.syntax().text_range());
        if version_already_seen {
            result.notes.push(version_note(
                offset,
                "a second `\\version` statement; the first one is used",
            ));
            continue;
        }
        match text.value().parse::<LilyPondVersion>() {
            Ok(version) => {
                result.version = Some((version, span));
                version_already_seen = true;
            }
            Err(_) => {
                result.notes.push(version_note(
                    offset,
                    "`\\version` string is not a recognisable version",
                ));
            }
        }
    }
}

/// A placeholder used for spans built without a [`lilycore::id::FileId`]; the real id is stamped
/// on afterwards by [`with_file_id`], because the scanner is written against `&Text` alone and
/// does not otherwise need to know which file it is scanning.
const FILE_PLACEHOLDER: lilycore::id::FileId = lilycore::id::FileId::from_raw(0);

fn unfollowable(offset: u32, message: &str) -> Diagnostic {
    Diagnostic {
        severity: Severity::Hint,
        code: UNFOLLOWABLE_CONSTRUCT,
        message: message.to_owned(),
        primary: Span::empty(FILE_PLACEHOLDER, TextSize::new(offset)),
        related: Vec::new(),
        source: DiagnosticSource::LilyProject,
        fixes: Vec::new(),
        tags: Vec::new(),
    }
}

fn version_note(offset: u32, message: &str) -> Diagnostic {
    Diagnostic {
        severity: Severity::Hint,
        code: VERSION_NOTE,
        message: message.to_owned(),
        primary: Span::empty(FILE_PLACEHOLDER, TextSize::new(offset)),
        related: Vec::new(),
        source: DiagnosticSource::LilyProject,
        fixes: Vec::new(),
        tags: Vec::new(),
    }
}

/// Re-stamp every span and file-scoped diagnostic in a [`ScanResult`] produced against
/// [`FILE_PLACEHOLDER`] with the real [`lilycore::id::FileId`] of the file that was scanned.
pub(crate) fn with_file_id(mut result: ScanResult, file: lilycore::id::FileId) -> ScanResult {
    if let Some((_, span)) = &mut result.version {
        span.file = file;
    }
    for site in &mut result.includes {
        site.span.file = file;
    }
    for note in &mut result.notes {
        note.primary.file = file;
    }
    result
}

// ---------------------------------------------------------------------------------------------
// Resolution order
// ---------------------------------------------------------------------------------------------

/// Which kind of directory resolved an `\include`, which decides how the target is recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SearchDirKind {
    /// The including file's own directory, or the assumed working directory.
    Local,
    /// One of the five data-tree directories.
    DataTree,
    /// A `-I` / `include.paths` entry.
    IncludePath,
}

/// The ordered list of directories LilyPond would search for an `\include` from `including_dir`,
/// per the empirical finding this module documents. `datadir` is `None` when no toolchain is
/// available to resolve against, in which case the data-tree entries are simply absent — an include
/// that would have resolved there is reported [`Unresolved`](UnresolvedInclude) instead, which is
/// the honest degradation every "no toolchain" path in this crate follows.
pub(crate) fn search_order(
    including_dir: &VfsPath,
    working_dir: &VfsPath,
    datadir: Option<&VfsPath>,
    include_paths: &[VfsPath],
) -> Vec<(VfsPath, SearchDirKind)> {
    let mut order = vec![(including_dir.clone(), SearchDirKind::Local)];
    if working_dir != including_dir {
        order.push((working_dir.clone(), SearchDirKind::Local));
    }
    if let Some(datadir) = datadir {
        for subdir in ["ly", "ps", "scm", "fonts/otf", "fonts/svg"] {
            if let Ok(dir) = datadir.join(subdir) {
                order.push((dir, SearchDirKind::DataTree));
            }
        }
    }
    for path in include_paths {
        order.push((path.clone(), SearchDirKind::IncludePath));
    }
    order
}

pub(crate) fn resolve_one(
    fs: &dyn FileSystem,
    spelling: &str,
    order: &[(VfsPath, SearchDirKind)],
) -> Option<(VfsPath, SearchDirKind)> {
    for (dir, kind) in order {
        if let Ok(candidate) = dir.join(spelling) {
            if fs.exists(&candidate) {
                return Some((candidate, *kind));
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------------------------
// The graph
// ---------------------------------------------------------------------------------------------

/// One edge of the [`IncludeGraph`]: `from` `\include`s `site.spelling`, which resolved to `to`.
#[derive(Debug, Clone)]
pub struct IncludeEdge {
    /// The including file.
    pub from: ProjectFileId,
    /// The included file.
    pub to: ProjectFileId,
    /// The `\include` site itself.
    pub site: IncludeSite,
}

/// An `\include` that did not resolve to any file.
#[derive(Debug, Clone)]
pub struct UnresolvedInclude {
    /// The including file.
    pub from: ProjectFileId,
    /// The `\include` site.
    pub site: IncludeSite,
    /// Every directory that was searched, in the order it was searched — LilyPond's own order.
    pub searched: Vec<VfsPath>,
}

/// A set of files whose `\include`s form a cycle.
#[derive(Debug, Clone)]
pub struct Cycle {
    /// The files in the cycle, in the order the cycle was walked; the first and last conceptually
    /// coincide (the edge that closes the cycle runs from the last back to the first).
    pub files: Vec<ProjectFileId>,
}

/// A resolved include site whose target is outside the project: found in the LilyPond data tree.
#[derive(Debug, Clone)]
pub struct SystemInclude {
    /// The including file.
    pub from: ProjectFileId,
    /// The `\include` site.
    pub site: IncludeSite,
    /// The absolute path inside the data tree.
    pub path: VfsPath,
}

/// The `\include` graph of a project: which files resolve to which, in LilyPond's own order,
/// with cycles detected and unresolved includes recorded as data.
#[derive(Debug, Clone, Default)]
pub struct IncludeGraph {
    edges_out: HashMap<ProjectFileId, Vec<IncludeEdge>>,
    edges_in: HashMap<ProjectFileId, Vec<IncludeEdge>>,
    unresolved: Vec<UnresolvedInclude>,
    system_includes: Vec<SystemInclude>,
    cycles: Vec<Cycle>,
}

impl IncludeGraph {
    /// Every file `file` `\include`s directly.
    #[must_use]
    pub fn includes_of(&self, file: ProjectFileId) -> &[IncludeEdge] {
        self.edges_out.get(&file).map_or(&[], Vec::as_slice)
    }

    /// Every file that directly `\include`s `file`.
    #[must_use]
    pub fn included_by(&self, file: ProjectFileId) -> &[IncludeEdge] {
        self.edges_in.get(&file).map_or(&[], Vec::as_slice)
    }

    /// Every detected cycle.
    #[must_use]
    pub fn cycles(&self) -> &[Cycle] {
        &self.cycles
    }

    /// Every `\include` that did not resolve.
    #[must_use]
    pub fn unresolved(&self) -> &[UnresolvedInclude] {
        &self.unresolved
    }

    /// Every `\include` resolved into the LilyPond data tree rather than into the project.
    #[must_use]
    pub fn system_includes(&self) -> &[SystemInclude] {
        &self.system_includes
    }

    /// Move what is recorded about `from`'s sites to where an edit left them. `previous` and
    /// `current` are the same `\include`s in the same order, so each keeps its resolution.
    pub(crate) fn move_sites(
        &mut self,
        from: ProjectFileId,
        previous: &[IncludeSite],
        current: &[IncludeSite],
    ) {
        let outgoing = self.edges_out.get_mut(&from).into_iter().flatten();
        let incoming = self.edges_in.values_mut().flatten();
        let edges = outgoing
            .chain(incoming)
            .map(|edge| (edge.from, &mut edge.site));
        let unresolved = self
            .unresolved
            .iter_mut()
            .map(|entry| (entry.from, &mut entry.site));
        let system = self
            .system_includes
            .iter_mut()
            .map(|entry| (entry.from, &mut entry.site));
        for (owner, site) in edges.chain(unresolved).chain(system) {
            if owner != from {
                continue;
            }
            let moved = previous
                .iter()
                .position(|old| old.span == site.span)
                .and_then(|position| current.get(position));
            if let Some(moved) = moved {
                site.clone_from(moved);
            }
        }
    }

    /// The transitive closure of `entry`'s resolved includes, entry first, in a deterministic
    /// pre-order that follows each file's `\include` sites in source order and never visits a
    /// file twice — which is also what makes a cycle terminate here rather than diverge, matching
    /// LilyPond's own behaviour of refusing the repeat rather than looping.
    #[must_use]
    pub fn compilation_unit_of(&self, entry: ProjectFileId) -> CompilationUnit {
        let mut files = Vec::new();
        let mut system_includes = Vec::new();
        let mut unresolved = Vec::new();
        let mut seen: HashSet<ProjectFileId> = HashSet::new();
        let mut seen_systems: HashSet<VfsPath> = HashSet::new();
        self.walk_unit(
            entry,
            &mut files,
            &mut system_includes,
            &mut unresolved,
            &mut seen,
            &mut seen_systems,
        );

        CompilationUnit {
            entry,
            files,
            system_includes,
            unresolved,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn walk_unit(
        &self,
        file: ProjectFileId,
        files: &mut Vec<ProjectFileId>,
        system_includes: &mut Vec<VfsPath>,
        unresolved: &mut Vec<UnresolvedInclude>,
        seen: &mut HashSet<ProjectFileId>,
        seen_systems: &mut HashSet<VfsPath>,
    ) {
        if !seen.insert(file) {
            return;
        }
        files.push(file);

        for edge in self.includes_of(file) {
            self.walk_unit(
                edge.to,
                files,
                system_includes,
                unresolved,
                seen,
                seen_systems,
            );
        }
        for system in &self.system_includes {
            if system.from == file && seen_systems.insert(system.path.clone()) {
                system_includes.push(system.path.clone());
            }
        }
        for entry in &self.unresolved {
            if entry.from == file {
                unresolved.push(entry.clone());
            }
        }
    }
}

/// An entry point plus the transitive closure of its resolved includes: the type `lilyparse` and
/// `lilybuild` actually consume. A value, cheap to clone.
#[derive(Debug, Clone)]
pub struct CompilationUnit {
    /// The entry point this unit was built from.
    pub entry: ProjectFileId,
    /// Every file in the unit, in deterministic order, entry first.
    pub files: Vec<ProjectFileId>,
    /// Every `\include` in the unit resolved into the LilyPond data tree.
    pub system_includes: Vec<VfsPath>,
    /// Every `\include` in the unit that did not resolve.
    pub unresolved: Vec<UnresolvedInclude>,
}

/// Builds an [`IncludeGraph`] incrementally; owned by [`crate::index::ProjectIndex`] while it
/// walks scan results, so that the graph type itself stays an immutable, query-only value once
/// built.
#[derive(Debug, Default)]
pub(crate) struct IncludeGraphBuilder {
    graph: IncludeGraph,
}

impl IncludeGraphBuilder {
    pub(crate) fn add_resolved(
        &mut self,
        from: ProjectFileId,
        to: ProjectFileId,
        site: IncludeSite,
    ) {
        let edge = IncludeEdge { from, to, site };
        self.graph
            .edges_out
            .entry(from)
            .or_default()
            .push(edge.clone());
        self.graph.edges_in.entry(to).or_default().push(edge);
    }

    pub(crate) fn add_unresolved(&mut self, unresolved: UnresolvedInclude) {
        self.graph.unresolved.push(unresolved);
    }

    pub(crate) fn add_system(&mut self, system: SystemInclude) {
        self.graph.system_includes.push(system);
    }

    /// Detect cycles over the resolved edges and finish the graph.
    ///
    /// The returned diagnostics carry every [`INCLUDE_CYCLE`] found and one [`UNRESOLVED_INCLUDE`]
    /// per entry already recorded via [`IncludeGraphBuilder::add_unresolved`] — the graph's own two
    /// structural problems, both discovered only once resolution across the whole project is
    /// complete, which is why they are produced here rather than at each call to
    /// [`add_unresolved`](Self::add_unresolved) itself.
    pub(crate) fn finish(mut self) -> (IncludeGraph, Vec<Diagnostic>) {
        let mut diagnostics: Vec<Diagnostic> = self
            .graph
            .unresolved
            .iter()
            .map(unresolved_include_diagnostic)
            .collect();
        let mut cycles = Vec::new();
        let mut state: HashMap<ProjectFileId, VisitState> = HashMap::new();
        let mut stack: Vec<ProjectFileId> = Vec::new();
        let nodes: Vec<ProjectFileId> = self.graph.edges_out.keys().copied().collect();

        for node in nodes {
            if !matches!(state.get(&node), Some(VisitState::Done)) {
                detect_cycles(
                    &self.graph,
                    node,
                    &mut state,
                    &mut stack,
                    &mut cycles,
                    &mut diagnostics,
                );
            }
        }

        self.graph.cycles = cycles;
        (self.graph, diagnostics)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VisitState {
    Visiting,
    Done,
}

fn detect_cycles(
    graph: &IncludeGraph,
    node: ProjectFileId,
    state: &mut HashMap<ProjectFileId, VisitState>,
    stack: &mut Vec<ProjectFileId>,
    cycles: &mut Vec<Cycle>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    if let Some(existing) = state.get(&node) {
        if *existing == VisitState::Visiting {
            if let Some(start) = stack.iter().position(|&id| id == node) {
                let cycle_files: Vec<ProjectFileId> = stack[start..].to_vec();
                diagnostics.push(cycle_diagnostic(&cycle_files));
                cycles.push(Cycle { files: cycle_files });
            }
        }
        return;
    }

    state.insert(node, VisitState::Visiting);
    stack.push(node);
    for edge in graph.includes_of(node) {
        detect_cycles(graph, edge.to, state, stack, cycles, diagnostics);
    }
    stack.pop();
    state.insert(node, VisitState::Done);
}

/// [`UNRESOLVED_INCLUDE`] for one [`UnresolvedInclude`].
///
/// `searched` is structured message content rather than
/// [`RelatedSpan`](lilycore::diagnostic::RelatedSpan)s: a `RelatedSpan` names a location *in a
/// file*, and a searched directory is not one — there is no span in the including file, or anywhere
/// else, that a searched-but-empty directory could plausibly point at. So the searched paths are
/// appended to the message, in the order they were searched (the same order
/// [`crate::model::Project`]'s callers already render in `project includes`'s human output), so a
/// user reading the diagnostic sees exactly what LilyPond itself would have tried.
fn unresolved_include_diagnostic(unresolved: &UnresolvedInclude) -> Diagnostic {
    let mut message = format!(
        "`\\include \"{}\"` did not resolve; searched:",
        unresolved.site.spelling
    );
    for path in &unresolved.searched {
        message.push_str("\n    ");
        message.push_str(path.as_str());
    }
    Diagnostic {
        severity: Severity::Error,
        code: UNRESOLVED_INCLUDE,
        message,
        primary: unresolved.site.span,
        related: Vec::new(),
        source: DiagnosticSource::LilyProject,
        fixes: Vec::new(),
        tags: Vec::new(),
    }
}

fn cycle_diagnostic(files: &[ProjectFileId]) -> Diagnostic {
    Diagnostic {
        severity: Severity::Warning,
        code: INCLUDE_CYCLE,
        message: format!("include cycle across {} file(s)", files.len()),
        primary: Span::empty(FILE_PLACEHOLDER, TextSize::ZERO),
        related: Vec::new(),
        source: DiagnosticSource::LilyProject,
        fixes: Vec::new(),
        tags: Vec::new(),
    }
}

// ---------------------------------------------------------------------------------------------
// Entry-point inference
// ---------------------------------------------------------------------------------------------

/// Infer entry points: manifest-declared ones first, then every `.ly` file not included by any
/// other file in the project, ranked as `docs/PROJECTS.md` §3.5 specifies.
pub(crate) fn infer_entry_points(
    manifest: &Manifest,
    index: &crate::index::ProjectIndex,
) -> Vec<EntryPoint> {
    let mut entry_points = Vec::new();
    let mut declared_paths: HashSet<Utf8PathBuf> = HashSet::new();

    for declared in manifest.entries() {
        let Some(id) = index.by_relative_path(&declared.path) else {
            continue;
        };
        declared_paths.insert(declared.path.clone());
        let name = declared
            .name
            .clone()
            .unwrap_or_else(|| declared.path.file_name().unwrap_or("entry").to_owned());
        entry_points.push(EntryPoint {
            file: id,
            name,
            origin: EntryPointOrigin::Declared,
            rank: 0,
            role: declared.role.clone(),
        });
    }

    let mut candidates: Vec<&crate::model::ProjectFile> = index
        .files()
        .filter(|file| {
            file.path.extension() == Some("ly")
                && index.include_graph().included_by(file.id).is_empty()
                && index
                    .relative_path_of(file.id)
                    .is_none_or(|p| !declared_paths.contains(&p))
        })
        .collect();

    candidates.sort_by_key(|file| rank_key(manifest, index, file));

    for (position, file) in candidates.into_iter().enumerate() {
        let name = file.path.file_name().unwrap_or("entry").to_owned();
        entry_points.push(EntryPoint {
            file: file.id,
            name,
            origin: EntryPointOrigin::Inferred,
            #[allow(clippy::cast_possible_truncation)]
            rank: 1 + position as u32,
            // An inferred entry point has no role: nobody declared one, and guessing "part"
            // from a `parts/` directory would be a guess dressed as a fact.
            role: None,
        });
    }

    entry_points
}

/// The entry-point tie-break key: named like the project or `main`/`score`, at the root, then
/// lexicographic — all as a tuple so `sort_by` does the ranking in one comparison.
fn rank_key(
    manifest: &Manifest,
    index: &crate::index::ProjectIndex,
    file: &crate::model::ProjectFile,
) -> (u8, u8, u8, String) {
    let has_score_or_book = file
        .scan
        .as_ref()
        .is_some_and(|scan| scan.has_score_or_book);
    let stem = file.path.as_utf8_path().file_stem().unwrap_or_default();
    let named_well = stem.eq_ignore_ascii_case(manifest.name())
        || stem.eq_ignore_ascii_case("main")
        || stem.eq_ignore_ascii_case("score");
    let at_root = index
        .relative_path_of(file.id)
        .is_some_and(|p| p.parent().is_none() || p.parent() == Some(camino::Utf8Path::new("")));

    (
        u8::from(!has_score_or_book),
        u8::from(!named_well),
        u8::from(!at_root),
        file.path.as_str().to_owned(),
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use lilycore::vfs::MemoryFileSystem;

    use super::*;

    fn text(s: &str) -> Text {
        Text::from_str(s).expect("valid text")
    }

    fn spellings(result: &ScanResult) -> Vec<&str> {
        result
            .includes
            .iter()
            .map(|site| site.spelling.as_str())
            .collect()
    }

    #[test]
    fn finds_a_plain_include() {
        let result = CstScanner.scan(&text("\\include \"foo.ily\"\n"));
        assert_eq!(spellings(&result), vec!["foo.ily"]);
        assert!(result.includes[0].confident);
    }

    #[test]
    fn ignores_an_include_inside_a_line_comment() {
        let result = CstScanner.scan(&text("% \\include \"foo.ily\"\n{ c4 }\n"));
        assert!(result.includes.is_empty());
    }

    #[test]
    fn ignores_an_include_inside_a_block_comment() {
        let result = CstScanner.scan(&text("%{ \\include \"foo.ily\" %}\n{ c4 }\n"));
        assert!(result.includes.is_empty());
    }

    #[test]
    fn block_comments_do_not_nest_matching_the_measured_lilypond_behaviour() {
        // Verified empirically against GNU LilyPond 2.26.0: the first `%}` closes the comment
        // regardless of an inner `%{`, so `\include` after it is live code, not a nested comment.
        let result = CstScanner.scan(&text("%{ outer %{ inner %} \\include \"real.ily\" %}\n"));
        assert_eq!(spellings(&result), vec!["real.ily"]);
    }

    #[test]
    fn ignores_an_include_inside_a_string_literal() {
        let result = CstScanner.scan(&text("x = \"\\include \\\"foo.ily\\\"\"\n"));
        assert!(result.includes.is_empty());
    }

    #[test]
    fn handles_an_escaped_quote_inside_the_included_name() {
        let result = CstScanner.scan(&text("\\include \"a\\\"b.ily\"\n"));
        assert_eq!(spellings(&result), vec!["a\"b.ily"]);
    }

    #[test]
    fn handles_a_bom_and_crlf() {
        let raw = "\u{feff}\\version \"2.24.0\"\r\n\\include \"a.ily\"\r\n";
        let result = CstScanner.scan(&text(raw));
        assert_eq!(spellings(&result), vec!["a.ily"]);
        assert_eq!(
            result.version.map(|(v, _)| v),
            Some(LilyPondVersion::new(2, 24, 0))
        );
    }

    #[test]
    fn a_second_version_statement_is_noted_and_the_first_wins() {
        let result = CstScanner.scan(&text("\\version \"2.22.0\"\n\\version \"2.24.0\"\n"));
        assert_eq!(
            result.version.map(|(v, _)| v),
            Some(LilyPondVersion::new(2, 22, 0))
        );
        assert!(result.notes.iter().any(|n| n.code == VERSION_NOTE));
    }

    #[test]
    fn version_after_an_include_is_still_recognised() {
        let result = CstScanner.scan(&text("\\include \"a.ily\"\n\\version \"2.24.0\"\n"));
        assert_eq!(spellings(&result), vec!["a.ily"]);
        assert_eq!(
            result.version.map(|(v, _)| v),
            Some(LilyPondVersion::new(2, 24, 0))
        );
    }

    #[test]
    fn an_invalid_version_string_is_noted_rather_than_crashing() {
        let result = CstScanner.scan(&text("\\version \"not-a-version\"\n"));
        assert!(result.version.is_none());
        assert!(result.notes.iter().any(|n| n.code == VERSION_NOTE));
    }

    #[test]
    fn an_include_not_followed_by_a_string_is_reported_as_unfollowable() {
        let result = CstScanner.scan(&text("\\include foo\n"));
        assert!(result.includes.is_empty());
        assert!(result
            .notes
            .iter()
            .any(|n| n.code == UNFOLLOWABLE_CONSTRUCT));
    }

    #[test]
    fn detects_score_and_book() {
        assert!(CstScanner.scan(&text("\\score { }")).has_score_or_book);
        assert!(CstScanner.scan(&text("\\book { }")).has_score_or_book);
        assert!(!CstScanner.scan(&text("{ c4 }")).has_score_or_book);
    }

    #[test]
    fn never_panics_on_arbitrary_bytes() {
        // A cheap, deterministic stand-in for the proptest fuzz below, so `cargo test` alone still
        // exercises a range of malformed inputs even without `proptest` enabled explicitly.
        let cases: &[&[u8]] = &[
            b"\xff\xfe\x00",
            b"\\include",
            b"\\include \"",
            b"%{",
            b"\"",
            b"\\",
            b"",
        ];
        for case in cases {
            if let Ok(text) = Text::from_bytes(case, camino::Utf8Path::new("/x.ly")) {
                let _ = CstScanner.scan(&text);
            }
        }
    }

    proptest::proptest! {
        #[test]
        fn cst_scanner_never_panics_on_random_unicode(s in ".{0,500}") {
            if let Ok(text) = Text::from_str(&s) {
                let _ = CstScanner.scan(&text);
            }
        }
    }

    #[test]
    fn search_order_encodes_the_empirical_finding() {
        let including = VfsPath::new("/proj/sub").unwrap();
        let working = VfsPath::new("/proj").unwrap();
        let datadir = VfsPath::new("/opt/lilypond/share").unwrap();
        let include_path = VfsPath::new("/proj/lib").unwrap();

        let order = search_order(
            &including,
            &working,
            Some(&datadir),
            std::slice::from_ref(&include_path),
        );
        let dirs: Vec<VfsPath> = order.iter().map(|(path, _)| path.clone()).collect();

        assert_eq!(
            dirs,
            vec![
                including.clone(),
                working.clone(),
                datadir.join("ly").unwrap(),
                datadir.join("ps").unwrap(),
                datadir.join("scm").unwrap(),
                datadir.join("fonts/otf").unwrap(),
                datadir.join("fonts/svg").unwrap(),
                include_path.clone(),
            ]
        );
    }

    #[test]
    fn a_local_file_shadows_the_data_tree_which_shadows_an_include_path() {
        // Encodes finding 1: a `-I` directory can never shadow a file the data tree already
        // provides, and the including file's own directory wins over everything.
        let fs = MemoryFileSystem::new();
        fs.insert_str(VfsPath::new("/proj/sub/shared.ily").unwrap(), "local");
        fs.insert_str(
            VfsPath::new("/opt/lilypond/share/ly/shared.ily").unwrap(),
            "datatree",
        );
        fs.insert_str(VfsPath::new("/proj/lib/shared.ily").unwrap(), "includepath");

        let including = VfsPath::new("/proj/sub").unwrap();
        let working = VfsPath::new("/proj").unwrap();
        let datadir = VfsPath::new("/opt/lilypond/share").unwrap();
        let include_path = VfsPath::new("/proj/lib").unwrap();
        let order = search_order(
            &including,
            &working,
            Some(&datadir),
            std::slice::from_ref(&include_path),
        );

        let (resolved, kind) = resolve_one(&fs, "shared.ily", &order).unwrap();
        assert_eq!(resolved, VfsPath::new("/proj/sub/shared.ily").unwrap());
        assert_eq!(kind, SearchDirKind::Local);
    }

    #[test]
    fn the_data_tree_shadows_an_include_path_when_no_local_copy_exists() {
        let fs = MemoryFileSystem::new();
        fs.insert_str(
            VfsPath::new("/opt/lilypond/share/ly/shared.ily").unwrap(),
            "datatree",
        );
        fs.insert_str(VfsPath::new("/proj/lib/shared.ily").unwrap(), "includepath");

        let including = VfsPath::new("/proj/sub").unwrap();
        let working = VfsPath::new("/proj").unwrap();
        let datadir = VfsPath::new("/opt/lilypond/share").unwrap();
        let include_path = VfsPath::new("/proj/lib").unwrap();
        let order = search_order(
            &including,
            &working,
            Some(&datadir),
            std::slice::from_ref(&include_path),
        );

        let (resolved, kind) = resolve_one(&fs, "shared.ily", &order).unwrap();
        assert_eq!(
            resolved,
            VfsPath::new("/opt/lilypond/share/ly/shared.ily").unwrap()
        );
        assert_eq!(kind, SearchDirKind::DataTree);
    }

    #[test]
    fn an_unresolvable_include_returns_none() {
        let fs = MemoryFileSystem::new();
        let order = search_order(
            &VfsPath::new("/proj").unwrap(),
            &VfsPath::new("/proj").unwrap(),
            None,
            &[],
        );
        assert!(resolve_one(&fs, "nope.ily", &order).is_none());
    }

    fn id(raw: u32) -> ProjectFileId {
        ProjectFileId::from_raw(raw)
    }

    #[test]
    fn compilation_unit_of_is_deterministic_and_visits_each_file_once() {
        let mut builder = IncludeGraphBuilder::default();
        // 0 -> 1, 0 -> 2, 1 -> 2 (diamond; 2 must appear once, not twice).
        let site = |name: &str| IncludeSite {
            spelling: name.to_owned(),
            span: Span::empty(FILE_PLACEHOLDER, TextSize::ZERO),
            confident: true,
        };
        builder.add_resolved(id(0), id(1), site("a"));
        builder.add_resolved(id(0), id(2), site("b"));
        builder.add_resolved(id(1), id(2), site("c"));
        let (graph, diagnostics) = builder.finish();
        assert!(diagnostics.is_empty());

        let unit = graph.compilation_unit_of(id(0));
        assert_eq!(unit.entry, id(0));
        assert_eq!(unit.files, vec![id(0), id(1), id(2)]);
    }

    #[test]
    fn a_self_include_is_a_one_file_cycle() {
        let mut builder = IncludeGraphBuilder::default();
        let site = IncludeSite {
            spelling: "self.ily".to_owned(),
            span: Span::empty(FILE_PLACEHOLDER, TextSize::ZERO),
            confident: true,
        };
        builder.add_resolved(id(0), id(0), site);
        let (graph, diagnostics) = builder.finish();
        assert_eq!(graph.cycles().len(), 1);
        assert_eq!(graph.cycles()[0].files, vec![id(0)]);
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].code, INCLUDE_CYCLE);
    }

    #[test]
    fn a_two_file_cycle_is_detected() {
        let mut builder = IncludeGraphBuilder::default();
        let site = |name: &str| IncludeSite {
            spelling: name.to_owned(),
            span: Span::empty(FILE_PLACEHOLDER, TextSize::ZERO),
            confident: true,
        };
        builder.add_resolved(id(0), id(1), site("a"));
        builder.add_resolved(id(1), id(0), site("b"));
        let (graph, _diagnostics) = builder.finish();
        assert_eq!(graph.cycles().len(), 1);
        assert_eq!(graph.cycles()[0].files.len(), 2);
    }

    #[test]
    fn a_five_file_cycle_is_detected_and_terminates() {
        let mut builder = IncludeGraphBuilder::default();
        let site = |name: &str| IncludeSite {
            spelling: name.to_owned(),
            span: Span::empty(FILE_PLACEHOLDER, TextSize::ZERO),
            confident: true,
        };
        for i in 0..5u32 {
            builder.add_resolved(id(i), id((i + 1) % 5), site("next"));
        }
        let (graph, _diagnostics) = builder.finish();
        assert_eq!(graph.cycles().len(), 1);
        assert_eq!(graph.cycles()[0].files.len(), 5);

        // Must still terminate rather than diverge, matching LilyPond refusing the repeat.
        let unit = graph.compilation_unit_of(id(0));
        assert_eq!(unit.files.len(), 5);
    }

    #[test]
    fn a_diamond_has_no_cycle() {
        let mut builder = IncludeGraphBuilder::default();
        let site = |name: &str| IncludeSite {
            spelling: name.to_owned(),
            span: Span::empty(FILE_PLACEHOLDER, TextSize::ZERO),
            confident: true,
        };
        builder.add_resolved(id(0), id(1), site("a"));
        builder.add_resolved(id(0), id(2), site("b"));
        builder.add_resolved(id(1), id(3), site("c"));
        builder.add_resolved(id(2), id(3), site("d"));
        let (graph, _diagnostics) = builder.finish();
        assert!(graph.cycles().is_empty());
    }

    #[test]
    fn unresolved_includes_carry_their_searched_paths() {
        let mut builder = IncludeGraphBuilder::default();
        let searched = vec![
            VfsPath::new("/proj").unwrap(),
            VfsPath::new("/proj/lib").unwrap(),
        ];
        builder.add_unresolved(UnresolvedInclude {
            from: id(0),
            site: IncludeSite {
                spelling: "missing.ily".to_owned(),
                span: Span::empty(FILE_PLACEHOLDER, TextSize::ZERO),
                confident: true,
            },
            searched: searched.clone(),
        });
        let (graph, diagnostics) = builder.finish();
        assert_eq!(graph.unresolved().len(), 1);
        assert_eq!(graph.unresolved()[0].searched, searched);

        let unit = graph.compilation_unit_of(id(0));
        assert_eq!(unit.unresolved.len(), 1);

        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].code, UNRESOLVED_INCLUDE);
        assert_eq!(diagnostics[0].severity, Severity::Error);
        assert!(diagnostics[0].message.contains("missing.ily"));
        for path in &searched {
            assert!(diagnostics[0].message.contains(path.as_str()));
        }
    }

    #[test]
    fn unresolved_include_code_renders_as_lf3002() {
        assert_eq!(UNRESOLVED_INCLUDE.to_string(), "LF3002");
    }

    #[test]
    fn included_by_answers_who_includes_this_file() {
        let mut builder = IncludeGraphBuilder::default();
        let site = IncludeSite {
            spelling: "b.ily".to_owned(),
            span: Span::empty(FILE_PLACEHOLDER, TextSize::ZERO),
            confident: true,
        };
        builder.add_resolved(id(0), id(1), site);
        let (graph, _diagnostics) = builder.finish();
        assert_eq!(graph.includes_of(id(0)).len(), 1);
        assert_eq!(graph.included_by(id(1)).len(), 1);
        assert_eq!(graph.included_by(id(1))[0].from, id(0));
        assert!(graph.included_by(id(0)).is_empty());
    }
}
