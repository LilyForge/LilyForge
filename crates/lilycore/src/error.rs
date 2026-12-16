// SPDX-License-Identifier: MIT OR Apache-2.0

//! The crate's own error type, and the house style every LilyForge error message follows.
//!
//! # What this module is not
//!
//! It is **not** an ecosystem-wide error supertype, and there is deliberately no shared error
//! trait. [`docs/CONVENTIONS.md`][conv] §1.2 requires every crate to define its own `thiserror`
//! enum; what `lilycore` contributes is the *vocabulary* those enums carry — [`FileId`], [`Span`],
//! [`VfsPath`] — not a common ancestor for them. A supertype would force nine crates to agree on
//! one variant list and would make every one of them recompile when any other gained a failure
//! mode.
//!
//! [`FileId`]: crate::id::FileId
//! [`Span`]: crate::span::Span
//! [`VfsPath`]: crate::vfs::VfsPath
//!
//! # Why the variants carry `camino` paths and raw integers
//!
//! [`docs/ARCHITECTURE.md`][arch] §3.1, as refined by the module map in the crate documentation,
//! places `error` at the bottom of this crate with no dependency on any sibling module. A variant
//! carrying a [`Span`] or a [`VfsPath`] would invert that order, so the variants carry
//! [`Utf8PathBuf`] and plain offsets instead. The one place this shows is
//! [`CoreError::UnknownFileId`], whose message names the raw identifier and then explains why a
//! raw identifier is all it can name.
//!
//! # Message house style
//!
//! Every `Display` string in this crate — and, by convention, in every LilyForge crate — obeys
//! four rules, so that messages compose when one error is wrapped in another and so that they read
//! correctly when embedded mid-sentence in a diagnostic or a log line:
//!
//! 1. **Lower-case start.** `invalid range`, never `Invalid range`. An error message is a fragment,
//!    not a sentence, and it is routinely printed after a prefix.
//! 2. **No trailing full stop.** The consumer adds punctuation if it wants any.
//! 3. **No `failed to` prefix when the source error already says what failed.** `cannot read
//!    /score.ly` followed by the operating system's own `No such file or directory` reads once;
//!    `failed to read file: failed to open: No such file...` reads three times.
//! 4. **Name the actionable particular.** The path, the offset, the offending value, the expected
//!    shape. A message the reader cannot act on is a defect, not a terse style choice
//!    ([`docs/CONVENTIONS.md`][conv] EH-3).
//!
//! [conv]: https://github.com/LilyForge/LilyForge/blob/main/docs/CONVENTIONS.md
//! [arch]: https://github.com/LilyForge/LilyForge/blob/main/docs/ARCHITECTURE.md

use std::fmt;

use camino::Utf8PathBuf;

/// The result of any fallible `lilycore` operation.
///
/// Downstream crates define their own alias over their own error type; this one is not a shared
/// convention, only this crate's shorthand.
pub type Result<T> = std::result::Result<T, CoreError>;

