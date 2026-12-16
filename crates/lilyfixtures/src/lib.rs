// SPDX-License-Identifier: MIT OR Apache-2.0

//! The shared `.ly` test corpus and harness for the LilyForge ecosystem.
//!
//! # Charter
//!
//! **Owns**: the shared corpus of `.ly` fixtures — minimal files, exotic syntax, markup, lyrics,
//! chord mode, embedded Scheme, files with expected errors, large real scores — categorised and
//! addressable by name, plus the harness for tests requiring a real LilyPond installation.
//!
//! **Does not own**: the tests themselves, which live with the code they test.
//!
//! **Depends on**: `lilycore` and `lilytool`. It is a dev-dependency of other crates and never a
//! runtime one — `layers.toml` refuses a normal dependency on it, with one narrow, named exception
//! for `apps/lilyforge-cli`'s optional `fixtures` feature, which is recorded there.
//!
//! The layer this crate belongs to, the crates it is permitted to depend on and the architectural
//! contracts it owes are defined in [`docs/ARCHITECTURE.md`][arch] §3.3.
//!
//! # Why a shared corpus, and why now
//!
//! Every crate in the workspace writes tests. Without a common corpus each of them invents its own,
//! and the **differential testing** `lilyparse`'s conformance depends on — everything LilyPond
//! accepts must parse, everything it rejects must produce a diagnostic — becomes impossible,
//! because there is no single set of inputs both sides are measured against.
//!
//! Building it **before any parser exists** is deliberate and is the point. A corpus assembled
//! after the parser is a corpus that has been quietly shaped to whatever the parser happens to
//! handle, and it will report a conformance figure that means nothing.
//!
//! # Module map
//!
//! ```text
//! lilyfixtures
//! ├── error     FixtureError, Result                       (depends on: corpus)
//! ├── corpus    Corpus, Fixture, FixtureMeta, FixtureFilter (error, generate)
//! ├── generate  the `large` category's generator            (corpus, error)
//! ├── harness   TempTree, materialise, memory_vfs           (corpus, error)
//! ├── verify    expectations checked against real LilyPond  (corpus, error, harness)
//! ├── gate      require_lilypond, every_lilypond, visible skip (nothing)
//! └── snapshot  the `insta` naming convention               (corpus)
//! ```
//!
//! # Contracts this crate owes
//!
//! - **No `unsafe`.** `#![forbid(unsafe_code)]`.
//! - **No panics.** A missing corpus, a malformed manifest and an unreadable fixture are typed
//!   outcomes.
//! - **A skipped test is never a passing one.** See [`gate`].
//! - **Nothing is written into the corpus.** Every compilation happens in a temporary tree that is
//!   removed afterwards. See [`harness`].
//! - **Every declared expectation has been observed**, and [`verify()`](verify()) observes it again.
//!
//! [arch]: https://github.com/LilyForge/LilyForge/blob/main/docs/ARCHITECTURE.md
//!
//! # Example
//!
//! Selecting a subset, reading it into memory, and gating the part that needs a compiler — which is
//! the shape almost every consumer takes.
//!
//! ```no_run
//! use lilyfixtures::{Category, Corpus, ExpectationKind, FixtureFilter, memory_vfs, require_lilypond};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let corpus = Corpus::load()?;
//!
//! // Everything LilyPond rejects, for a test that every one of them yields a diagnostic.
//! let rejected = corpus.select(
//!     &FixtureFilter::new().with_expectation(ExpectationKind::FailsToCompile),
//! );
//! assert!(!rejected.is_empty());
//!
//! // The markup category, in memory, with no filesystem involved from here on.
//! let markup = corpus.select(&FixtureFilter::new().with_category(Category::Markup));
//! let _vfs = memory_vfs(&markup)?;
//!
//! // The part that needs a real LilyPond announces itself when it cannot run.
//! if let Some(toolchain) = require_lilypond() {
//!     let report = lilyfixtures::verify(&toolchain, &markup)?;
//!     assert!(report.is_clean(), "{:?}", report.disagreements());
//! }
//! # Ok(())
//! # }
//! ```

// `docs/CONVENTIONS.md` §1.1 requires both at every crate root. They duplicate the
// workspace lint table on purpose: a reader of this file should not have to open the
// root manifest to learn that undocumented items and `unsafe` are refused here.
#![deny(missing_docs)]
#![forbid(unsafe_code)]

pub mod corpus;
pub mod error;
pub mod gate;
pub mod generate;
pub mod harness;
pub mod projects;
pub mod run;
pub mod snapshot;
pub mod verify;

pub use crate::corpus::{
    Category, Corpus, Expectation, ExpectationKind, Fixture, FixtureFilter, FixtureMeta,
    FixtureSource, CORPUS_DIR_VAR, MANIFEST_FILE, MANIFEST_VERSION,
};
pub use crate::error::{FixtureError, Result};
pub use crate::gate::{every_lilypond, lilypond_available, require_lilypond, SKIP_VARIABLE};
pub use crate::harness::{materialise, memory_texts, memory_vfs, TempTree, MEMORY_ROOT};
pub use crate::projects::{materialise_project, ProjectFixture, PROJECTS_MANIFEST_FILE};
pub use crate::run::run_lilypond;
pub use crate::snapshot::{fixture_snapshot_name, insta_settings, snapshot_name};
pub use crate::verify::{verify, Verification, VerificationReport};
