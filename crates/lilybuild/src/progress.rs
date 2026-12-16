// SPDX-License-Identifier: MIT OR Apache-2.0

//! The measured phase vocabulary, and the sink a caller receives it through.

use std::time::Instant;

/// One phase of a LilyPond build, in the order LilyPond itself reports them.
///
/// This is the vocabulary a real invocation's progress lines use (`docs/BUILDS.md`). **Do not
/// fabricate a percentage from it**: the phases are ordered but their durations are not
/// proportional, and a caller wanting a progress bar has to accept that the honest one does not
/// move smoothly.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum BuildPhase {
    /// The child has been spawned; nothing has been read from it yet.
    Starting,
    /// `Parsing...`
    Parsing,
    /// `Interpreting music...`
    Interpreting,
    /// `Preprocessing graphical objects...`
    Preprocessing,
    /// `Finding the ideal number of pages...` and `Fitting music on N page(s)...`
    PageLayout,
    /// `Drawing systems...`
    Drawing,
    /// `Converting to` (with a backtick-quoted destination) `...`, naming the format being written.
    Converting {
        /// The format named in the progress line, e.g. `pdf`.
        format: String,
    },
    /// `Success: …` or `fatal error: …` — the child has exited and been fully read.
    Finished,
}

impl BuildPhase {
    /// Recognise one line of LilyPond's progress vocabulary.
    ///
    /// `None` for anything else — a diagnostic, a source echo, or a phase a future LilyPond adds
    /// that this build does not recognise. The latter never breaks the build: an unrecognised line
    /// simply advances no phase and is preserved in the raw log.
    #[must_use]
    pub fn recognise(line: &str) -> Option<Self> {
        let trimmed = line.trim();
        if trimmed.starts_with("Parsing...") {
            return Some(Self::Parsing);
        }
        if trimmed.starts_with("Interpreting music...") {
            return Some(Self::Interpreting);
        }
        if trimmed.starts_with("Preprocessing graphical objects...") {
            return Some(Self::Preprocessing);
        }
        if trimmed.starts_with("Finding the ideal number of pages...")
            || trimmed.starts_with("Fitting music on")
        {
            return Some(Self::PageLayout);
        }
        if trimmed.starts_with("Drawing systems...") {
            return Some(Self::Drawing);
        }
        if let Some(format) = converting_format(trimmed) {
            return Some(Self::Converting { format });
        }
        if trimmed.starts_with("Success:") || trimmed.starts_with("fatal error:") {
            return Some(Self::Finished);
        }
        None
    }
}

/// Extract the format name from a `Converting to` line naming `out.pdf` in backtick-quotes.
///
/// Matched on the fixed English wording rather than merely "contains a backtick", because a located
/// diagnostic's source echo can also contain one; the anchor is the sentence's own words, which are
/// part of LilyPond's stable, unlocalised progress vocabulary (`docs/BUILDS.md`).
fn converting_format(line: &str) -> Option<String> {
    let rest = line.strip_prefix("Converting to \u{60}")?;
    let (name, _) = rest.split_once('\'')?;
    let format = name.rsplit('.').next().unwrap_or(name);
    Some(format.to_owned())
}

/// Receives progress as a build runs.
///
/// A trait rather than a callback stored in the crate (AC-3), and never a global: `Builder::run`
/// takes one per call, so that concurrent builds in [`crate::scheduler`] each report to their own
/// caller.
pub trait ProgressSink: Send + Sync {
    /// `phase` was recognised at `at`.
    fn phase(&self, phase: BuildPhase, at: Instant);
}

/// A [`ProgressSink`] that discards everything, for a caller that only wants the final outcome.
#[derive(Debug, Clone, Copy, Default)]
pub struct NullProgressSink;

impl ProgressSink for NullProgressSink {
    fn phase(&self, _phase: BuildPhase, _at: Instant) {}
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn every_documented_progress_line_is_recognised() {
        let cases = [
            ("Parsing...", BuildPhase::Parsing),
            ("Interpreting music...", BuildPhase::Interpreting),
            (
                "Preprocessing graphical objects...",
                BuildPhase::Preprocessing,
            ),
            (
                "Finding the ideal number of pages...",
                BuildPhase::PageLayout,
            ),
            ("Fitting music on 1 page...", BuildPhase::PageLayout),
            ("Drawing systems...", BuildPhase::Drawing),
            (
                "Success: compilation successfully completed",
                BuildPhase::Finished,
            ),
        ];
        for (line, expected) in cases {
            assert_eq!(BuildPhase::recognise(line), Some(expected), "{line}");
        }
    }

    #[test]
    fn a_converting_line_names_its_format() {
        assert_eq!(
            BuildPhase::recognise("Converting to `out.pdf'..."),
            Some(BuildPhase::Converting {
                format: "pdf".to_owned()
            })
        );
        assert_eq!(
            BuildPhase::recognise("Converting to `out.cropped.svg'..."),
            Some(BuildPhase::Converting {
                format: "svg".to_owned()
            })
        );
    }

    #[test]
    fn an_unrecognised_line_advances_nothing() {
        assert_eq!(BuildPhase::recognise("a diagnostic line: error: x"), None);
        assert_eq!(BuildPhase::recognise(""), None);
        assert_eq!(
            BuildPhase::recognise("A Future Phase Nobody Has Seen Yet..."),
            None
        );
    }

    #[test]
    fn the_null_sink_accepts_everything_and_does_nothing() {
        let sink = NullProgressSink;
        sink.phase(BuildPhase::Parsing, Instant::now());
    }
}