/// Everything that can go wrong inside `lilycore`.
///
/// One variant per genuine failure mode, each carrying the context needed to act on it. There is
/// no catch-all `Other(String)`: a failure that does not fit a variant is a failure this crate has
/// not thought about, and adding the variant is the fix.
///
/// The enum is **not** `#[non_exhaustive]`. [`docs/CONVENTIONS.md`][conv] §1.2 values matchability
/// — the whole reason library errors are not stringly-typed is so that a caller can branch on them
/// — and `lilyls` in particular maps these onto LSP responses variant by variant. Gaining a
/// variant is therefore a semantic-versioning event, adjudicated by the versioning policy
/// establishes.
///
/// [conv]: https://github.com/LilyForge/LilyForge/blob/main/docs/CONVENTIONS.md
#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    /// An operating-system filesystem operation failed.
    ///
    /// The wrapped [`std::io::Error`] supplies the reason; this variant supplies what was being
    /// attempted and on which path, which the operating system does not tell us.
    #[error("cannot {operation} {path}")]
    Io {
        /// What was being attempted.
        operation: IoOperation,
        /// The path it was attempted on.
        path: Utf8PathBuf,
        /// The operating system's reason.
        #[source]
        source: std::io::Error,
    },

    /// A path that came from the operating system is not valid UTF-8.
    ///
    /// LilyForge paths are UTF-8 throughout (`docs/DEPENDENCIES.md` §3.2), so such a path cannot
    /// enter the program. The lossy rendering is carried so that the message can name the
    /// offending entry.
    #[error("path is not valid UTF-8: {path} (rendered with replacement characters)")]
    NonUtf8Path {
        /// The path, rendered with U+FFFD in place of the invalid sequences.
        path: String,
    },

    /// A relative path was supplied where an absolute one is required.
    ///
    /// [`VfsPath`](crate::vfs::VfsPath) is absolute by construction: a relative path has no meaning
    /// without a current directory, and the current directory is process-global mutable state that
    /// a language server has no business consulting.
    #[error("path is not absolute: {path}")]
    RelativePath {
        /// The path as supplied.
        path: Utf8PathBuf,
    },

    /// A path's `..` components climb above its root.
    ///
    /// Normalisation is lexical, so `/..` cannot be resolved by consulting the filesystem; it is
    /// simply not a path.
    #[error("path climbs above its root: {path}")]
    PathEscapesRoot {
        /// The path as supplied.
        path: Utf8PathBuf,
    },

    /// A `file://` URI could not be converted to a path.
    #[error("cannot read {uri} as a file URI: {reason}")]
    Uri {
        /// The URI as supplied.
        uri: String,
        /// What was wrong with it.
        reason: UriProblem,
    },

    /// A file's bytes are not valid UTF-8.
    ///
    /// A normal, expected outcome — users open files written in other encodings — and so a typed
    /// error naming the file and the exact byte at fault rather than a panic or a lossy
    /// substitution. This crate does not transcode.
    #[error("not valid UTF-8: {path} has an invalid byte sequence at offset {valid_up_to}")]
    InvalidUtf8 {
        /// The file.
        path: Utf8PathBuf,
        /// The offset of the first byte that is not part of a valid sequence.
        valid_up_to: usize,
        /// How many bytes of the invalid sequence were present, if the sequence was complete but
        /// wrong rather than merely truncated at the end of the file.
        error_len: Option<u8>,
    },

    /// A document is larger than the position representation can address.
    ///
    /// Offsets are `u32` ([`TextSize`](crate::span::TextSize)), which bounds a single file at 4 GiB
    /// and halves the size of every span in the parser's trees. A LilyPond source larger than that
    /// is not a case this crate supports.
    #[error(
        "a document of {len} bytes exceeds the {max}-byte limit on a single document{}",
        path.as_ref().map(|path| format!(" ({path})")).unwrap_or_default()
    )]
    TextTooLarge {
        /// The file, when the text came from one.
        path: Option<Utf8PathBuf>,
        /// Its length in bytes.
        len: usize,
        /// The largest supported length.
        max: u32,
    },

    /// A text range was constructed with its end before its start.
    #[error("invalid range {start}..{end}: the end precedes the start")]
    InvalidRange {
        /// The proposed start offset.
        start: u32,
        /// The proposed end offset.
        end: u32,
    },

    /// Two edits in one [`TextEdits`](crate::text::TextEdits) overlap.
    ///
    /// Both offending ranges are named, because knowing that *an* overlap exists is not enough to
    /// find it in a generated edit set.
    #[error("overlapping edits: {}..{} and {}..{}", first.0, first.1, second.0, second.1)]
    OverlappingEdits {
        /// The earlier range, as `(start, end)`.
        first: (u32, u32),
        /// The later range, as `(start, end)`.
        second: (u32, u32),
    },

    /// An edit addresses a range that lies outside the document.
    #[error("edit range {}..{} lies outside a document of {len} bytes", range.0, range.1)]
    EditOutOfBounds {
        /// The offending range, as `(start, end)`.
        range: (u32, u32),
        /// The document's length in bytes.
        len: u32,
    },

    /// An offset falls inside a UTF-8 sequence rather than on a character boundary.
    #[error("offset {offset} is inside a multi-byte character, not on a character boundary")]
    NotOnCharBoundary {
        /// The offending offset.
        offset: u32,
    },

    /// A [`FileId`](crate::id::FileId) was used with a virtual filesystem that did not issue it.
    ///
    /// A `FileId` is an index into one [`Vfs`](crate::vfs::Vfs) instance. It is not a path, it is
    /// not globally meaningful, and it is not portable between instances or sessions. That is why
    /// this message can name only the raw index: resolving it to a path is precisely what failed.
    #[error(
        "no file {raw} in this virtual filesystem: a FileId is only valid within the Vfs that issued it"
    )]
    UnknownFileId {
        /// The identifier's raw index.
        raw: u32,
    },

    /// A diagnostic code string does not have the required shape.
    #[error("`{code}` is not a diagnostic code: {reason}")]
    DiagnosticCode {
        /// The string as supplied.
        code: String,
        /// What was wrong with it.
        reason: DiagnosticCodeProblem,
    },

    /// A [`DiagnosticBuilder`](crate::diagnostic::DiagnosticBuilder) was built before a mandatory
    /// field was supplied.
    #[error("incomplete diagnostic: {missing} was never set")]
    IncompleteDiagnostic {
        /// The field that is missing.
        missing: DiagnosticField,
    },

    /// The platform's configuration, cache and data directories could not be determined.
    ///
    /// In practice this means there is no home directory: an unusual daemon environment, or a
    /// deliberately empty one. The remedy is the environment-variable override documented on
    /// [`ConfigDirs`](crate::config::ConfigDirs).
    #[error(
        "cannot determine the platform configuration directories: no home directory is set; \
         set {override_var} to choose one explicitly"
    )]
    NoConfigDirectories {
        /// The environment variable that overrides the failing lookup.
        override_var: &'static str,
    },

    /// [`obs::init`](crate::obs::init) was called a second time with different settings.
    ///
    /// The first call wins, because `tracing`'s global subscriber can be installed once per
    /// process. Rather than ignore the second call — which would leave the caller believing it had
    /// configured logging — this is reported.
    #[error("tracing is already initialised with different settings: {difference}")]
    ObservabilityAlreadyInitialised {
        /// Which setting differs between the two calls.
        difference: &'static str,
    },

    /// A capability was requested that this build of `lilycore` does not have compiled in.
    #[error("{capability} requires the `{}` feature of lilycore, which is not enabled", feature.name())]
    FeatureNotEnabled {
        /// What was requested.
        capability: &'static str,
        /// The feature that provides it.
        feature: Feature,
    },

    /// The filesystem watcher failed.
    #[cfg(feature = "watch")]
    #[error("cannot watch {path}")]
    Watch {
        /// The path that was being watched, or that was to be watched.
        path: Utf8PathBuf,
        /// The watcher backend's reason.
        #[source]
        source: notify::Error,
    },
}

