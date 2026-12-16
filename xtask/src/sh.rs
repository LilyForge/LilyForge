// SPDX-License-Identifier: MIT OR Apache-2.0

//! Running external commands.
//!
//! Everything `xtask` executes goes through here, as an argument vector handed to
//! [`std::process::Command`]. No string is ever passed to a shell: quoting rules differ between
//! `sh` and `cmd.exe`, and a workspace that must build on three platforms cannot afford to know
//! which one it is talking to.
//!
//! Output is streamed to this process's own stdout and stderr rather than captured. Every command
//! `xtask` runs is a compiler or a linter whose diagnostics are the point of running it, and a
//! contributor watching `cargo xtask ci` should see them as they appear rather than in a block
//! after the fact. The one command whose output is data — `cargo metadata` — is read through the
//! `cargo_metadata` crate, which captures it itself.

use std::fmt;
use std::process::Command;

use crate::context::Context;
use crate::report;

/// A command that could not be started, or that ran and failed.
#[derive(Debug)]
pub(crate) struct CommandError {
    /// The command line as it would be typed, for reproduction by hand.
    line: String,
    /// The directory the command ran in.
    directory: String,
    /// `None` when the process could not be started at all.
    status: Option<i32>,
    /// What the reader should do next. Never omitted: an error that only says what failed is
    /// incomplete (`docs/CONVENTIONS.md` EH-3).
    next_step: String,
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "`{}` ", self.line)?;
        match self.status {
            Some(code) => write!(f, "exited with status {code}")?,
            None => write!(f, "could not be started")?,
        }
        write!(f, " (in `{}`)", self.directory)?;
        write!(f, "\n  Next: {}", self.next_step)
    }
}

impl std::error::Error for CommandError {}

/// A command to run, built up before execution.
#[derive(Debug)]
pub(crate) struct Cmd<'a> {
    context: &'a Context,
    program: String,
    args: Vec<String>,
    env: Vec<(String, String)>,
    next_step: String,
}

impl<'a> Cmd<'a> {
    /// Start describing a command. It runs from the workspace root, never from the current
    /// directory, so that `cargo xtask` behaves identically wherever it is invoked.
    pub(crate) fn new(context: &'a Context, program: impl Into<String>) -> Self {
        Self {
            context,
            program: program.into(),
            args: Vec::new(),
            env: Vec::new(),
            next_step: "re-run the command above and read its output".to_owned(),
        }
    }

    /// Append arguments.
    #[must_use]
    pub(crate) fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    /// Set an environment variable for the child only.
    #[must_use]
    pub(crate) fn env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

    /// The advice attached to the error if this command fails.
    #[must_use]
    pub(crate) fn next_step(mut self, next_step: impl Into<String>) -> Self {
        self.next_step = next_step.into();
        self
    }

    /// Run the command, streaming its output.
    ///
    /// # Errors
    ///
    /// Returns a [`CommandError`] if the process cannot be started or exits non-zero. The message
    /// names the command line, the exit status, the directory it ran in, and what to do next.
    pub(crate) fn run(self) -> Result<(), CommandError> {
        let line = self.line();
        if self.context.is_verbose() {
            report::command(&line);
        }

        let mut command = Command::new(&self.program);
        command
            .args(&self.args)
            .current_dir(self.context.workspace_root());
        for (key, value) in &self.env {
            command.env(key, value);
        }

        match command.status() {
            Ok(status) if status.success() => Ok(()),
            Ok(status) => Err(self.error(line, status.code(), None)),
            Err(error) => Err(self.error(line, None, Some(&error.to_string()))),
        }
    }

    fn line(&self) -> String {
        let mut line = self.program.clone();
        for arg in &self.args {
            line.push(' ');
            if arg.contains(' ') {
                line.push('"');
                line.push_str(arg);
                line.push('"');
            } else {
                line.push_str(arg);
            }
        }
        line
    }

    fn error(self, line: String, status: Option<i32>, spawn_failure: Option<&str>) -> CommandError {
        let next_step = match spawn_failure {
            Some(reason) => format!(
                "`{}` could not be executed ({reason}). Check that it is installed and on PATH.",
                self.program
            ),
            None => self.next_step,
        };
        CommandError {
            line,
            directory: self.context.workspace_root().to_string(),
            status,
            next_step,
        }
    }
}
