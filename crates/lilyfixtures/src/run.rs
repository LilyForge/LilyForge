// SPDX-License-Identifier: MIT OR Apache-2.0

//! Running a LilyPond to its end from a test, with a deadline.
//!
//! [`run_lilypond`] is what a test uses in place of [`Command::output`], which waits for as long as
//! the process does.
//!
//! # LilyPond on Windows does not always finish
//!
//! Measured in December 2026 with LilyPond 2.26.0 on a hosted Windows Server 2025, 200 runs each of
//! `large/dense-orchestral-page`: it died of an access violation never on the bare score, once with
//! only the test harness included, and twice with the playback interpretation as well, at different
//! points of the same run and without a word. One sweep of the corpus there also stopped for good
//! where it normally takes four minutes.
//!
//! So on Windows, and only there, a LilyPond that dies that way or passes its deadline is started
//! again, at most twice, and each time is announced on standard error. A refused score, or any other
//! exit status, is an answer and is returned the first time.

use std::io::Read;
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::gate::announce;

/// How many times a LilyPond that gives no answer on Windows is started before that is the result.
const ATTEMPTS: u32 = if cfg!(windows) { 3 } else { 1 };

/// How long the pipes of a process that has exited may stay open before it counts as stuck: another
/// process holding them would otherwise be waited for without end.
const PIPE_GRACE: Duration = Duration::from_secs(30);

/// How long a single compile may run before it is treated as a failure and killed.
///
/// See [`crate::verify`]'s *Every invocation has a deadline* section for the full
/// reasoning. Ninety seconds is roughly six times the slowest *legitimate* fixture measured
/// (`large/multi-movement`, about fifteen seconds) — real margin for a slower machine — as a
/// backstop against an ordinary slow-but-finite compile. It is deliberately **not** sized around
/// `fixtures/includes/cycle-a.ly`'s runaway growth (that fixture is excluded from the automatic
/// sweep instead, precisely because no wall-clock bound both wide enough for a legitimate slow
/// compile and tight enough to keep that fixture's memory use sane exists at the growth rate
/// measured).
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(90);

/// Environment override for [`DEFAULT_TIMEOUT`], in whole seconds.
///
/// The ninety seconds above is six times a *measured* fifteen, and that measurement was taken on
/// one machine. Slower ones exist,
/// and `large/multi-movement` exceeded the whole ninety seconds on one — so the margin that reads
/// as generous is a property of the hardware the fixture was timed on, not of the fixture.
/// Widening the shipped default to cover the slowest machine anyone might use would blunt the
/// backstop for everyone else, so the default stays where the measurement put it and an
/// environment that knows it is slow says so.
///
/// Ignored, with a warning, unless it is a positive whole number of seconds: a mistyped bound is
/// a mistake to report, not a reason to run with no bound at all.
const TIMEOUT_VARIABLE: &str = "LILYFORGE_FIXTURE_COMPILE_TIMEOUT_SECS";

/// [`DEFAULT_TIMEOUT`], or whatever [`TIMEOUT_VARIABLE`] says instead.
///
/// Read per compile rather than cached: it is called once per fixture, immediately before spawning
/// a process that runs for seconds, so the cost is not measurable and there is no stale snapshot to
/// reason about.
pub(crate) fn timeout() -> Duration {
    let Ok(value) = std::env::var(TIMEOUT_VARIABLE) else {
        return DEFAULT_TIMEOUT;
    };
    match value.parse::<u64>() {
        Ok(seconds) if seconds > 0 => Duration::from_secs(seconds),
        _ => {
            tracing::warn!(
                variable = TIMEOUT_VARIABLE,
                value,
                default_s = DEFAULT_TIMEOUT.as_secs(),
                "ignoring a compile timeout override that is not a positive whole number of seconds"
            );
            DEFAULT_TIMEOUT
        }
    }
}

/// How often the wait loop polls the child for exit, once [`spawn_reader`] threads are already
/// draining its pipes. Short enough that a fast, legitimate compile is not padded noticeably;
/// coarse enough not to spin a core busily for the whole of [`DEFAULT_TIMEOUT`].
const POLL_INTERVAL: Duration = Duration::from_millis(20);

/// How a bounded run ended.
#[derive(Debug)]
pub(crate) enum Finished {
    /// The process exited on its own and its output was read to the end.
    Exited(Output),
    /// The deadline passed first; the process was killed and reaped.
    TimedOut,
    /// The process exited, and something else kept its output open past [`PIPE_GRACE`].
    OutputHeldOpen,
}