/// What was being attempted when a filesystem operation failed.
///
/// A matchable enum rather than a message fragment, so that a caller can distinguish "the file is
/// not there" from "the directory is not there" without reading prose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IoOperation {
    /// Read a file's contents.
    Read,
    /// List a directory's entries.
    ReadDir,
    /// Query a path's metadata.
    Metadata,
    /// Create a file.
    Create,
    /// Write to a file.
    Write,
    /// Flush a file's contents to durable storage.
    Sync,
    /// Rename a path.
    Rename,
    /// Remove a path.
    Remove,
    /// Create a directory and its missing parents.
    CreateDir,
}

impl fmt::Display for IoOperation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let verb = match self {
            Self::Read => "read",
            Self::ReadDir => "list the directory",
            Self::Metadata => "stat",
            Self::Create => "create",
            Self::Write => "write to",
            Self::Sync => "flush to disk",
            Self::Rename => "rename",
            Self::Remove => "remove",
            Self::CreateDir => "create the directory",
        };
        f.write_str(verb)
    }
}

/// What was wrong with a `file://` URI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UriProblem {
    /// The scheme is missing or is not `file`.
    NotFileScheme,
    /// The `file:` scheme was present but the `//` authority separator was not.
    MissingAuthoritySeparator,
    /// The URI has an authority that is neither empty nor a UNC host, or a UNC host with no share.
    UnusableAuthority,
    /// A `%` was not followed by two hexadecimal digits.
    MalformedPercentEncoding {
        /// The byte offset of the offending `%` within the URI.
        offset: usize,
    },
    /// A path segment decodes to something containing a separator.
    ///
    /// `%2F` in a segment denotes a literal `/` *within a filename*, which no filesystem LilyForge
    /// runs on permits. Accepting it as a separator would silently turn one URI into a different
    /// path; accepting it as part of a name would produce a path that cannot be opened.
    EncodedSeparator {
        /// The byte offset of the offending segment within the URI.
        offset: usize,
    },
    /// The percent-decoded bytes are not valid UTF-8.
    NonUtf8AfterDecoding {
        /// The offset of the first invalid byte within the decoded bytes.
        valid_up_to: usize,
    },
    /// The decoded path is empty, or relative once decoded.
    NotAbsolute,
}

