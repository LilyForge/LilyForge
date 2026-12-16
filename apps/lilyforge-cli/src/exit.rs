// SPDX-License-Identifier: GPL-3.0-or-later

//! The exit-code policy, defined once.
//!
//! # Why `1` and `4` are different codes
//!
//! This is the distinction the whole table exists for. A script that runs `lilyforge build` has to
//! be able to tell **"LilyForge broke"** from **"your score has errors"**, because the two demand
//! opposite responses: the first is a bug report, the second is a normal working day.
//!
//! Collapsing them — which is what a single non-zero code does — makes every CI pipeline that uses
//! this tool treat a compiler diagnostic as an infrastructure failure, or, worse, treat an
//! infrastructure failure as a compiler diagnostic and carry on.
//!
//! # The standing rule
//!
//! **Every command's exit codes are in this enum and in the table in `docs/CLI.md`.** A command
//! that invents a bare integer has created an interface nobody documented.

/// What the process exits with.
///
/// The values are part of the CLI's contract and are documented in `docs/CLI.md`. They are not
/// renumbered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub(crate) enum Exit {
    /// The command did what was asked.
    Success = 0,
    /// LilyForge failed: an unreadable file, a broken cache, a bug. **Not** the user's input being
    /// wrong — that is [`Exit::UserInput`].
    Failure = 1,
    /// The command line was not valid. Emitted by `clap`, and matched here so that the value is
    /// documented in one place rather than inherited silently.
    Usage = 2,
    /// No LilyPond suitable for the request was found.
    ///
    /// A code of its own because it is the one failure with an *action* attached: install LilyPond,
    /// or point LilyForge at the one you have. A script can offer that action; it cannot offer
    /// anything useful for a generic failure.
    NoToolchain = 3,
    /// The operation succeeded and the user's input has problems: a score that does not compile, a
    /// fixture whose declared expectation does not hold, a source with diagnostics.
    UserInput = 4,
    /// `lilyforge grob diff`: every change was found, but one or more violated the supplied (or
    /// default) [`grobtrace::diff::DiffPolicy`] — a real regression, not a script bug.
    PolicyViolation = 5,
    /// An analysis in `lilyforge grob collisions|spacing|explain|diff` completed but is
    /// [`grobtrace::analysis::AnalysisCompleteness::Partial`],
    /// [`grobtrace::analysis::AnalysisCompleteness::Unsupported`], or
    /// [`grobtrace::analysis::AnalysisCompleteness::Unavailable`] as a *whole result* (not merely
    /// one finding among many) — distinct from [`Exit::UserInput`], since nothing about the
    /// user's input is wrong here; the collected evidence itself is incomplete.
    AnalysisIncomplete = 6,
    /// `lilyforge grob eval` refused to evaluate: the trust policy did not approve the request
    /// (`docs/SECURITY-BUILD.md` §2.2's own refusal, restated for a dedicated evaluation).
    EvaluationRefused = 7,
    /// `lilyforge grob eval`'s dedicated process exceeded its timeout.
    EvaluationTimedOut = 8,
    /// The thing named does not exist: a catalogue name no LilyPond release defines, a build
    /// target this project does not offer, an artifact that is not there.
    ///
    /// A code of its own, distinct from [`Exit::Failure`], because nothing failed — the answer is
    /// simply "no such thing", and a script needs to tell that from "LilyForge broke" exactly the
    /// way [`Exit::NoToolchain`] lets it tell "install LilyPond" from a generic failure.
    NotFound = 9,
    /// `lilyforge transform` declined: the selection is not a region the transformation supports,
    /// its meaning cannot be established, a parameter is invalid, or there is nothing to change.
    ///
    /// Distinct from [`Exit::UserInput`]: the score may be perfectly valid — the transformation
    /// cannot prove it safe, and says so rather than guessing.
    TransformRefused = 10,
    /// `lilyforge transform` planned an edit that re-analysis of the edited source contradicts, so
    /// nothing was written. A defect in the transformation, reported rather than applied.
    VerificationFailed = 11,
    /// `lilyforge playback play` had nothing to play through: no audio device or MIDI port of the
    /// kind asked for, the one named is absent, the platform refused to open it, or it was lost
    /// while playing.
    ///
    /// A code of its own for the same reason as [`Exit::NoToolchain`]: it carries an action —
    /// connect or choose an output — and a qualification script must tell it from a broken build.
    NoPlaybackOutput = 12,
    /// A signal cancelled the run.
    ///
    /// `130` is `128 + SIGINT`, the shell convention, so that `$?` after Ctrl-C means what a user
    /// of any other command-line tool expects it to mean.
    Cancelled = 130,
}

