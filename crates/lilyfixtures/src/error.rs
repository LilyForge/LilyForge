// SPDX-License-Identifier: MIT OR Apache-2.0

//! What can go wrong loading or using the corpus.
//!
//! Every variant names the fixture as well as the path. A test failing because "no such file" is a
//! test whose author now has to work out which of a hundred fixtures it was; a test failing because
//! "fixture `errors/unknown-command` is unreadable" is a test that has already told them.

use camino::Utf8PathBuf;

/// The result of a `lilyfixtures` operation.
pub type Result<T> = std::result::Result<T, FixtureError>;

/// Everything that can go wrong inside `lilyfixtures`.
#[derive(Debug, thiserror::Error)]
pub enum FixtureError {
    /// The corpus directory is not where it should be.
    #[error(
        "no fixture corpus at {root}; set {} to point at one",
        crate::corpus::CORPUS_DIR_VAR
    )]
    NoCorpus {
        /// Where it was looked for.
        root: Utf8PathBuf,
    },

    /// The manifest could not be read.
    #[error("cannot read the fixture manifest at {path}")]
    ManifestUnreadable {
        /// The manifest.
        path: Utf8PathBuf,
        /// The operating system's reason.
        #[source]
        source: std::io::Error,
    },

    /// The manifest is not valid TOML, or does not have the shape this crate expects.
    #[error("the fixture manifest at {path} cannot be read: {reason}")]
    ManifestMalformed {
        /// The manifest.
        path: Utf8PathBuf,
        /// What the parser objected to, including the position where it has one.
        reason: String,
    },

    /// The manifest was written to a newer schema than this build understands.
    ///
    /// Refused rather than half-read, because a newer schema may have moved the meaning of a field
    /// this build would otherwise read confidently and wrongly.
    #[error(
        "the fixture manifest at {path} is schema version {found}, and this build understands \
         version {supported}"
    )]
    UnsupportedManifestVersion {
        /// The manifest.
        path: Utf8PathBuf,
        /// Its declared version.
        found: u32,
        /// The newest this build reads.
        supported: u32,
    },

    /// A fixture's file could not be read.
    #[error("fixture `{id}` at {path} cannot be read")]
    Unreadable {
        /// The fixture.
        id: String,
        /// Its file.
        path: Utf8PathBuf,
        /// The operating system's reason.
        #[source]
        source: std::io::Error,
    },

    /// A fixture's file is not valid UTF-8.
    ///
    /// A real possibility rather than a formality: the `encoding` category exists to hold files
    /// whose bytes are the point, and one of them being genuinely undecodable would be a defect in
    /// the corpus that this variant names.
    #[error("fixture `{id}` at {path} is not valid UTF-8: invalid from byte {valid_up_to}")]
    NotUtf8 {
        /// The fixture.
        id: String,
        /// Its file.
        path: Utf8PathBuf,
        /// The offset of the first byte that is not part of a valid sequence.
        valid_up_to: usize,
    },

    /// A generated fixture could not be written.
    #[error("cannot generate fixture `{id}` at {path}")]
    Generate {
        /// The fixture.
        id: String,
        /// Where it was to be written.
        path: Utf8PathBuf,
        /// The operating system's reason.
        #[source]
        source: std::io::Error,
    },

    /// A temporary tree could not be built.
    #[error("cannot materialise fixtures into a temporary tree")]
    Materialise {
        /// The operating system's reason.
        #[source]
        source: std::io::Error,
    },

    /// A path that came out of the corpus is not one `lilycore` will accept.
    ///
    /// In practice: a temporary directory whose path is not valid UTF-8, which `camino` refuses at
    /// the boundary rather than lossily converting.
    #[error(transparent)]
    Core(#[from] lilycore::error::CoreError),

    /// Compiling a fixture failed for a reason that is not the fixture's fault.
    ///
    /// Distinct from a fixture that LilyPond rejects, which is an *outcome* and never an error. This
    /// is the LilyPond process failing to run at all.
    #[error("cannot run {binary} to verify fixture `{id}`")]
    Compile {
        /// The fixture.
        id: String,
        /// The binary that would not run.
        binary: Utf8PathBuf,
        /// The operating system's reason.
        #[source]
        source: std::io::Error,
    },
}
