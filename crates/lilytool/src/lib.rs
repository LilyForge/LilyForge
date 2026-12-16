// SPDX-License-Identifier: MIT OR Apache-2.0

//! LilyPond toolchain discovery for the LilyForge ecosystem.
//!
//! # Charter
//!
//! **Owns**: finding LilyPond installations and establishing facts about them — binary path,
//! version, Guile version, resolved data tree, capability probing of supported backends and `-d`
//! options, discovery of `convert-ly`, a registry of several versions, and caching of these
//! results.
//!
//! **Does not own**: running builds. `lilytool` may execute `lilypond` to *ask it questions*; it
//! never compiles a score. The process manager — streaming output, process-tree termination,
//! backpressure, the trust policy for untrusted Scheme — is `lilybuild`'s, and [`exec`] documents
//! the boundary it must not cross.
//!
//! **Depends on**: `lilycore`.
//!
//! The layer this crate belongs to, the crates it is permitted to depend on and the architectural
//! contracts it owes are defined in [`docs/ARCHITECTURE.md`][arch] §3.2. Those rules are enforced
//! mechanically by `cargo xtask check-layers` against `layers.toml`; they are not a review
//! obligation.
//!
//! # Why this is a crate of its own
//!
//! `lilybuild` needs to know where LilyPond is in order to invoke it. `lilyparse` needs to know
//! where its data tree is in order to extract the builtin database. `groblens` needs to know where
//! its Scheme modules are in order to write a probe against them. Putting that knowledge in
//! `lilybuild` would force `lilyparse` to depend on a process manager to read a Scheme file, which
//! [`docs/ARCHITECTURE.md`][arch] §2.1(3) forbids and `cargo xtask check-layers` refuses. So it
//! lives here, beneath all three.
//!
//! # Module map
//!
//! ```text
//! lilytool
//! ├── error       ToolError, Result                          (depends on: identify)
//! ├── exec        ProbeOptions, the probe-invocation helper   (error, identify)
//! ├── capability  Capabilities, Backend, OptionInfo           (cache)
//! ├── cache       CapabilityCache, BinaryFingerprint          (error, identify)
//! ├── identify    Toolchain, LilyPondVersion, Companions      (cache, capability, discovery, exec)
//! ├── discovery   ToolchainDiscovery, DiscoverySource, …      (cache, error, exec, identify)
//! ├── docs        DocumentationDiscovery, DocumentationRoot   (identify)
//! │   ├── texinfo  the manual-page reader                      (—)
//! │   ├── index    DocumentationIndex, DocQuery                (docs, texinfo, error, identify)
//! │   ├── cache    DocumentationCache, …Fingerprint            (docs, index, error, identify)
//! │   ├── serve    what the documentation scheme may serve     (error)
//! │   └── manual   LilyForgeManual, `manual` feature           (index, texinfo, serve)
//! ├── registration Registrations, RegistrationStore            (error)
//! ├── registry    ToolchainRegistry, VersionRequirement       (cache, discovery, identify,
//! │                                                            registration)
//! └── resolve     precedence, Compatibility, the explanation  (identify, registration, registry)
//! ```
//!
//! The module graph is not a strict hierarchy the way `lilycore`'s is, because [`identify`] and
//! [`cache`] are genuinely mutually recursive: a cache entry *is* an identification, and an
//! identification consults the cache. Splitting them would mean a third module holding one struct.
//! [`error`] has a module of its own, following `lilycore`'s precedent that a crate's error type
//! gets its own module.
//!
//! # Feature matrix
//!
//! | Feature | Default | Enables |
//! |---|---|---|
//! | `serde` | off | `serde` derives on the types that carry a [`VfsPath`](lilycore::vfs::VfsPath): [`Toolchain`], [`Companions`], [`RejectedCandidate`], [`DiscoveryReport`]. Implies `lilycore/serde` |
//!
//! Everything else — [`Capabilities`], [`OptionInfo`], [`Backend`], [`LilyPondVersion`],
//! [`BinaryFingerprint`], [`ProbedFacts`], [`DiscoverySource`], [`IdentificationChannel`],
//! [`VersionRequirement`] — derives `serde` **unconditionally**, because the capability cache is a
//! serialised file and those are what it stores. The `serde` *crate* is therefore a mandatory
//! dependency and the `serde` *feature* gates only the derives that need `lilycore`'s own. This is
//! `lilycore`'s arrangement, for `lilycore`'s reason: an implementation that is load-bearing is not
//! optional.
//!
//! # Contracts this crate owes
//!
//! - **No `unsafe`.** `#![forbid(unsafe_code)]`.
//! - **No panics on any input.** A missing LilyPond, a hung binary, an unreadable data tree and a
//!   corrupt cache are all typed outcomes. There is no `unwrap`, `expect` or `panic!` outside test
//!   and benchmark code.
//! - **No version-number lookup tables.** What an installation supports is what it said it
//!   supports. See [`capability`].
//! - **Cancellation and blocking are documented at every call site** that does either
//!   (contracts AC-3 and AC-5).
//! - **Only regular files are executed**, and only ones a documented precedence layer produced.
//!   See [`discovery`].
//!
//! [arch]: https://github.com/LilyForge/LilyForge/blob/main/docs/ARCHITECTURE.md
//!
//! # Example
//!
//! Discovering the installations on this machine, choosing one, and asking it a question — which is
//! most of the crate in one page. It runs on a machine with no LilyPond, where it finds none and
//! says so, which is the outcome the ecosystem has to survive.
//!
//! ```
//! use lilycore::cancel::CancellationToken;
//! use lilycore::vfs::VfsPath;
//! use lilytool::{Backend, DiscoveryOptions, ToolchainRegistry, VersionRequirement};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! // The application owns the registry. There is no global one.
//! let cache_dir = VfsPath::new(std::env::temp_dir().to_str().unwrap_or("/tmp"))?
//!     .join("lilyforge-doctest-cache")?;
//! let mut registry = ToolchainRegistry::new(cache_dir);
//!
//! let token = CancellationToken::new();
//! registry.discover(&DiscoveryOptions::default(), &token)?;
//!
//! // A machine with no LilyPond is a normal machine, not an error.
//! if let Some(toolchain) = registry.select(&VersionRequirement::AtLeast("2.24".parse()?)) {
//!     assert!(toolchain.version() >= "2.24".parse()?);
//!     // The data tree is verified to exist and to contain the two directories the ecosystem
//!     // reads: `lilyparse`'s builtin database is extracted from `scm`, and `groblens` writes
//!     // its probe against it.
//!     assert!(toolchain.scm_dir().as_str().ends_with("scm"));
//!     // Capabilities are probed, never assumed from the version number.
//!     let _ = toolchain.capabilities().supports_backend(&Backend::Svg);
//! }
//!
//! // Every candidate that was considered and refused is reportable, so that "why isn't my
//! // LilyPond detected?" has an answer.
//! for rejected in registry.rejected() {
//!     eprintln!("{}: {}", rejected.path, rejected.reason);
//! }
//! # Ok(())
//! # }
//! ```

