// SPDX-License-Identifier: GPL-3.0-or-later

//! The headless LilyForge command-line interface.
//!
//! # Charter
//!
//! **Owns**: a command-line surface over every crate in the ecosystem, with human-readable and
//! `--json` output and normalised exit codes.
//!
//! This binary is the enforcement mechanism for [ADR-0004][adr], *logic in Rust*: every capability
//! the IDE has is exposed here headlessly, as a subcommand. A feature that cannot be driven from
//! here has logic in the GUI, and that is a defect — see [`docs/ARCHITECTURE.md`][arch] §3.13.
//!
//! **Depends on**: `lilycore`, `lilytool`, `lilyproject`, `lilybuild`, `lilyparse`, `groblens`,
//! `grobtrace`, `lilyplay`, `lilybridge`, and — behind the non-default `fixtures` feature —
//! `lilyfixtures`.
//!
//! [adr]: https://github.com/LilyForge/LilyForge/blob/main/docs/adr/0004-logic-in-rust.md
//! [arch]: https://github.com/LilyForge/LilyForge/blob/main/docs/ARCHITECTURE.md
//!
//! # The order of startup, and why it is that order
//!
//! `lilyforge --help` has a **50 ms budget**, and everything below costs more than the whole budget:
//! resolving three configuration files, installing a `tracing` subscriber, discovering LilyPond. So
//! the order is:
//!
//! 1. **`clap` parses.** `--help` and a usage error both finish here, having read nothing and
//!    opened nothing.
//! 2. **Configuration**, from the files that exist and the flags that were given.
//! 3. **Observability**, from the two together.
//! 4. **The signal handler**, so that Ctrl-C works for the whole of the actual work.
//! 5. **The command**, which discovers a toolchain only if it needs one.
//!
//! # Blocking work on an async runtime
//!
//! `lilytool` is synchronous by design: it sits beneath `lilyparse`, which must not carry `tokio`
//! into the dependency closure of anyone who wants only a parser. The runtime here exists for the
//! **signal handling** — the handler is a task, the command is a `spawn_blocking`, and the handler
//! cancels the token the command is watching. That is why blocking calls are permitted here and why
//! they are not on the executor (`docs/ARCHITECTURE.md` §8).

// `docs/CONVENTIONS.md` §1.1 requires both at every crate root.
#![deny(missing_docs)]
#![forbid(unsafe_code)]
// Carve-out from the workspace lint policy, and the only one `docs/CONVENTIONS.md` §4 grants:
// this is the crate whose output *is* the product. The prohibition it lifts exists to stop
// diagnostics being written to the console instead of through `tracing`, which remains in force
// here — user-facing output is permitted, logging by `println!` is not.
#![allow(clippy::print_stdout)]

mod cmd;
mod ctx;
mod exit;
mod json;
mod output;

use anyhow::{Context as _, Result};
use camino::Utf8PathBuf;
use clap::Parser;
use lilycore::cancel::CancellationToken;
use lilycore::config::LogLevel;
use lilycore::obs::{self, ObsConfig};
use lilycore::vfs::VfsPath;

use crate::cmd::Commands;
use crate::ctx::Context;
use crate::exit::Exit;
use crate::json::VersionResponse;
use crate::output::{Output, OutputMode};

/// The headless interface to the LilyForge ecosystem.
#[derive(Debug, Parser)]
// A command-line flag set is exactly the shape this lint warns about, and the refactoring it
// suggests — bundling the flags into enums — would change the `clap` derive's output, which is the
// user interface. The flags are independent because the user may give any combination of them.
#[allow(clippy::struct_excessive_bools)]
#[command(
    name = "lilyforge",
    about = "The headless LilyForge command-line interface",
    long_about = None,
    // The built-in `--version` prints one line. `lilytool` wants three, one of which
    // needs a discovered toolchain, so the flag is handled by hand below.
    disable_version_flag = true,
    // Built from `Exit` rather than written out, so that adding a code cannot
    // leave the help saying something else.
    after_help = exit_code_summary()
)]
struct Cli {
    /// Print the CLI, workspace and LilyPond versions, then exit.
    #[arg(short = 'V', long, global = true)]
    version: bool,

