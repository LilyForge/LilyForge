// SPDX-License-Identifier: GPL-3.0-or-later

//! The standalone LilyPond language server.
//!
//! # Charter
//!
//! **Owns**: a binary wrapping the `lilyls` library over stdio, plus reference configurations for
//! third-party editors.
//!
//! **Does not own**: any feature. If a capability exists here and not in the `lilyls` library, it
//! is in the wrong place — see [`docs/ARCHITECTURE.md`][arch] §3.12.
//!
//! **Depends on**: `lilyls`, plus the synchronous transport crate (`lsp-server`) confined to this
//! binary alone — see [`docs/DEPENDENCIES.md`][deps] §3.20 for why a synchronous, thread-and-
//! channel transport is the deliberate choice, not `tokio`.
//!
//! # Status
//!
//! The LSP transport, on top of the `lilyls` library.
//!
//! The banner goes to **standard error**, not standard output: stdout carries the Language Server
//! Protocol framing from the moment [`dispatch::run`] takes over, and any byte written to it that
//! is not a protocol message corrupts the session.
//!
//! [arch]: https://github.com/LilyForge/LilyForge/blob/main/docs/ARCHITECTURE.md
//! [deps]: https://github.com/LilyForge/LilyForge/blob/main/docs/DEPENDENCIES.md

// `docs/CONVENTIONS.md` §1.1 requires both at every crate root.
#![deny(missing_docs)]
#![forbid(unsafe_code)]

mod dispatch;

use std::io::{self, Write};
use std::process::ExitCode;

use camino::Utf8PathBuf;
use clap::Parser;
use lilycore::config::{LogConfig, LogFormat, LogLevel};
use lilycore::obs::{self, ObsConfig};
use lilycore::vfs::VfsPath;

/// The standalone LilyPond language server, speaking LSP 3.17 over stdio.
#[derive(Debug, Parser)]
#[command(name = "lilyls-server", version)]
struct Cli {
    /// Write routine logging to this file (daily-rotating), instead of only the startup banner
    /// and fatal errors on stderr. Must be absolute — a relative path would be resolved against
    /// whichever directory the editor happened to launch this process in, which is not a
    /// directory the user chose.
    #[arg(long, value_name = "PATH")]
    log_file: Option<Utf8PathBuf>,

    /// How much to log to `--log-file`. Ignored if `--log-file` is not given.
    #[arg(long, value_enum, default_value = "info")]
    log_level: CliLogLevel,
}

/// A `clap`-friendly mirror of [`LogLevel`] (which does not itself implement [`clap::ValueEnum`]).
#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum CliLogLevel {
    /// Log nothing.
    Off,
    /// Failures needing the user's attention.
    Error,
    /// Recoverable anomalies.
    Warn,
    /// Lifecycle events.
    Info,
    /// Verbose diagnostic detail.
    Debug,
    /// Everything, including per-request tracing.
    Trace,
}

impl From<CliLogLevel> for LogLevel {
    fn from(level: CliLogLevel) -> Self {
        match level {
            CliLogLevel::Off => Self::Off,
            CliLogLevel::Error => Self::Error,
            CliLogLevel::Warn => Self::Warn,
            CliLogLevel::Info => Self::Info,
            CliLogLevel::Debug => Self::Debug,
            CliLogLevel::Trace => Self::Trace,
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();

    // Not `eprintln!`: `docs/CONVENTIONS.md` §4 reserves the printing macros for
    // `apps/lilyforge-cli`, and a failed write to stderr should be reported through the exit
    // status rather than silently swallowed.
    if let Err(error) = print_banner() {
        return exit_with(&format!("failed to write the startup banner: {error}"));
    }

    if let Some(log_file) = &cli.log_file {
        // `VfsPath::new` is the same absoluteness check `LogConfig::file`'s own documentation
        // requires; validated here, up front, rather than left for `obs::init` to reject deep
        // inside logging setup.
        if let Err(error) = VfsPath::new(log_file) {
            return exit_with(&format!("--log-file must be an absolute path: {error}"));
        }
    }

    let log_config = LogConfig {
        level: cli.log_level.into(),
        file: cli.log_file,
        format: LogFormat::Compact,
    };
    // Bound to `_guard` for the rest of `main`: dropping it flushes the log file's buffered
    // writer, so it must outlive `dispatch::run`.
    let _guard = match obs::init(&ObsConfig::from_log_config(&log_config)) {
        Ok(guard) => Some(guard),
        Err(error) => {
            // Logging failed to start; this is exactly the kind of fatal condition stderr is
            // reserved for even with `--log-file` set, since there is nowhere else to say it.
            let mut stderr = io::stderr().lock();
            let _ = writeln!(
                stderr,
                "lilyls-server: failed to initialise logging: {error}"
            );
            None
        }
    };

    match dispatch::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => exit_with(&format!("{error}")),
    }
}

fn print_banner() -> io::Result<()> {
    let mut stderr = io::stderr().lock();
    writeln!(
        stderr,
        "{} {}",
        env!("CARGO_PKG_NAME"),
        lilycore::build_info::BuildInfo::current()
    )?;
    stderr.flush()
}

fn exit_with(message: &str) -> ExitCode {
    let mut stderr = io::stderr().lock();
    let _ = writeln!(stderr, "lilyls-server: {message}");
    ExitCode::FAILURE
}
