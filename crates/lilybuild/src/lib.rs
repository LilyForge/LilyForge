// SPDX-License-Identifier: MIT OR Apache-2.0

//! Compilation of LilyPond sources, and everything that follows from it.
//!
//! # Charter
//!
//! **Owns**: invoking LilyPond as an external process: command-line construction with options
//! validated against `lilytool` capabilities; asynchronous process management with streaming
//! output capture, timeouts and process-tree termination; parsing LilyPond output into
//! `Diagnostic` values; the content-addressed artifact cache; the scheduler with debounce,
//! coalescing and cancellation of superseded builds; watch mode; fast preview builds; point and
//! click with unit normalisation of textedit URIs; the trust policy and resource limits for
//! executing untrusted Scheme; and `convert-ly` integration.
//!
//! **Does not own**: understanding the source it compiles. `lilybuild` never parses LilyPond
//! syntax; that is `lilyparse`.
//!
//! **Depends on**: `lilycore`, `lilytool`, `lilyproject`.
//!
//! The layer this crate belongs to, the crates it is permitted to depend on and the architectural
//! contracts it owes are defined in [`docs/ARCHITECTURE.md`][arch] §3.5. Those rules are enforced
//! mechanically by `cargo xtask check-layers` against `layers.toml`; they are not a review
//! obligation.
//!
//! # Status
//!
//! **The core**: the build vocabulary, argument-vector construction with capability validation, the
//! process manager, the output parser, artifact prediction, and the `lilyforge build` command.
//! `docs/BUILDS.md` is the reference for all of it, in depth this rustdoc does not repeat.
//!
//! **The pipeline around it**: the content-addressed artifact store and cache (`cache`), the
//! scheduler with debounce, coalescing, cancellation of superseded builds and bounded
//! priority-aware concurrency (`scheduler`), watch mode (`watch`), the preview/full tier choice
//! (`preview`), `textedit:` URI parsing and the bidirectional source map (`pointclick`), the trust
//! policy and resource limits (`trust`), and LilyPond version resolution with `convert-ly`
//! integration (`version`). See `docs/SECURITY-BUILD.md` for the trust model in full and
//! `docs/BUILDS.md` for the cache, scheduler and preview vocabulary.
//!
//! # Module map
//!
//! ```text
//! lilybuild                              (depends on: lilycore, lilytool, lilyproject)
//! ├── request     BuildRequest, BuildProfile, DOptionValue, LogLevel
//! ├── cmdline     CommandLine, capability validation, environment, locale, fingerprint
//! ├── process     Builder: spawn, stream, backpressure, timeout, tree termination
//! ├── progress    BuildPhase, ProgressSink
//! ├── parse       parse_output: diagnostics, positions, Guile trailers, BuildMeta
//! ├── artifact    Artifact, ArtifactKind, prediction and confirmation
//! ├── outcome     BuildOutcome, BuildStatus, Invocation, RawLog
//! ├── cache       BuildCacheKey, ArtifactStore, CachedOutcome, GC
//! ├── scheduler   Scheduler, BuildTarget, Priority, Runner, debounce and coalescing
//! ├── watch       watch(), WatchOptions, include-graph fan-out
//! ├── preview     BuildTier, the caller-visible preview/full choice
//! ├── pointclick  TexteditUri, SourceMap, SvgRegion, the CHAR/COLUMN conversion
//! ├── trust       TrustLevel, TrustConfirmation, ResourceLimits
//! ├── version     resolve_version, convert-ly integration
//! └── error       BuildError, ValidationError
//! ```
//!
//! `parse` is a pure function over lines — no filesystem, no process, no clock — with one
//! documented exception; see that module's own documentation. This is what makes the golden log
//! corpus in `tests/logs/` exercise it without a real LilyPond, and what lets differential
//! conformance testing reuse it.
//!
//! # Feature matrix
//!
//! | Feature | Default | Enables |
//! |---|---|---|
//! | `serde` | off | `serde` derives on [`outcome::BuildOutcome`] and its parts, implying `lilycore/serde` and `lilytool/serde`. The CLI's `--json` and `lilybridge`'s DTOs need it |
//!
//! # Contracts this crate owes
//!
//! - **No `unsafe`.** `#![forbid(unsafe_code)]`. Process-tree termination is achieved through
//!   `command-group`, which encapsulates the platform calls; see `crate::process`'s documentation.
//! - **No panics on any input** (EH-1). A missing binary, a hung child, a killed child, a full
//!   disk, an unreadable output directory, a log in an unexpected language and truncated UTF-8 are
//!   all typed outcomes.
//! - **A failing LilyPond invocation is not an error** (EH-4). It is a [`outcome::BuildOutcome`]
//!   with `status: Failed`.
//! - **Cancellation and blocking are documented at every call site** that does either
//!   (contracts AC-3 and AC-5).
//! - `lilybuild` depends only on `lilycore`, `lilytool` and `lilyproject`, and must never acquire a
//!   dependency on `lilyparse` — `layers.toml` forbids the edge and `cargo xtask check-layers`
//!   enforces it.
//!
//! [arch]: https://github.com/LilyForge/LilyForge/blob/main/docs/ARCHITECTURE.md
//!
//! # Example
//!
//! Constructing a `CommandLine` and inspecting it — no process is spawned in this doctest.
//!
//! ```
//! use std::collections::BTreeMap;
//!
//! use lilybuild::cmdline::CommandLine;
//! use lilybuild::request::{BuildProfile, BuildRequest};
//! use lilycore::vfs::VfsPath;
//! use lilyproject::include::CompilationUnit;
//! use lilyproject::model::ProjectFileId;
//! use lilytool::{Capabilities, DiscoverySource, LilyPondVersion, Toolchain};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let entry = ProjectFileId::from_raw(0);
//! let entry_path = VfsPath::new("/scores/hymn.ly")?;
//! let mut paths = BTreeMap::new();
//! paths.insert(entry, entry_path);
//!
//! let capabilities = Capabilities::from_option_help(
//!     "Options supported by `ly:set-option':\n  point-and-click (#t)  x\n  \
//!      backend ('ps)  Possible values are 'ps, 'cairo, and 'svg.\n",
//! )?;
//! let toolchain = Toolchain::from_parts(
//!     VfsPath::new("/opt/lilypond/bin/lilypond")?,
//!     LilyPondVersion::new(2, 26, 0),
//!     VfsPath::new("/opt/lilypond/share/lilypond")?,
//!     capabilities.clone(),
//!     DiscoverySource::Path,
//! );
//!
//! let request = BuildRequest {
//!     unit: CompilationUnit {
//!         entry,
//!         files: vec![entry],
//!         system_includes: Vec::new(),
//!         unresolved: Vec::new(),
//!     },
//!     paths,
//!     profile: BuildProfile::default_svg(),
//!     toolchain,
//!     working_dir: VfsPath::new("/scores")?,
//!     output_dir: VfsPath::new("/scores/out")?,
//!     include_paths: Vec::new(),
//!     timeout: None,
//!     approval: lilybuild::trust::Approval::for_level(lilybuild::trust::TrustLevel::Trusted),
//! };
//!
//! let cmdline = CommandLine::build(&request, &capabilities).map_err(|errors| {
//!     format!("{} validation problem(s)", errors.len())
//! })?;
//! assert!(cmdline.argv().iter().any(|arg| arg == "-dbackend=svg"));
//! assert!(cmdline.argv().last().is_some_and(|arg| arg.ends_with("hymn.ly")));
//! # Ok(())
//! # }
//! ```