    /// Read this configuration file as the highest-precedence layer.
    #[arg(long, global = true, value_name = "PATH")]
    config: Option<Utf8PathBuf>,

    /// Use this LilyPond, and search for no other.
    #[arg(long, global = true, value_name = "PATH")]
    lilypond: Option<Utf8PathBuf>,

    /// How much to log to standard error.
    #[arg(long, global = true, value_name = "LEVEL")]
    log_level: Option<String>,

    /// Also write the log to this file.
    #[arg(long, global = true, value_name = "PATH")]
    log_file: Option<Utf8PathBuf>,

    /// Emit one JSON document on standard output instead of prose.
    #[arg(long, global = true)]
    json: bool,

    /// Never colour the output.
    #[arg(long, global = true)]
    no_color: bool,

    /// Log more. Repeatable: `-v` is debug, `-vv` is trace.
    #[arg(short, long, global = true, action = clap::ArgAction::Count)]
    verbose: u8,

    /// Log nothing but errors.
    #[arg(short, long, global = true, conflicts_with = "verbose")]
    quiet: bool,

    #[command(subcommand)]
    command: Option<Commands>,
}

/// The exit-code line in `--help`, generated from [`Exit`].
fn exit_code_summary() -> String {
    let codes = Exit::ALL
        .iter()
        .map(|exit| format!("{} {}", exit.code(), exit.describe()))
        .collect::<Vec<_>>()
        .join(" · ");
    format!("Exit codes: {codes}.\nSee docs/CLI.md for the full reference.")
}

impl Cli {
    /// The log level the flags ask for, if they ask for one.
    ///
    /// `--log-level` is explicit and wins; `-v` and `-q` are the shorthand. A level nobody set is
    /// `None`, so that a configuration file's value is used rather than being overwritten by a
    /// default that only looks like a choice.
    fn log_level(&self) -> Option<LogLevel> {
        if let Some(name) = &self.log_level {
            return match name.to_ascii_lowercase().as_str() {
                "off" => Some(LogLevel::Off),
                "error" => Some(LogLevel::Error),
                "warn" => Some(LogLevel::Warn),
                "info" => Some(LogLevel::Info),
                "debug" => Some(LogLevel::Debug),
                "trace" => Some(LogLevel::Trace),
                _ => None,
            };
        }
        if self.quiet {
            return Some(LogLevel::Error);
        }
        match self.verbose {
            0 => None,
            1 => Some(LogLevel::Debug),
            _ => Some(LogLevel::Trace),
        }
    }

    /// The run-time configuration overrides the flags imply.
    ///
    /// Applied as [`ConfigLayer::Runtime`](lilycore::config::ConfigLayer::Runtime), so that
    /// `config show` reports a flag-set value as coming from the command line rather than
    /// attributing it to a file.
    fn overrides(&self) -> Vec<(String, toml::Value)> {
        let mut overrides = Vec::new();
        if let Some(level) = self.log_level() {
            overrides.push(("log.level".to_owned(), toml::Value::from(level.to_string())));
        }
        if let Some(file) = &self.log_file {
            overrides.push(("log.file".to_owned(), toml::Value::from(file.to_string())));
        }
        overrides
    }

    const fn output_mode(&self) -> OutputMode {
        if self.json {
            OutputMode::Json
        } else {
            OutputMode::Human
        }
    }
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    // `clap` exits `2` on a usage error by itself, which is the value `Exit::Usage` documents. A
    // test asserts the two still agree rather than a comment claiming they do.
    let cli = Cli::parse();
    let output = Output::new(cli.output_mode(), cli.no_color);

    match run(cli, &output).await {
        Ok(exit) => exit.into(),
        Err(error) => {
            output.failure(&error);
            Exit::Failure.into()
        }
    }
}

