// SPDX-License-Identifier: MIT OR Apache-2.0

//! The probe-invocation helper: spawn, wait with a deadline, cancel, capture.
//!
//! # This is not the process manager, and must not become one
//!
//! `docs/ARCHITECTURE.md` §3.5 gives process management to `lilybuild`: streaming stdout line by
//! line, killing process trees, backpressure on high-volume logs, resource limits, the trust
//! policy for untrusted Scheme. **None of that belongs here.** This module exists to ask a binary
//! four questions and read four answers, and every one of its invocations is expected to finish in
//! well under a second and to produce a few kilobytes.
//!
//! The boundary is drawn deliberately, and the two properties that draw it are:
//!
//! - **Output is buffered whole, never streamed.** A caller that needs a line as it appears needs
//!   `lilybuild`.
//! - **Only the direct child is killed, not its tree.** LilyPond's own probe invocations spawn
//!   nothing, so the simple kill is correct *here*; a build that runs Ghostscript is a different
//!   problem with a different answer, and it is `lilybuild`'s.
//!
//! If a change to this module would need either property relaxed, the change belongs in
//! `lilybuild`.
//!
//! # Why this is synchronous
//!
//! `lilytool` sits beneath `lilyparse` (`docs/ARCHITECTURE.md` §2.1(3)), which is synchronous and
//! runs on whatever thread the analysis host gives it. Making toolchain discovery `async` would put
//! `tokio` in the dependency closure of everyone who wants only a parser, for the sake of four
//! process spawns that happen once per session. So this module blocks, concurrency is
//! `std::thread`, and — per contract AC-5 — every function that blocks says so in its own rustdoc.
//!
//! # Locale
//!
//! Every child is given `LC_ALL=C`, `LANG=C` and an empty `LANGUAGE`, because GNU `gettext`
//! consults `LANGUAGE` in preference to `LC_ALL`. This affects **only LilyForge's own probe
//! invocations**: it is set on the child's environment, never on the process's, so the user's
//! locale is untouched everywhere else — including in the builds `lilybuild` will run.
//!
//! Empirically (see `docs/TOOLCHAIN.md`), LilyPond 2.24 and 2.26 localise `--version` and `--help`
//! but not `-dhelp`, and the Scheme channel is not localised at all. The locale forcing is
//! therefore belt and braces for the channel we prefer, and load-bearing only for the fallback.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use lilycore::cancel::CancellationToken;
use lilycore::vfs::VfsPath;

use crate::error::{RefusalReason, Result, ToolError};
use crate::identify::LilyPondVersion;

/// The oldest LilyPond LilyForge supports.
///
/// 2.24 is the release that introduced the Guile 2.2 data tree layout the ecosystem is written
/// against, and the oldest one this crate has been tested on. Anything older is refused by name
/// rather than misread.
pub const MINIMUM_SUPPORTED_VERSION: LilyPondVersion = LilyPondVersion::new(2, 24, 0);

/// The default probe timeout.
///
/// Ten seconds is roughly a hundred times the observed cost of a probe on a warm machine, so it
/// never fires in normal use; what it is for is the candidate that is not LilyPond at all and sits
/// waiting on standard input, which without a deadline would hang discovery for ever.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);

/// How long to sleep between checks of a running child, at first and at most.
///
/// The loop starts short so that a probe that finishes quickly is not padded by the poll interval,
/// and lengthens so that a candidate which really is hung does not spin a core for ten seconds.
const POLL_MIN: Duration = Duration::from_millis(1);
const POLL_MAX: Duration = Duration::from_millis(10);

/// How long to wait for the readers after the child exited on its own.
///
/// Generous, because on a clean exit the output *is* the answer and losing it would mean re-probing.
/// It is only reached if something the child spawned is still holding the pipe, which LilyPond does
/// not do.
const COLLECT_AFTER_EXIT: Duration = Duration::from_secs(5);

/// How long to wait for the readers after the child was killed.
///
/// Short, because the caller is getting a [`ToolError::Timeout`] or [`ToolError::Cancelled`] either
/// way and a partial capture adds nothing to it. This is the value that keeps cancellation
/// *immediate* rather than "immediate once the grandchild finishes sleeping".
const COLLECT_AFTER_KILL: Duration = Duration::from_millis(50);

/// How much of a rejected candidate's output is quoted back in [`ToolError::NotLilyPond`].
const QUOTED_OUTPUT_LIMIT: usize = 200;

