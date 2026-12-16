// SPDX-License-Identifier: GPL-3.0-or-later

//! The human/JSON duality, and colour.
//!
//! # The contract
//!
//! - **Standard output carries the answer.** Human-readable text, or, with `--json`, exactly one
//!   JSON document and nothing else — no banner, no progress, no warning, not even a blank line.
//!   `lilyforge toolchain list --json | jq` has to work, and it has to keep working after every new
//!   command.
//! - **Standard error carries everything else.** Diagnostics, progress, `tracing` output, the
//!   installation advice printed when no LilyPond is found.
//!
//! The mechanism is that [`Output`] has separate methods for the two, and every human-only method
//! is a no-op in JSON mode. A command cannot break the rule by forgetting, only by writing to
//! `std::io::stdout` directly, which nothing does.
//!
//! # Colour
//!
//! Disabled unless standard output is a terminal, and disabled regardless if `--no-color` is given
//! or `NO_COLOR` is set to anything — the [no-color.org](https://no-color.org) convention, which
//! specifies presence rather than value. The escapes are four constants rather than a dependency:
//! this crate needs bold, dim, red and green, and a terminal-styling crate is a lot of surface for
//! that.

use std::io::{IsTerminal as _, Write as _};

use crate::exit::Exit;

/// The environment variable that suppresses colour, per <https://no-color.org>.
///
/// Its **presence** disables colour, whatever it is set to — including the empty string. That is
/// the specification, and it is why this is not a boolean parse.
pub(crate) const NO_COLOR_VARIABLE: &str = "NO_COLOR";

/// How a command reports its answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OutputMode {
    /// Prose on standard output, for a person.
    Human,
    /// One JSON document on standard output, for a program.
    Json,
}

/// A style, as a pair of escape sequences.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Style {
    /// A heading or a value the eye should land on.
    Bold,
    /// Secondary detail.
    Dim,
    /// A failure.
    Red,
    /// A success.
    Green,
    /// A caution.
    Yellow,
}

impl Style {
    const fn escape(self) -> &'static str {
        match self {
            Self::Bold => "\x1b[1m",
            Self::Dim => "\x1b[2m",
            Self::Red => "\x1b[31m",
            Self::Green => "\x1b[32m",
            Self::Yellow => "\x1b[33m",
        }
    }
}

const RESET: &str = "\x1b[0m";

/// Where a command's output goes.
#[derive(Debug, Clone)]
pub(crate) struct Output {
    mode: OutputMode,
    colour: bool,
}

impl Output {
    /// Decide the output mode and whether colour is permitted.
    ///
    /// `no_color` is the `--no-color` flag. The other two inputs are the environment and whether
    /// standard output is a terminal, both consulted here so that no command has to.
    #[must_use]
    pub(crate) fn new(mode: OutputMode, no_color: bool) -> Self {
        let colour = !no_color
            && std::env::var_os(NO_COLOR_VARIABLE).is_none()
            && std::io::stdout().is_terminal()
            // JSON is never coloured. A consumer piping it into a parser would get escape
            // sequences inside string values, and a consumer looking at it does not need them.
            && mode == OutputMode::Human;

        Self { mode, colour }
    }

    /// Whether the answer is going out as JSON.
    #[must_use]
    pub(crate) const fn is_json(&self) -> bool {
        matches!(self.mode, OutputMode::Json)
    }

    /// Whether colour is in use.
    #[must_use]
    pub(crate) const fn colour(&self) -> bool {
        self.colour
    }

    /// `text` wrapped in `style`, or unchanged when colour is off.
    #[must_use]
    pub(crate) fn styled(&self, style: Style, text: &str) -> String {
        if self.colour {
            format!("{}{text}{RESET}", style.escape())
        } else {
            text.to_owned()
        }
    }

    /// Write a line of human output. **Does nothing in JSON mode.**
    pub(crate) fn line(&self, text: impl AsRef<str>) {
        if self.is_json() {
            return;
        }
        println!("{}", text.as_ref());
    }

    /// Write a blank line of human output. **Does nothing in JSON mode.**
    pub(crate) fn blank(&self) {
        self.line("");
    }

    /// Write a heading. **Does nothing in JSON mode.**
    pub(crate) fn heading(&self, text: impl AsRef<str>) {
        self.line(self.styled(Style::Bold, text.as_ref()));
    }

    /// Write a `key: value` row, with the key padded to `width`. **Does nothing in JSON mode.**
    pub(crate) fn field(&self, width: usize, key: &str, value: impl AsRef<str>) {
        self.line(format!(
            "  {:width$}  {}",
            self.styled(Style::Dim, key),
            value.as_ref(),
            // The style's escape sequences are not printable width, so the padding has to be
            // widened by exactly as many characters as they add.
            width = width + self.invisible_width()
        ));
    }

    /// How many characters of a styled string are escape sequences rather than glyphs.
    fn invisible_width(&self) -> usize {
        if self.colour {
            Style::Dim.escape().len() + RESET.len()
        } else {
            0
        }
    }

