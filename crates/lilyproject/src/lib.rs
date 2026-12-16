// SPDX-License-Identifier: MIT OR Apache-2.0

//! LilyPond projects and workspaces.
//!
//! # Charter
//!
//! **Owns**: the project domain model, the `lilyforge.toml` manifest with tolerant parsing and
//! positional diagnostics, manifest-less operation on plain folders, workspace scanning with
//! `.gitignore` awareness, the include graph with LilyPond's resolution order and cycle detection,
//! entry-point inference, an incrementally maintained index driven by VFS events, persisted
//! session state, project templates, and read-only VCS status.
//!
//! **Does not own**: compiling anything, and parsing LilyPond beyond what is needed to find
//! `\include` and `\version`.
//!
//! **Depends on**: `lilycore`, `lilytool`, `lilyparse` (`include::CstScanner` parses with
//! `lilyparse::parse` and reads its typed AST rather than scanning characters by hand — see
//! `crate::include`'s module documentation and `docs/PROJECTS.md` §3.1).
//!
//! The layer this crate belongs to, the crates it is permitted to depend on and the architectural
//! contracts it owes are defined in [`docs/ARCHITECTURE.md`][arch] §3.4. Those rules are enforced
//! mechanically by `cargo xtask check-layers` against `layers.toml`; they are not a review
//! obligation.
//!
//! # Module map
//!
//! ```text
//! lilyproject
//! ├── model     Workspace, Project, ProjectFile, ProjectFileId, FileRole, EntryPoint
//! ├── manifest  Manifest, tolerant parsing with spans, comment-preserving writing, migration
//! ├── scan      the workspace walk, ignore handling, classification
//! ├── include   IncludeScanner, CstScanner, IncludeSite, IncludeGraph, CompilationUnit
//! ├── index     ProjectIndex, IndexDelta, VFS event application
//! ├── recovery  versioned dirty-buffer journal and session exit marker
//! ├── session   SessionState, atomic persistence, recents
//! ├── snippet   versioned builtin/user/workspace/project snippets
//! ├── template  the six embedded templates and their instantiation
//! ├── trust     TrustLevel and the user's list of approved projects
//! ├── instrumentation  EnsembleSpec, the instrument catalogue, project generation and creation
//! ├── vcs       read-only git status through gix
//! └── error     ProjectError
//! ```
//!
//! # Opening a project
//!
//! ```
//! use lilycore::cancel::CancellationToken;
//! use lilycore::vfs::{Vfs, VfsPath};
//! use lilyproject::model::{OpenOptions, Project};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let (mut vfs, fs) = Vfs::in_memory();
//! fs.insert_str(VfsPath::new("/scores/song.ly")?, "\\version \"2.24.0\"\n{ c4 }\n");
//!
//! let token = CancellationToken::new();
//! let root = VfsPath::new("/scores")?;
//! let (project, diagnostics) = Project::open(&root, &mut vfs, &OpenOptions::default(), &token)?;
//!
//! assert!(project.manifest().is_synthetic());
//! assert!(diagnostics.is_empty());
//! # Ok(())
//! # }
//! ```
//!
//! [arch]: https://github.com/LilyForge/LilyForge/blob/main/docs/ARCHITECTURE.md

// `docs/CONVENTIONS.md` §1.1 requires both at every crate root. They duplicate the
// workspace lint table on purpose: a reader of this file should not have to open the
// root manifest to learn that undocumented items and `unsafe` are refused here.
#![deny(missing_docs)]
#![forbid(unsafe_code)]

pub mod error;
pub mod include;
pub mod index;
pub mod instrumentation;
pub mod manifest;
pub mod model;
pub mod recovery;
mod scan;
pub mod session;
pub mod snippet;
pub mod target;
pub mod template;
pub mod trust;
pub mod vcs;

pub use error::{ProjectError, Result};
pub use scan::{WalkLimits, ATOMIC_WRITE_TMP_PREFIX};
pub use target::{
    available_profiles, default_target, targets, BuildTarget, BuildTargetId, TargetUnavailable,
};