// `docs/CONVENTIONS.md` §1.1 requires both at every crate root. They duplicate the
// workspace lint table on purpose: a reader of this file should not have to open the
// root manifest to learn that undocumented items and `unsafe` are refused here.
#![deny(missing_docs)]
#![forbid(unsafe_code)]

pub mod cache;
pub mod capability;
pub mod discovery;
pub mod docs;
pub mod error;
pub mod exec;
pub mod identify;
pub mod registration;
pub mod registry;
pub mod resolve;

pub use crate::cache::{BinaryFingerprint, CapabilityCache};
pub use crate::capability::{Backend, Capabilities, OptionInfo, ParseFailure, REQUIRED_OPTIONS};
pub use crate::discovery::{
    Candidate, DiscoveryOptions, DiscoveryReport, DiscoverySource, Enumeration, Environment,
    Platform, RejectedCandidate, ToolchainDiscovery, UnresolvedBinding,
};
pub use crate::docs::cache::{DocumentationCache, DocumentationFingerprint};
pub use crate::docs::index::{
    DocEntry, DocHit, DocQuery, DocumentationIndex, MatchKind, INDEXED_MANUALS,
};
pub use crate::docs::texinfo::{Reference, SectionLevel};
pub use crate::docs::{
    DocumentationDiscovery, DocumentationFormat, DocumentationProblem, DocumentationReport,
    DocumentationRoot, DocumentationSource, OpenedDocumentation, RejectedRoot, VersionMatch,
    MISSING_DOCUMENTATION_ADVICE,
};
pub use crate::error::{Result, ToolError};
pub use crate::exec::{ProbeOptions, DEFAULT_TIMEOUT, MINIMUM_SUPPORTED_VERSION};
pub use crate::identify::{
    Companions, IdentificationChannel, LilyPondVersion, ProbedFacts, Toolchain, VersionParseError,
};
pub use crate::registration::{
    canonical_binary, RegistrationOutcome, RegistrationStore, Registrations, ToolchainRegistration,
};
pub use crate::registry::{RequirementParseError, ToolchainRegistry, VersionRequirement};
pub use crate::resolve::{
    resolve, BindingScope, Compatibility, ResolutionStep, ScopedBinding, SelectionOrigin,
    StepOutcome, ToolchainResolution,
};