    /// Write the one JSON document this invocation produces.
    ///
    /// **Only in JSON mode**, and at most once per invocation: a second call would put two
    /// documents on standard output and break the contract this module exists to keep.
    ///
    /// # Errors
    ///
    /// If the value cannot be serialised, which for the declared output types means a `Map` with a
    /// non-string key and cannot happen; it is propagated rather than ignored so that a future type
    /// that can is not silently truncated.
    pub(crate) fn json<T: serde::Serialize>(&self, value: &T) -> anyhow::Result<()> {
        if !self.is_json() {
            return Ok(());
        }
        let rendered = serde_json::to_string_pretty(value)?;
        let mut stdout = std::io::stdout().lock();
        writeln!(stdout, "{rendered}")?;
        stdout.flush()?;
        Ok(())
    }

    /// Write one compact JSON document followed by a newline, in JSON mode only.
    ///
    /// **The one documented exception to [`Output::json`]'s "at most once per invocation" rule**:
    /// `lilyforge build --watch --json` streams one line per rebuild (`docs/CLI.md` §1's
    /// newline-delimited-JSON exception). Deliberately compact rather than pretty-printed — a
    /// pretty document embeds literal newlines, which would break a reader splitting the stream on
    /// them.
    ///
    /// # Errors
    ///
    /// As [`Output::json`].
    pub(crate) fn json_line<T: serde::Serialize>(&self, value: &T) -> anyhow::Result<()> {
        if !self.is_json() {
            return Ok(());
        }
        let rendered = serde_json::to_string(value)?;
        let mut stdout = std::io::stdout().lock();
        writeln!(stdout, "{rendered}")?;
        stdout.flush()?;
        Ok(())
    }

    /// Write a note to standard error, whatever the mode.
    ///
    /// For things the user should see that are not the answer: why no toolchain was found, how to
    /// install one, what a command decided to skip. Never on standard output, so that `--json`
    /// stays parseable.
    #[allow(clippy::unused_self)] // Symmetry: every other writer is a method, and a caller
                                  // should not have to know that this one happens not to consult the mode.
    pub(crate) fn note(&self, text: impl AsRef<str>) {
        let mut stderr = std::io::stderr().lock();
        // A terminal that will not take output is not a reason to fail the command.
        let _ = writeln!(stderr, "{}", text.as_ref());
    }

    /// Write a failure to standard error, with its whole cause chain.
    ///
    /// The chain rather than the outermost message, because `docs/CONVENTIONS.md` EH-3 requires an
    /// error to say what failed *and* why, and the why is always further down.
    pub(crate) fn failure(&self, error: &anyhow::Error) {
        let mut stderr = std::io::stderr().lock();
        let _ = writeln!(stderr, "{} {error}", self.styled(Style::Red, "error:"));
        for cause in error.chain().skip(1) {
            let _ = writeln!(
                stderr,
                "  {} {cause}",
                self.styled(Style::Dim, "caused by:")
            );
        }
    }

    /// Write the advice that goes with an exit code, when there is any.
    pub(crate) fn advice(&self, exit: Exit, text: impl AsRef<str>) {
        self.note(format!(
            "{} {}",
            self.styled(Style::Yellow, &format!("[exit {}]", exit.code())),
            text.as_ref()
        ));
    }
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code; the allowance is an
    // inner attribute on the `#[cfg(test)]` module and nowhere wider.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    /// An `Output` with colour forced on, which the constructor will not do in a test process
    /// because standard output is not a terminal there.
    fn coloured(mode: OutputMode) -> Output {
        Output {
            mode,
            colour: matches!(mode, OutputMode::Human),
        }
    }

    #[test]
    fn json_mode_is_never_coloured_even_when_asked() {
        // The constructor decides; a test process has no terminal, so this asserts the mode rule
        // rather than the terminal rule.
        assert!(!Output::new(OutputMode::Json, false).colour());
    }

    #[test]
    fn no_color_suppresses_escapes() {
        let plain = Output {
            mode: OutputMode::Human,
            colour: false,
        };
        assert_eq!(plain.styled(Style::Red, "boom"), "boom");
        assert!(!plain.styled(Style::Bold, "x").contains('\x1b'));
    }

    #[test]
    fn colour_wraps_and_resets() {
        let output = coloured(OutputMode::Human);
        let styled = output.styled(Style::Green, "ok");
        assert!(styled.starts_with("\x1b[32m"), "{styled:?}");
        assert!(styled.ends_with(RESET), "{styled:?}");
        assert!(styled.contains("ok"));
    }

    #[test]
    fn the_padding_accounts_for_escape_sequences_that_are_not_glyphs() {
        // Without the correction, a coloured column would be as many characters narrower as the
        // escapes are long, and every table would be ragged.
        assert_eq!(
            Output {
                mode: OutputMode::Human,
                colour: false
            }
            .invisible_width(),
            0
        );
        assert!(coloured(OutputMode::Human).invisible_width() > 0);
    }

    #[test]
    fn a_mode_reports_itself() {
        assert!(Output::new(OutputMode::Json, true).is_json());
        assert!(!Output::new(OutputMode::Human, true).is_json());
    }
}
