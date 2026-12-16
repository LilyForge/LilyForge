# `lilyproject`

> **Domain layer** of the [LilyForge](../../README.md) ecosystem · **Status**: implemented

Owns the project domain model, the `lilyforge.toml` manifest with tolerant parsing and positional diagnostics, manifest-less operation on plain folders, workspace scanning with `.gitignore` awareness, the include graph with LilyPond's resolution order and cycle detection, entry-point inference, an incrementally maintained index driven by VFS events, persisted session state, project templates, generated projects from a versioned instrumentation specification, read-only VCS status, and the versioned scoped snippet registry. It does not own compiling anything, nor parsing LilyPond beyond what is needed to find `\include` and `\version`.

The full reference is [`docs/PROJECTS.md`](../../docs/PROJECTS.md): the manifest schema key by key, the include resolution order with the measurement that established it, entry-point inference, session state, templates, and the `LF1xxx` diagnostic catalogue.

The dependency rules that constrain this crate are defined in
[docs/ARCHITECTURE.md](../../docs/ARCHITECTURE.md) §2.1 and enforced in CI by
`cargo xtask check-layers`. `lilyproject` depends only on `lilycore` and `lilytool`.

## Module map

```text
lilyproject
├── model     Workspace, Project, ProjectFile, ProjectFileId, FileRole, EntryPoint
├── manifest  Manifest, tolerant parsing with spans, comment-preserving writing, migration
├── scan      the workspace walk, ignore handling, classification
├── include   IncludeScanner, LineScanner, IncludeSite, IncludeGraph, CompilationUnit
├── index     ProjectIndex, IndexDelta, VFS event application
├── session   SessionState, atomic persistence, recents
├── template  the six embedded templates and their instantiation
├── instrumentation  EnsembleSpec, catalogue and presets, validation, generation, atomic creation
├── snippet   versioned model, validation, precedence, preview, persistence and recovery
├── vcs       read-only git status through gix
└── error     ProjectError
```

## API reference

The crate is not published yet — publication comes with the first public release. Build the
rustdoc locally:

```bash
cargo doc --package lilyproject --no-deps --open
```

## Opening a project

```rust
use lilycore::cancel::CancellationToken;
use lilycore::vfs::{Vfs, VfsPath};
use lilyproject::model::{OpenOptions, Project};

let (mut vfs, fs) = Vfs::in_memory();
fs.insert_str(VfsPath::new("/scores/song.ly")?, "\\version \"2.24.0\"\n{ c4 }\n");

let token = CancellationToken::new();
let root = VfsPath::new("/scores")?;
let (project, diagnostics) = Project::open(&root, &mut vfs, &OpenOptions::default(), &token)?;
```

## Testing

```bash
cargo test -p lilyproject --all-features
```

Every unit test runs against `lilycore::vfs::MemoryFileSystem` — no real filesystem anywhere,
per the crate's own non-functional requirement. `template.rs`'s
`every_template_compiles_with_no_warnings` and `vcs.rs`'s repository tests are the exceptions:
templates are proved against a real LilyPond (skipped with a clear message when none is found),
and VCS status needs a real `git` repository to inspect.