async fn run(cli: Cli, output: &Output) -> Result<Exit> {
    let token = CancellationToken::new();
    install_signal_handler(token.clone());

    let explicit_config = cli.config.as_ref().map(VfsPath::new).transpose()?;
    let explicit_lilypond = cli.lilypond.as_ref().map(VfsPath::new).transpose()?;
    let overrides = cli.overrides();
    let wants_version = cli.version;
    let command = cli.command;

    let mut context = Context::new(
        token.clone(),
        output.clone(),
        explicit_config.as_ref(),
        explicit_lilypond,
        &overrides,
    )?;

    // Held for the process's lifetime: dropping it stops the file layer flushing.
    let _guard = initialise_observability(&context, output);

    // The workbench resolution's problems, not the core one's. Both read the same files, and the core
    // configuration only knows `log`, `watcher` and `position-encoding` — so a `documentation.root` or
    // `appearance.theme` the IDE uses, written in the very file this command shares with it, was
    // warned about on every run as "not a LilyForge setting". `WorkbenchConfig` holds every key the
    // core one does, so a genuine mistake in those is still reported, and `config show` already
    // lists these same problems.
    for problem in context.workbench.problems() {
        tracing::warn!(key = %problem.key, layer = %problem.layer, "{}", problem.message);
    }

    if wants_version {
        return version(&mut context);
    }

    let Some(command) = command else {
        // No subcommand and no flag. The help is the answer, and it goes to standard error so that
        // `--json`'s contract — standard output carries only the document — is kept even here.
        print_help();
        return Ok(Exit::Usage);
    };

    // The command runs on a blocking thread while the signal handler runs on the executor, so that
    // Ctrl-C is answered even in the middle of a process spawn. No `select!` is needed: cancelling
    // the token is what stops the work, and the work is what reports having been stopped.
    let watched = token.clone();
    let joined = tokio::task::spawn_blocking(move || cmd::dispatch(&mut context, &command)).await;

    match joined.context("the command panicked")? {
        Ok(exit) if watched.is_cancelled() => {
            tracing::debug!(%exit, "the command finished as cancellation arrived");
            Ok(Exit::Cancelled)
        }
        Ok(exit) => Ok(exit),
        Err(error) if watched.is_cancelled() => {
            tracing::debug!(%error, "the command failed while unwinding a cancellation");
            Ok(Exit::Cancelled)
        }
        Err(error) => Err(error),
    }
}

/// `--version`: this binary, the workspace, and the LilyPond that would be used.
///
/// The three together are the first thing anybody pastes into a bug report, which is why the
/// LilyPond version is here and not only in `toolchain list`. Discovery happens **because the user
/// asked**; nothing else in startup does it.
fn version(context: &mut Context) -> Result<Exit> {
    // A machine with no LilyPond still gets its two versions, so `--version` never fails.
    let toolchain = context
        .registry()
        .ok()
        .and_then(|registry| registry.default().cloned());

    let build = lilycore::build_info::BuildInfo::current();
    let response = VersionResponse {
        cli: env!("CARGO_PKG_VERSION").to_owned(),
        workspace: env!("CARGO_PKG_VERSION").to_owned(),
        lilypond: toolchain.as_ref().map(lilytool::Toolchain::version),
        lilypond_binary: toolchain
            .as_ref()
            .map(|toolchain| toolchain.binary().as_str().to_owned()),
        build: build.into(),
    };

    let output = &context.output;
    output.json(&response)?;
    output.line(format!("lilyforge {}", response.cli));
    output.line(format!("workspace {}", response.workspace));
    output.line(format!("build     {build}"));
    match (&response.lilypond, &response.lilypond_binary) {
        (Some(version), Some(binary)) => output.line(format!("lilypond  {version} ({binary})")),
        _ => output.line("lilypond  not found"),
    }

    Ok(Exit::Success)
}