// `docs/CONVENTIONS.md` §1.1 requires both at every crate root. They duplicate the
// workspace lint table on purpose: a reader of this file should not have to open the
// root manifest to learn that undocumented items and `unsafe` are refused here.
#![deny(missing_docs)]
#![forbid(unsafe_code)]

pub mod artifact;
mod backend;
pub mod cache;
pub mod cmdline;
pub mod error;
pub mod outcome;
pub mod parse;
pub mod pointclick;
pub mod preview;
pub mod process;
pub mod progress;
pub mod request;
pub mod scheduler;
pub mod trust;
pub mod version;
pub mod watch;

pub use crate::artifact::{Artifact, ArtifactKind};
pub use crate::cache::{
    ArtifactStore, BuildCacheKey, CacheQuota, CacheStats, CachedOutcome, GcReport,
};
pub use crate::cmdline::CommandLine;
pub use crate::error::{BuildError, Result, ValidationError};
pub use crate::outcome::{BuildOutcome, BuildStatus, Invocation, RawLog};
pub use crate::parse::{parse_output, BuildMeta, ParseContext};
pub use crate::pointclick::{
    ParseFailure, PointClickError, SourceMap, SourceMapEntry, SvgRegion, TexteditUri,
};
pub use crate::preview::{build as preview_build, BuildTier};
pub use crate::process::{Builder, LogLine, LogSink, Stream};
pub use crate::progress::{BuildPhase, ProgressSink};
pub use crate::request::{BuildProfile, BuildRequest, DOptionValue, LogLevel};
pub use crate::scheduler::{
    BuildSinks, BuildTarget, CacheOutcome, LastDispatch, Priority, RealRunner, Runner, Scheduler,
    SchedulerOptions, TargetStatus,
};
pub use crate::trust::{
    confine, isolated_working_dir, AlwaysConfirm, Approval, NeverConfirm, ResourceLimits,
    TrustConfirmation, TrustDecision, TrustLevel,
};
pub use crate::version::{
    apply_conversion, resolve_version, suggest_conversion, ConversionOutcome, ConversionProposal,
    VersionResolution,
};
pub use crate::watch::{watch, WatchOptions};