impl Exit {
    /// The numeric code.
    #[must_use]
    pub(crate) const fn code(self) -> u8 {
        self as u8
    }

    /// What this code means, for `docs/CLI.md` and for a `--help` epilogue.
    #[must_use]
    pub(crate) const fn describe(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Failure => "LilyForge failed",
            Self::Usage => "the command line was not valid",
            Self::NoToolchain => "no suitable LilyPond installation was found",
            Self::UserInput => "the operation produced errors in the user's input",
            Self::PolicyViolation => "a geometric diff found a change that violates the policy",
            Self::AnalysisIncomplete => {
                "the analysis result is incomplete (partial, unsupported, or unavailable)"
            }
            Self::EvaluationRefused => "Scheme evaluation was refused by the trust policy",
            Self::EvaluationTimedOut => "Scheme evaluation exceeded its timeout",
            Self::NotFound => "the name given does not exist",
            Self::TransformRefused => {
                "a transformation declined: unsupported, ambiguous or invalid"
            }
            Self::VerificationFailed => {
                "re-analysis contradicted a transformation; nothing was written"
            }
            Self::NoPlaybackOutput => "no playback output was available, or it was lost",
            Self::Cancelled => "cancelled by a signal",
        }
    }

    /// Every code, in ascending order, for documentation and for a test that keeps the two in step.
    pub(crate) const ALL: [Self; 14] = [
        Self::Success,
        Self::Failure,
        Self::Usage,
        Self::NoToolchain,
        Self::UserInput,
        Self::PolicyViolation,
        Self::AnalysisIncomplete,
        Self::EvaluationRefused,
        Self::EvaluationTimedOut,
        Self::NotFound,
        Self::TransformRefused,
        Self::VerificationFailed,
        Self::NoPlaybackOutput,
        Self::Cancelled,
    ];
}

impl From<Exit> for std::process::ExitCode {
    fn from(exit: Exit) -> Self {
        Self::from(exit.code())
    }
}

impl std::fmt::Display for Exit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.code(), self.describe())
    }
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code; the allowance is an
    // inner attribute on the `#[cfg(test)]` module and nowhere wider.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn the_codes_are_the_documented_values() {
        assert_eq!(Exit::Success.code(), 0);
        assert_eq!(Exit::Failure.code(), 1);
        assert_eq!(Exit::Usage.code(), 2);
        assert_eq!(Exit::NoToolchain.code(), 3);
        assert_eq!(Exit::UserInput.code(), 4);
        assert_eq!(Exit::Cancelled.code(), 130);
    }

    #[test]
    fn every_code_is_distinct_and_described() {
        let mut seen = std::collections::BTreeSet::new();
        for exit in Exit::ALL {
            assert!(seen.insert(exit.code()), "{exit} duplicates a code");
            assert!(!exit.describe().is_empty());
        }
        assert_eq!(seen.len(), Exit::ALL.len());
    }

    #[test]
    fn cancellation_follows_the_shell_convention() {
        // 128 + SIGINT(2). A script comparing against 130 is comparing against the same thing it
        // would for any other program.
        assert_eq!(Exit::Cancelled.code(), 128 + 2);
    }
}