/// How a candidate binary is interrogated.
///
/// # Examples
///
/// ```
/// use std::time::Duration;
///
/// use lilytool::ProbeOptions;
///
/// // Shorter deadline for an interactive context, where a slow answer is worse than none.
/// let options = ProbeOptions {
///     timeout: Duration::from_secs(2),
///     ..ProbeOptions::default()
/// };
/// assert_eq!(options.minimum_version, lilytool::MINIMUM_SUPPORTED_VERSION);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeOptions {
    /// How long a single invocation may take before it is killed.
    ///
    /// Applies per invocation, not per candidate: identification makes two, so the worst case for
    /// one candidate is twice this.
    pub timeout: Duration,
    /// The oldest version to accept.
    ///
    /// Lowering it below [`MINIMUM_SUPPORTED_VERSION`] is permitted and unsupported: the rest of
    /// the ecosystem is written against 2.24 and later, and this crate makes no attempt to work
    /// around what an older release does differently.
    pub minimum_version: LilyPondVersion,
}

impl Default for ProbeOptions {
    fn default() -> Self {
        Self {
            timeout: DEFAULT_TIMEOUT,
            minimum_version: MINIMUM_SUPPORTED_VERSION,
        }
    }
}

/// What one probe invocation produced.
#[derive(Debug, Clone)]
pub(crate) struct ProbeOutput {
    /// Standard output, decoded lossily.
    pub(crate) stdout: String,
    /// Standard error, decoded lossily.
    pub(crate) stderr: String,
    /// The exit code, or `None` if the child was terminated by a signal.
    pub(crate) status: Option<i32>,
}

impl ProbeOutput {
    /// Standard output, or standard error when standard output is empty.
    ///
    /// LilyPond 2.24 and 2.26 write both `--version` and `-dhelp` to standard output, which is
    /// where this looks first. The fallback is not speculative tidiness: it is what makes the
    /// helper survive a future release, or a wrapper script, that sends one of them to standard
    /// error instead.
    pub(crate) fn text(&self) -> &str {
        if self.stdout.trim().is_empty() {
            &self.stderr
        } else {
            &self.stdout
        }
    }

    /// The first part of whatever the child said, for quoting in a rejection message.
    ///
    /// A non-zero exit status is named too. The two together are what make a rejection actionable:
    /// "it exited with status 127 and printed nothing" is a missing shared library, and
    /// "it printed bash 5.2.37" is a `PATH` entry shadowing something unrelated. Neither is
    /// diagnosable from the other half alone.
    pub(crate) fn abbreviated(&self) -> String {
        let text = self.text().trim();
        let first_line = text.lines().next().unwrap_or("").trim();
        let source = if first_line.is_empty() {
            text
        } else {
            first_line
        };

        let said = if source.is_empty() {
            "printed nothing".to_owned()
        } else {
            let mut taken: String = source.chars().take(QUOTED_OUTPUT_LIMIT).collect();
            if taken.chars().count() < source.chars().count() {
                taken.push('…');
            }
            format!("printed `{taken}`")
        };

        match self.status {
            Some(0) => format!("it {said}"),
            Some(status) => format!("it exited with status {status} and {said}"),
            // Killed by a signal, which on Unix is what a binary that crashed on start looks like.
            None => format!("it was terminated by a signal and {said}"),
        }
    }
}