/// Print the help `clap` would have printed, to standard error.
fn print_help() {
    use clap::CommandFactory as _;
    let mut command = Cli::command();
    // A write failure to a closed pipe is not something to fail the process over.
    let _ = command.write_long_help(&mut std::io::stderr());
}

/// Initialise `tracing` from the flags and the resolved configuration.
///
/// A failure here is reported and does not stop the command: a user who cannot write a log file
/// still wants the answer they asked for.
fn initialise_observability(context: &Context, output: &Output) -> Option<obs::ObsGuard> {
    let log = &context.config.all().value.log;
    let mut config = ObsConfig::from_log_config(log).with_colour(output.colour());

    // `CoreConfig` defaults to `info`, which is right for a language server whose log is read
    // afterwards and wrong for a command whose log is a person's terminal: every invocation would
    // open with a line about `tracing` having been initialised. So when **nobody has chosen** a
    // level — no flag, no configuration file — this binary uses `warn`.
    //
    // Deliberately not a run-time configuration override, which would make `config show` report
    // `log.level` as having come from the command line when the user never mentioned it. This is a
    // presentation decision belonging to one binary, and it is taken where presentation decisions
    // belong.
    if context.config.log_level().is_default() {
        config.level = LogLevel::Warn;
    }

    match obs::init(&config) {
        Ok(guard) => Some(guard),
        Err(error) => {
            output.note(format!("warning: cannot set up logging: {error}"));
            None
        }
    }
}

/// Cancel the root token on the first signal; exit immediately on the second.
///
/// The first signal is cooperative: in-flight work sees the token, kills its child processes and
/// unwinds, and the process exits `130` having cleaned up after itself. The second is not, because
/// a user pressing Ctrl-C twice has said the first one did not work, and a program that ignores
/// that is a program they have to reach for `kill -9` to stop.
fn install_signal_handler(token: CancellationToken) {
    tokio::spawn(async move {
        let mut received = 0_u32;
        loop {
            if next_signal().await.is_none() {
                return;
            }
            received += 1;
            if received == 1 {
                tracing::info!("cancelled by a signal; unwinding");
                token.cancel();
            } else {
                std::process::exit(Exit::Cancelled.code().into());
            }
        }
    });
}