impl fmt::Display for UriProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFileScheme => f.write_str("the scheme is not `file`"),
            Self::MissingAuthoritySeparator => {
                f.write_str("`file:` is not followed by `//`; LilyForge emits and accepts only the `file://` form")
            }
            Self::UnusableAuthority => f.write_str(
                "the authority is neither empty, nor `localhost`, nor a UNC host followed by a share",
            ),
            Self::MalformedPercentEncoding { offset } => {
                write!(f, "the `%` at offset {offset} is not followed by two hexadecimal digits")
            }
            Self::EncodedSeparator { offset } => write!(
                f,
                "the segment at offset {offset} decodes to a path separator, which no filesystem                  allows inside a name"
            ),
            Self::NonUtf8AfterDecoding { valid_up_to } => {
                write!(f, "the percent-decoded path is not valid UTF-8 at byte {valid_up_to}")
            }
            Self::NotAbsolute => f.write_str("the decoded path is empty or relative"),
        }
    }
}

/// What was wrong with a string offered as a [`DiagnosticCode`](crate::diagnostic::DiagnosticCode).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiagnosticCodeProblem {
    /// Fewer than three characters: a two-letter producer prefix and at least one digit.
    TooShort,
    /// The first two characters are not one of the known producer prefixes.
    UnknownProducer {
        /// The prefix as supplied.
        prefix: String,
    },
    /// The characters after the prefix are not all decimal digits.
    NonDigitNumber,
    /// The number after the prefix does not fit the representation.
    NumberOutOfRange {
        /// The largest accepted number.
        max: u16,
    },
}

impl fmt::Display for DiagnosticCodeProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooShort => {
                f.write_str("a code is a two-letter producer prefix followed by digits, as in `LP0001`")
            }
            Self::UnknownProducer { prefix } => write!(
                f,
                "`{prefix}` is not a known producer prefix; the prefixes are LC, LP, LB, LS, GL, GT and LF"
            ),
            Self::NonDigitNumber => f.write_str("the characters after the prefix are not all digits"),
            Self::NumberOutOfRange { max } => write!(f, "the number after the prefix exceeds {max}"),
        }
    }
}

/// A mandatory field of a [`Diagnostic`](crate::diagnostic::Diagnostic).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticField {
    /// The human-readable message.
    Message,
    /// The primary span.
    Primary,
    /// The producing component.
    Source,
}

impl fmt::Display for DiagnosticField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Message => "the message",
            Self::Primary => "the primary span",
            Self::Source => "the source component",
        };
        f.write_str(name)
    }
}

/// One of this crate's Cargo features, named so that an error can tell the reader what to enable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feature {
    /// `serde` — derives on the public data types.
    Serde,
    /// `async` — the awaiting half of cancellation, and the async watcher driver.
    Async,
    /// `watch` — the filesystem watcher.
    Watch,
    /// `schema` — JSON Schema generation.
    Schema,
    /// `json` — the machine-readable `tracing` layer.
    Json,
}

impl Feature {
    /// The feature's name as it is written in `Cargo.toml`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Serde => "serde",
            Self::Async => "async",
            Self::Watch => "watch",
            Self::Schema => "schema",
            Self::Json => "json",
        }
    }
}