/// Run `binary` with `args`, capturing both output streams.
///
/// **Blocks the calling thread** for as long as the child runs, up to `options.timeout`
/// (contract AC-5). Cancellation and the deadline are both checked between polls of the child, so
/// either takes effect within [`POLL_MAX`] of being requested, and both **kill the child** rather
/// than merely abandoning it — an orphaned LilyPond holding a terminal is exactly the failure this
/// helper exists to prevent.
///
/// The child is refused before it is spawned if it is not a regular file. That check consults the
/// real filesystem and follows symbolic links, because the thing about to be executed is the link's
/// target and no other authority is meaningful at this point.
///
/// # Errors
///
/// - [`ToolError::Refused`] if the path is not a regular file.
/// - [`ToolError::Spawn`] if the child cannot be started.
/// - [`ToolError::Timeout`] or [`ToolError::Cancelled`] if the child was killed.
pub(crate) fn run(
    binary: &VfsPath,
    args: &[&str],
    options: &ProbeOptions,
    token: &CancellationToken,
) -> Result<ProbeOutput> {
    refuse_unless_regular_file(binary)?;

    tracing::trace!(binary = %binary, ?args, "probing");

    let mut child = Command::new(binary.as_std_path())
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // See the module documentation. `LANGUAGE` is emptied rather than unset because GNU
        // `gettext` consults it ahead of `LC_ALL`, and an unset variable is inherited.
        .env("LC_ALL", "C")
        .env("LANG", "C")
        .env("LANGUAGE", "")
        .spawn()
        .map_err(|source| ToolError::Spawn {
            path: binary.clone(),
            source,
        })?;

    // Taken before the wait loop so that both pipes are drained while the child is still running.
    // A probe whose output exceeded the pipe buffer would otherwise deadlock: the child blocks
    // writing, we block waiting for it to exit. `-dhelp` is eight kilobytes, which is larger than
    // the default pipe buffer on some platforms, so this is a real case and not a precaution.
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    // Detached rather than scoped, and that is the whole subtlety of this function.
    //
    // A reader thread finishes when the pipe's write end closes, which happens when the **last**
    // holder of it exits — and a killed child's own children inherit it. A `/bin/sh` script running
    // `sleep 300` is the case: killing the shell leaves `sleep` holding the pipe, and a scoped join
    // would block for the remaining five minutes despite the child being dead. That is not a
    // theoretical shape; it is what a wrapper script around LilyPond looks like.
    //
    // So the readers are detached and collected with a deadline. On a normal exit they are already
    // finished. On a kill they are abandoned, and they end when the grandchild does — at most one
    // thread per killed probe, holding one pipe, in a process that has just decided to stop.
    // Killing the whole tree is `lilybuild`'s job; see the module documentation.
    let (sender, receiver) = std::sync::mpsc::channel::<(Stream, String)>();
    spawn_reader(stdout, Stream::Stdout, &sender);
    spawn_reader(stderr, Stream::Stderr, &sender);
    drop(sender);

    let deadline = Instant::now() + options.timeout;
    let mut interval = POLL_MIN;

    let outcome = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Outcome::Exited(status.code()),
            Ok(None) => {}
            // Waiting on our own child failed, which on every supported platform means the handle
            // is gone. Nothing is left to kill and nothing is left to learn.
            Err(source) => break Outcome::Unwaitable(source),
        }

        if token.is_cancelled() {
            terminate(&mut child);
            break Outcome::Cancelled;
        }
        if Instant::now() >= deadline {
            terminate(&mut child);
            break Outcome::TimedOut;
        }

        std::thread::sleep(interval);
        interval = (interval * 2).min(POLL_MAX);
    };

    // On a clean exit the output is the answer and is worth waiting a moment for; on a kill it is
    // at best a fragment and the caller is getting an error either way.
    let patience = match outcome {
        Outcome::Exited(_) => COLLECT_AFTER_EXIT,
        Outcome::Cancelled | Outcome::TimedOut | Outcome::Unwaitable(_) => COLLECT_AFTER_KILL,
    };
    let (stdout, stderr) = collect(&receiver, patience);

    match outcome {
        Outcome::Exited(status) => Ok(ProbeOutput {
            stdout,
            stderr,
            status,
        }),
        Outcome::Cancelled => Err(ToolError::Cancelled {
            path: binary.clone(),
        }),
        Outcome::TimedOut => {
            tracing::warn!(binary = %binary, timeout_ms = options.timeout.as_millis(), "probe timed out and was killed");
            Err(ToolError::Timeout {
                path: binary.clone(),
                after: options.timeout,
            })
        }
        Outcome::Unwaitable(source) => Err(ToolError::Spawn {
            path: binary.clone(),
            source,
        }),
    }
}

/// How the wait loop ended.
#[derive(Debug)]
enum Outcome {
    /// The child exited on its own, with this code, or `None` if a signal ended it.
    Exited(Option<i32>),
    /// The token was cancelled and the child was killed.
    Cancelled,
    /// The deadline passed and the child was killed.
    TimedOut,
    /// `wait` itself failed.
    Unwaitable(std::io::Error),
}

/// Kill the child and reap it, so that no zombie is left behind.
///
/// Both calls are allowed to fail without comment: a child that exited between the last `try_wait`
/// and this call cannot be killed, and that race is the success case rather than a problem.
fn terminate(child: &mut std::process::Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// Which stream a collected string came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stream {
    Stdout,
    Stderr,
}

/// Start a detached thread reading one pipe to end-of-file.
///
/// The thread outlives this function when the child was killed and something it spawned still holds
/// the pipe; see the comment in [`run`]. It ends on its own, and it holds nothing but the pipe and
/// a buffer.
fn spawn_reader<R: std::io::Read + Send + 'static>(
    stream: Option<R>,
    which: Stream,
    sender: &std::sync::mpsc::Sender<(Stream, String)>,
) {
    let Some(mut stream) = stream else {
        // Nothing to read: report immediately so that the collector's count is right.
        let _ = sender.send((which, String::new()));
        return;
    };

    let sender = sender.clone();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        // A read failure loses the tail of a stream that is being reported, not computed on.
        let _ = std::io::Read::read_to_end(&mut stream, &mut bytes);
        // The receiver is gone when the probe was abandoned; nothing to do about it and nothing
        // that needs doing.
        let _ = sender.send((which, String::from_utf8_lossy(&bytes).into_owned()));
    });
}