/// Wait for `SIGINT`, or for `SIGTERM` where the platform has one.
async fn next_signal() -> Option<()> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut terminate = signal(SignalKind::terminate()).ok()?;
        tokio::select! {
            result = tokio::signal::ctrl_c() => result.ok(),
            signalled = terminate.recv() => signalled,
        }
    }

    #[cfg(not(unix))]
    {
        // Windows has no `SIGTERM`; `ctrl_c` covers Ctrl-C and Ctrl-Break.
        tokio::signal::ctrl_c().await.ok()
    }
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code; the allowance is an
    // inner attribute on the `#[cfg(test)]` module and nowhere wider.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use clap::CommandFactory as _;

    use super::*;

    #[test]
    fn the_command_tree_is_well_formed() {
        // `clap`'s own consistency check: duplicate flags, conflicting short options, an argument
        // referring to a group that does not exist. It panics rather than returning, which is why
        // it is a test and not a run-time check.
        Cli::command().debug_assert();
    }

    #[test]
    fn verbosity_flags_map_onto_levels() {
        let level = |args: &[&str]| {
            Cli::try_parse_from(std::iter::once("lilyforge").chain(args.iter().copied()))
                .unwrap()
                .log_level()
        };

        assert_eq!(level(&["config", "path"]), None);
        assert_eq!(level(&["-v", "config", "path"]), Some(LogLevel::Debug));
        assert_eq!(level(&["-vv", "config", "path"]), Some(LogLevel::Trace));
        assert_eq!(level(&["-vvv", "config", "path"]), Some(LogLevel::Trace));
        assert_eq!(level(&["-q", "config", "path"]), Some(LogLevel::Error));
        // Explicit wins over the shorthand.
        assert_eq!(
            level(&["--log-level", "warn", "config", "path"]),
            Some(LogLevel::Warn)
        );
    }

    #[test]
    fn quiet_and_verbose_cannot_be_given_together() {
        assert!(Cli::try_parse_from(["lilyforge", "-q", "-v", "config", "path"]).is_err());
    }

    #[test]
    fn an_unknown_log_level_is_no_level_rather_than_a_wrong_one() {
        let cli =
            Cli::try_parse_from(["lilyforge", "--log-level", "shout", "config", "path"]).unwrap();
        assert_eq!(cli.log_level(), None);
    }

    #[test]
    fn global_flags_are_accepted_after_the_subcommand() {
        // A user types `lilyforge toolchain list --json`, not `lilyforge --json toolchain list`.
        let cli = Cli::try_parse_from(["lilyforge", "toolchain", "list", "--json"]).unwrap();
        assert!(cli.json);
        assert_eq!(cli.output_mode(), OutputMode::Json);
    }

    #[test]
    fn flag_set_values_become_runtime_overrides() {
        let cli = Cli::try_parse_from([
            "lilyforge",
            "--log-level",
            "debug",
            "--log-file",
            "/tmp/lilyforge.log",
            "config",
            "show",
        ])
        .unwrap();

        let overrides = cli.overrides();
        assert_eq!(overrides.len(), 2);
        assert_eq!(overrides[0].0, "log.level");
        assert_eq!(overrides[0].1.as_str(), Some("debug"));
        assert_eq!(overrides[1].0, "log.file");
    }

    #[test]
    fn a_bad_flag_is_a_usage_error_with_the_code_this_crate_documents() {
        let error = Cli::try_parse_from(["lilyforge", "--no-such-flag"]).unwrap_err();
        assert_eq!(error.exit_code(), i32::from(Exit::Usage.code()));
    }

    /// One line for each command and argument: what a script may type.
    fn describe(command: &clap::Command, path: &str, lines: &mut Vec<String>) {
        use std::fmt::Write as _;

        lines.push(path.to_owned());
        for argument in command.get_arguments() {
            let mut line = format!("{path} ");
            match (argument.get_short(), argument.get_long()) {
                (Some(short), Some(long)) => {
                    let _ = write!(line, "-{short}, --{long}");
                }
                (None, Some(long)) => {
                    let _ = write!(line, "--{long}");
                }
                (Some(short), None) => {
                    let _ = write!(line, "-{short}");
                }
                (None, None) => {
                    let _ = write!(line, "<{}>", argument.get_id());
                }
            }
            if argument.get_action().takes_values() {
                let values: Vec<_> = argument
                    .get_possible_values()
                    .iter()
                    .map(|value| value.get_name().to_owned())
                    .collect();
                let values = if values.is_empty() {
                    "value".to_owned()
                } else {
                    values.join("|")
                };
                let _ = write!(line, " = {values}");
            }
            if argument.is_required_set() {
                line.push_str(", required");
            }
            if matches!(
                argument.get_action(),
                clap::ArgAction::Append | clap::ArgAction::Count
            ) {
                line.push_str(", repeatable");
            }
            for default in argument.get_default_values() {
                let _ = write!(line, ", default {}", default.to_string_lossy());
            }
            lines.push(line);
        }
        for subcommand in command.get_subcommands() {
            // Built only for contributors: see `cmd::fixtures`.
            if subcommand.get_name() != "fixtures" {
                describe(
                    subcommand,
                    &format!("{path} {}", subcommand.get_name()),
                    lines,
                );
            }
        }
    }

    /// A command or an option that disappears here breaks the scripts that use it, so a change to the
    /// snapshot is a change to a contract: see `docs/COMPATIBILITY.md`.
    #[test]
    fn the_command_line_is_the_recorded_one() {
        let mut lines = Vec::new();
        describe(
            &<Cli as clap::CommandFactory>::command(),
            "lilyforge",
            &mut lines,
        );
        insta::assert_snapshot!(lines.join("\n"));
    }
}
