// SPDX-License-Identifier: MIT OR Apache-2.0

//! What a binary was built from.
//!
//! The desktop application, the command-line tool and the language server all report the same
//! [`BuildInfo`], so a bug report names one build however it was produced.
//!
//! The commit, the state of the source tree and the build time are supplied from outside through
//! `LILYFORGE_BUILD_COMMIT`, `LILYFORGE_BUILD_DIRTY` and `SOURCE_DATE_EPOCH`, which the release
//! tooling sets. Nothing here runs `git` or reads the clock: an ordinary development build says
//! that it does not know, and two builds of one commit embed no local path or timestamp that could
//! tell them apart.

use std::fmt;

/// Whether the source tree matched its commit when the binary was built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceState {
    /// The tree matched the commit exactly.
    Clean,
    /// The tree had uncommitted changes.
    Dirty,
    /// The build was not told; an ordinary development build.
    Unknown,
}

impl SourceState {
    /// The lower-case word used in text and JSON output.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Clean => "clean",
            Self::Dirty => "dirty",
            Self::Unknown => "unknown",
        }
    }
}

/// The identity of one build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuildInfo {
    /// The product version.
    pub version: &'static str,
    /// The full commit hash, when the build was told it.
    pub commit: Option<&'static str>,
    /// Whether the tree matched [`Self::commit`].
    pub source: SourceState,
    /// The cargo profile: `debug` or `release`.
    pub profile: &'static str,
    /// The target triple.
    pub target: &'static str,
    /// `SOURCE_DATE_EPOCH`, when the build was given one.
    pub source_date_epoch: Option<u64>,
}

impl BuildInfo {
    /// The identity of the running binary.
    #[must_use]
    pub fn current() -> Self {
        Self::from_parts(
            env!("CARGO_PKG_VERSION"),
            option_env!("LILYFORGE_BUILD_COMMIT"),
            option_env!("LILYFORGE_BUILD_DIRTY"),
            env!("LILYCORE_BUILD_PROFILE"),
            env!("LILYCORE_BUILD_TARGET"),
            option_env!("SOURCE_DATE_EPOCH"),
        )
    }

    fn from_parts(
        version: &'static str,
        commit: Option<&'static str>,
        dirty: Option<&str>,
        profile: &'static str,
        target: &'static str,
        epoch: Option<&str>,
    ) -> Self {
        let commit = commit.filter(|commit| !commit.is_empty());
        let source = match (commit, dirty) {
            (Some(_), Some("false")) => SourceState::Clean,
            (Some(_), Some("true")) => SourceState::Dirty,
            _ => SourceState::Unknown,
        };
        Self {
            version,
            commit,
            source,
            profile,
            target,
            source_date_epoch: epoch.and_then(|epoch| epoch.parse().ok()),
        }
    }

    /// Whether this build may be called a release: optimised, from a known commit, from a tree
    /// that matched it.
    #[must_use]
    pub fn is_release_quality(&self) -> bool {
        self.profile == "release" && self.commit.is_some() && self.source == SourceState::Clean
    }
}

impl fmt::Display for BuildInfo {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} (", self.version)?;
        match self.commit {
            Some(commit) => write!(
                formatter,
                "{}, {}",
                commit.get(..12).unwrap_or(commit),
                self.source.as_str()
            )?,
            None => formatter.write_str("unknown commit")?,
        }
        write!(formatter, ", {}, {})", self.profile, self.target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

    fn build(
        commit: Option<&'static str>,
        dirty: Option<&str>,
        profile: &'static str,
    ) -> BuildInfo {
        BuildInfo::from_parts(
            "1.2.3",
            commit,
            dirty,
            profile,
            "x86_64-unknown-linux-gnu",
            None,
        )
    }

    #[test]
    fn a_development_build_says_it_does_not_know() {
        let info = build(None, None, "debug");
        assert_eq!(info.source, SourceState::Unknown);
        assert_eq!(
            info.to_string(),
            "1.2.3 (unknown commit, debug, x86_64-unknown-linux-gnu)"
        );
        assert!(!info.is_release_quality());
    }

    #[test]
    fn a_clean_optimised_build_of_a_known_commit_is_release_quality() {
        let info = build(Some(COMMIT), Some("false"), "release");
        assert!(info.is_release_quality());
        assert_eq!(
            info.to_string(),
            "1.2.3 (0123456789ab, clean, release, x86_64-unknown-linux-gnu)"
        );
    }

    #[test]
    fn a_dirty_tree_or_a_debug_profile_is_never_release_quality() {
        assert!(!build(Some(COMMIT), Some("true"), "release").is_release_quality());
        assert!(!build(Some(COMMIT), Some("false"), "debug").is_release_quality());
    }

    #[test]
    fn an_empty_commit_is_the_same_as_none() {
        let info = build(Some(""), Some("false"), "release");
        assert_eq!(info.commit, None);
        assert_eq!(info.source, SourceState::Unknown);
    }

    #[test]
    fn an_unrecognised_dirty_flag_is_not_taken_for_clean() {
        assert_eq!(
            build(Some(COMMIT), Some("maybe"), "release").source,
            SourceState::Unknown
        );
    }

    #[test]
    fn a_malformed_epoch_is_dropped() {
        let parse = |epoch| BuildInfo::from_parts("1", None, None, "debug", "t", epoch);
        assert_eq!(
            parse(Some("1700000000")).source_date_epoch,
            Some(1_700_000_000)
        );
        assert_eq!(parse(Some("yesterday")).source_date_epoch, None);
    }

    #[test]
    fn the_running_binary_reports_this_crates_version() {
        assert_eq!(BuildInfo::current().version, env!("CARGO_PKG_VERSION"));
    }
}