/// Run `command`, a LilyPond, to its end and capture what it wrote.
///
/// The deadline is ninety seconds, or `LILYFORGE_FIXTURE_COMPILE_TIMEOUT_SECS`. See the module
/// documentation for what happens on Windows.
///
/// # Errors
///
/// Whatever starting the process returns, and [`std::io::ErrorKind::TimedOut`] if it gave no answer
/// within the deadline.
pub fn run_lilypond(command: &mut Command) -> std::io::Result<Output> {
    let timeout = timeout();
    match until_it_answers(command, timeout, true)? {
        Finished::Exited(output) => Ok(output),
        Finished::TimedOut | Finished::OutputHeldOpen => Err(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            format!("no answer within {} s: {command:?}", timeout.as_secs()),
        )),
    }
}

/// Run `command` under `timeout`, again where the module documentation says so. `repeat_timeouts` is
/// false where not finishing is an answer too.
pub(crate) fn until_it_answers(
    command: &mut Command,
    timeout: Duration,
    repeat_timeouts: bool,
) -> std::io::Result<Finished> {
    let mut attempt = 1;
    loop {
        let finished = run_with_timeout(command, timeout)?;
        let reason = match &finished {
            Finished::Exited(output) if died_of_access_violation(output.status) => {
                "died of an access violation"
            }
            Finished::TimedOut if repeat_timeouts => "did not finish before its deadline",
            Finished::OutputHeldOpen => "exited, but its output stayed open",
            Finished::Exited(_) | Finished::TimedOut => return Ok(finished),
        };
        announce(&format!(
            "lilyfixtures: LilyPond {reason} (attempt {attempt} of {ATTEMPTS}): {command:?}"
        ));
        if attempt == ATTEMPTS {
            return Ok(finished);
        }
        attempt += 1;
    }
}

/// Whether the process died of an access violation, as opposed to refusing a score.
fn died_of_access_violation(status: ExitStatus) -> bool {
    // `STATUS_ACCESS_VIOLATION`, which Windows reports as a signed number.
    cfg!(windows) && status.code() == Some(0xC000_0005_u32.cast_signed())
}

/// Runs `command`, killing and reaping it if it has not exited within `timeout`.
///
/// Both pipes are drained by detached reader threads from the moment the child is spawned, so a
/// child whose combined output exceeds the OS pipe buffer cannot deadlock this function (it would
/// otherwise block writing while this function blocked waiting, with neither side moving) — the
/// same hazard, and the same fix, [`lilytool::exec::run`](../../lilytool/src/exec.rs) documents
/// for the same reason. On a timeout the child's own output is discarded rather than awaited: a
/// killed process's output is at best a fragment, and the caller is about to report a timeout
/// either way.
///
/// # Errors
///
/// Whatever spawning `command`, or waiting for it, returns.
fn run_with_timeout(command: &mut Command, timeout: Duration) -> std::io::Result<Finished> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn()?;

    let (sender, receiver) = mpsc::channel::<(bool, Vec<u8>)>();
    spawn_reader(child.stdout.take(), true, &sender);
    spawn_reader(child.stderr.take(), false, &sender);
    drop(sender);

    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            terminate(&mut child);
            return Ok(Finished::TimedOut);
        }
        std::thread::sleep(POLL_INTERVAL);
    };

    let deadline = Instant::now() + PIPE_GRACE;
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    for _ in 0..2 {
        match receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok((true, bytes)) => stdout = bytes,
            Ok((false, bytes)) => stderr = bytes,
            Err(_) => return Ok(Finished::OutputHeldOpen),
        }
    }
    Ok(Finished::Exited(Output {
        status,
        stdout,
        stderr,
    }))
}