impl fmt::Display for Feature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl CoreError {
    /// Build an [`CoreError::Io`] for a path and an operation.
    ///
    /// A constructor rather than a `From` impl, because `std::io::Error` alone does not say which
    /// path it concerns and a `From` impl would therefore make it easy to lose that.
    pub(crate) fn io(
        operation: IoOperation,
        path: impl Into<Utf8PathBuf>,
        source: std::io::Error,
    ) -> Self {
        Self::Io {
            operation,
            path: path.into(),
            source,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    /// Every message in this crate is a lower-case fragment with no trailing full stop, because
    /// they are composed into larger sentences. This test is the mechanical half of the house
    /// style; the rest is a review obligation.
    #[test]
    fn messages_follow_the_house_style() {
        let errors = vec![
            CoreError::io(
                IoOperation::Read,
                "/scores/hymn.ly",
                std::io::Error::from(std::io::ErrorKind::NotFound),
            ),
            CoreError::NonUtf8Path {
                path: "/scores/\u{fffd}.ly".to_owned(),
            },
            CoreError::RelativePath {
                path: "scores/hymn.ly".into(),
            },
            // Not `/..`: a path may legitimately end in a dot, and the rule this test checks is
            // about the message's own punctuation, not about what a filename may contain.
            CoreError::PathEscapesRoot {
                path: "/../elsewhere".into(),
            },
            CoreError::Uri {
                uri: "http://example.invalid/".to_owned(),
                reason: UriProblem::NotFileScheme,
            },
            CoreError::InvalidUtf8 {
                path: "/scores/latin1.ly".into(),
                valid_up_to: 17,
                error_len: Some(1),
            },
            CoreError::TextTooLarge {
                path: None,
                len: 5_000_000_000,
                max: u32::MAX,
            },
            CoreError::InvalidRange { start: 9, end: 4 },
            CoreError::OverlappingEdits {
                first: (0, 5),
                second: (3, 8),
            },
            CoreError::EditOutOfBounds {
                range: (10, 12),
                len: 8,
            },
            CoreError::NotOnCharBoundary { offset: 3 },
            CoreError::UnknownFileId { raw: 7 },
            CoreError::DiagnosticCode {
                code: "XX1".to_owned(),
                reason: DiagnosticCodeProblem::UnknownProducer {
                    prefix: "XX".to_owned(),
                },
            },
            CoreError::IncompleteDiagnostic {
                missing: DiagnosticField::Primary,
            },
            CoreError::NoConfigDirectories {
                override_var: "LILYFORGE_CONFIG_DIR",
            },
            CoreError::ObservabilityAlreadyInitialised {
                difference: "the log level",
            },
            CoreError::FeatureNotEnabled {
                capability: "the JSON log format",
                feature: Feature::Json,
            },
        ];

        for error in errors {
            let message = error.to_string();
            assert!(!message.is_empty(), "{error:?} has an empty message");
            let first = message.chars().next().unwrap();
            assert!(
                !first.is_uppercase(),
                "{error:?} starts with an upper-case character: {message}"
            );
            assert!(
                !message.starts_with("Failed") && !message.starts_with("Error"),
                "{error:?} starts with a redundant prefix: {message}"
            );
            assert!(
                !message.ends_with('.'),
                "{error:?} ends with a full stop: {message}"
            );
            assert!(
                !message.to_lowercase().starts_with("failed to"),
                "{error:?} starts with `failed to`: {message}"
            );
        }
    }

    #[test]
    fn io_errors_name_the_path_and_the_operation() {
        let error = CoreError::io(
            IoOperation::ReadDir,
            "/scores",
            std::io::Error::from(std::io::ErrorKind::PermissionDenied),
        );
        assert_eq!(error.to_string(), "cannot list the directory /scores");
        // The reason is the source's, not ours: rule 3 of the house style.
        let source = std::error::Error::source(&error).expect("an io error has a source");
        assert!(source.to_string().to_lowercase().contains("permission"));
    }

    #[test]
    fn a_text_too_large_error_names_the_file_when_there_is_one() {
        let anonymous = CoreError::TextTooLarge {
            path: None,
            len: 1,
            max: 0,
        };
        assert_eq!(
            anonymous.to_string(),
            "a document of 1 bytes exceeds the 0-byte limit on a single document"
        );

        let named = CoreError::TextTooLarge {
            path: Some("/scores/huge.ly".into()),
            len: 1,
            max: 0,
        };
        assert!(named.to_string().ends_with("(/scores/huge.ly)"), "{named}");
    }
}