/// Wait up to `patience` for both readers, and take whatever arrived.
///
/// A stream that does not arrive in time is empty rather than absent: the caller wants what the
/// binary said, and "nothing, because we stopped waiting" and "nothing, because it said nothing"
/// lead to the same message.
fn collect(
    receiver: &std::sync::mpsc::Receiver<(Stream, String)>,
    patience: Duration,
) -> (String, String) {
    let deadline = Instant::now() + patience;
    let mut stdout = String::new();
    let mut stderr = String::new();

    for _ in 0..2 {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match receiver.recv_timeout(remaining) {
            Ok((Stream::Stdout, text)) => stdout = text,
            Ok((Stream::Stderr, text)) => stderr = text,
            Err(_) => break,
        }
    }

    (stdout, stderr)
}

/// The security boundary: only regular files are executed.
///
/// `docs/ARCHITECTURE.md` §11 makes the point that a `.ly` file is a program. So is whatever a
/// `PATH` entry happens to name, and discovery walks directories a user may not control. Refusing
/// anything that is not a regular file is small, but it is the difference between "we ran the
/// binary you configured" and "we ran whatever was at that path".
fn refuse_unless_regular_file(binary: &VfsPath) -> Result<()> {
    // `metadata` follows symbolic links, which is correct here: `/opt/homebrew/bin/lilypond` is a
    // link, and the thing that would be executed is its target.
    match std::fs::metadata(binary.as_std_path()) {
        Ok(metadata) if metadata.is_file() => Ok(()),
        Ok(metadata) => Err(ToolError::Refused {
            path: binary.clone(),
            reason: if metadata.is_dir() {
                RefusalReason::IsDirectory
            } else {
                RefusalReason::NotARegularFile
            },
        }),
        Err(_) => Err(ToolError::Refused {
            path: binary.clone(),
            reason: RefusalReason::Missing,
        }),
    }
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code; the allowance is an
    // inner attribute on the `#[cfg(test)]` module and nowhere wider.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn path(text: &str) -> VfsPath {
        VfsPath::new(text).expect("the test path is absolute")
    }

    #[test]
    fn a_directory_is_refused_without_being_executed() {
        let error = refuse_unless_regular_file(&path(env!("CARGO_MANIFEST_DIR"))).unwrap_err();
        assert!(
            matches!(
                error,
                ToolError::Refused {
                    reason: RefusalReason::IsDirectory,
                    ..
                }
            ),
            "{error:?}"
        );
    }

    #[test]
    fn a_missing_path_is_refused_by_name() {
        let candidate = path("/nonexistent/lilyforge/probe/target");
        let error = refuse_unless_regular_file(&candidate).unwrap_err();
        assert_eq!(error.path(), Some(&candidate));
        assert!(error.to_string().contains("does not exist"), "{error}");
    }

    #[test]
    fn abbreviated_output_quotes_the_first_line_only() {
        let output = ProbeOutput {
            stdout: "not lilypond at all\nsecond line\n".to_owned(),
            stderr: String::new(),
            status: Some(0),
        };
        assert_eq!(output.abbreviated(), "it printed `not lilypond at all`");
    }

    #[test]
    fn abbreviated_output_truncates_on_a_character_boundary() {
        let output = ProbeOutput {
            // Multi-byte characters, so a byte-wise truncation would panic or produce mojibake.
            stdout: "é".repeat(QUOTED_OUTPUT_LIMIT * 2),
            stderr: String::new(),
            status: Some(0),
        };
        let abbreviated = output.abbreviated();
        assert!(abbreviated.ends_with("…`"), "{abbreviated}");
        assert_eq!(
            abbreviated.chars().filter(|c| *c == 'é').count(),
            QUOTED_OUTPUT_LIMIT
        );
    }

    #[test]
    fn silence_and_a_failing_status_are_both_reported() {
        let output = ProbeOutput {
            stdout: "   \n".to_owned(),
            stderr: String::new(),
            status: Some(127),
        };
        // The status is what distinguishes a missing shared library from a quiet program.
        assert_eq!(
            output.abbreviated(),
            "it exited with status 127 and printed nothing"
        );

        let signalled = ProbeOutput {
            stdout: String::new(),
            stderr: String::new(),
            status: None,
        };
        assert!(signalled.abbreviated().contains("terminated by a signal"));
    }

    #[test]
    fn standard_error_is_read_when_standard_output_is_empty() {
        let output = ProbeOutput {
            stdout: "\n \n".to_owned(),
            stderr: "GNU LilyPond 2.26.0".to_owned(),
            status: Some(0),
        };
        assert_eq!(output.text(), "GNU LilyPond 2.26.0");
    }
}