/// Kill the child and reap it, so that no zombie is left behind.
///
/// Both calls are allowed to fail without comment: a child that exited between the last
/// `try_wait` and this call cannot be killed, and that race is the success case rather than a
/// problem.
fn terminate(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// Start a detached thread reading one pipe to end-of-file, reporting which stream it was via
/// `is_stdout` so the receiver does not need a third enum just for this module.
fn spawn_reader<R: Read + Send + 'static>(
    stream: Option<R>,
    is_stdout: bool,
    sender: &mpsc::Sender<(bool, Vec<u8>)>,
) {
    let Some(mut stream) = stream else {
        let _ = sender.send((is_stdout, Vec::new()));
        return;
    };

    let sender = sender.clone();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        // A read failure loses the tail of a stream that is being reported, not computed on.
        let _ = stream.read_to_end(&mut bytes);
        let _ = sender.send((is_stdout, bytes));
    });
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code; the allowance is an
    // inner attribute on the `#[cfg(test)]` module and nowhere wider.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    /// A shell command for these tests, spelled for whichever host is running them.
    ///
    /// `run_with_timeout` spawns, polls, kills and reaps, and killing and reaping are precisely
    /// where Unix and Windows differ — so these four tests are worth running on both rather than
    /// gated to the platform whose spellings happened to come first. `sh`, `sleep` and `yes` are
    /// not on a Windows runner's `PATH` at all, which is what they failed with: "program not
    /// found". `powershell` is Windows `PowerShell` 5.1, present in every Windows install;
    /// `pwsh` is not (see `.github/actions/workspace-build-env`).
    fn shell(unix: &str, windows: &str) -> Command {
        if cfg!(windows) {
            let mut command = Command::new("powershell");
            command.args(["-NoProfile", "-NonInteractive", "-Command", windows]);
            command
        } else {
            let mut command = Command::new("sh");
            command.arg("-c").arg(unix);
            command
        }
    }

    /// The whole reason `run_with_timeout` exists: a process that never exits on its own — no real
    /// LilyPond needed, `sleep` stands in for exactly the same shape of hazard
    /// `fixtures/includes/cycle-a.ly` triggers in the real binary — is killed within a bounded time
    /// of its deadline, rather than left to run indefinitely.
    #[test]
    fn a_process_that_never_exits_is_killed_at_its_deadline() {
        let mut command = shell("sleep 300", "Start-Sleep -Seconds 300");

        let start = Instant::now();
        let outcome =
            run_with_timeout(&mut command, Duration::from_millis(200)).expect("the shell spawns");
        let elapsed = start.elapsed();

        assert!(matches!(outcome, Finished::TimedOut), "{outcome:?}");
        assert!(
            elapsed < Duration::from_secs(5),
            "the deadline should be honoured promptly, took {elapsed:?}"
        );
    }

    /// The companion case: a process that exits well within the deadline reports its real output
    /// and exit status, not a manufactured timeout.
    #[test]
    fn a_process_that_exits_promptly_reports_its_real_output() {
        let mut command = shell(
            "echo out-line; echo err-line 1>&2; exit 0",
            "Write-Output 'out-line'; [Console]::Error.WriteLine('err-line'); exit 0",
        );

        let outcome =
            run_with_timeout(&mut command, Duration::from_secs(5)).expect("the shell spawns");

        let Finished::Exited(output) = outcome else {
            panic!("expected the process to exit before the deadline: {outcome:?}");
        };
        assert!(output.status.success());
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "out-line");
        assert_eq!(String::from_utf8_lossy(&output.stderr).trim(), "err-line");
    }

    /// A failing exit status is reported as such, not conflated with a timeout.
    #[test]
    fn a_process_that_exits_with_failure_reports_failure_not_a_timeout() {
        let mut command = shell("exit 1", "exit 1");

        let outcome =
            run_with_timeout(&mut command, Duration::from_secs(5)).expect("the shell spawns");

        let Finished::Exited(output) = outcome else {
            panic!("expected the process to exit before the deadline: {outcome:?}");
        };
        assert!(!output.status.success());
    }

    /// A child whose combined output exceeds a typical OS pipe buffer must not deadlock this
    /// function — see `run_with_timeout`'s own documentation for why the readers are detached
    /// rather than read after the child exits.
    #[test]
    fn output_larger_than_a_pipe_buffer_does_not_deadlock() {
        // A megabyte comfortably exceeds every platform's default pipe buffer (64 KiB on Linux and
        // macOS), so the child would block writing if this function were not draining it live.
        let mut command = shell(
            "yes | head -c 1000000",
            "[Console]::Out.Write('x' * 1000000)",
        );

        let start = Instant::now();
        let outcome =
            run_with_timeout(&mut command, Duration::from_secs(10)).expect("the shell spawns");
        let elapsed = start.elapsed();

        let Finished::Exited(output) = outcome else {
            panic!("expected the process to exit before the deadline: {outcome:?}");
        };
        assert!(output.status.success());
        // At least, not exactly: the assertion is that every byte arrived, and PowerShell's own
        // redirection may append an encoding preamble or a trailing newline of its own. A short
        // read is what a deadlock or a dropped reader would produce, and that is what this catches.
        assert!(
            output.stdout.len() >= 1_000_000,
            "{} bytes",
            output.stdout.len()
        );
        assert!(
            elapsed < Duration::from_secs(10),
            "should not have hit the deadline: {elapsed:?}"
        );
    }

    /// A deadline that is not an answer is reached as many times as the platform allows; one that
    /// is, once.
    #[test]
    fn a_deadline_is_repeated_only_where_it_is_not_an_answer() {
        for (repeat, expected) in [(true, ATTEMPTS), (false, 1)] {
            let mut command = shell("sleep 300", "Start-Sleep -Seconds 300");
            let start = Instant::now();
            let outcome = until_it_answers(&mut command, Duration::from_millis(200), repeat)
                .expect("the shell spawns");
            assert!(matches!(outcome, Finished::TimedOut), "{outcome:?}");
            assert!(start.elapsed() >= Duration::from_millis(200) * expected);
        }
    }
}
