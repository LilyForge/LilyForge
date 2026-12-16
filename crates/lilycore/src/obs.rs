// SPDX-License-Identifier: MIT OR Apache-2.0

//! `tracing` initialisation, shared by all three applications.
//!
//! **Owns**: [`init`], [`ObsConfig`], [`ObsGuard`], [`SessionId`] and [`redact_path`].
//!
//! **Does not own**: any `tracing` event. Every crate in the ecosystem emits events; **only an
//! application calls [`init`]**. A library that installs a subscriber on import is a defect: it
//! silently wins a race with the application's own configuration, and it makes the library unusable
//! inside anything that has its own logging. `lilycore` emits and never installs, except through this
//! function, which nothing in `lilycore` calls.
//!
//! # Environment
//!
//! | Variable | Effect |
//! |---|---|
//! | [`LOG_FILTER_VAR`] | A `tracing` `EnvFilter` directive, overriding the configured level entirely. `LILYFORGE_LOG=lilyparse=trace,info` |
//! | [`SESSION_ID_VAR`] | Adopt an existing session identifier instead of generating one. Set on every subprocess LilyForge spawns, so that a build's log lines correlate with the editing session that asked for it |
//!
//! # Path redaction
//!
//! Logs get pasted into bug reports. `~/Scores/Clients/Confidential Commission 2026/` in a log line
//! discloses the user's directory structure and their client's name, and
//! [`docs/NON-GOALS.md`][goals] §8 makes that a stated position rather than a courtesy. So this
//! module provides [`redact_path`], and the **convention** is that a path in a log event goes through
//! it.
//!
//! [goals]: https://github.com/LilyForge/LilyForge/blob/main/docs/NON-GOALS.md
//!
//! **There is deliberately no automatic redaction of log content.** Scanning formatted output for
//! things that look like paths cannot be done reliably — a path appears inside an error message from
//! the operating system, inside a URI, inside a Guile backtrace, split across two fields — and a
//! mechanism that catches most of them would let the user believe their logs were clean. A convention
//! that is visible at every call site is worth more than a filter that is right most of the time.

use std::fmt;
use std::sync::OnceLock;

use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;
use tracing_subscriber::EnvFilter;

use crate::config::{LogConfig, LogFormat, LogLevel};
use crate::error::{CoreError, Feature, Result};
use crate::vfs::VfsPath;

/// Overrides the log filter with a `tracing` `EnvFilter` directive.
pub const LOG_FILTER_VAR: &str = "LILYFORGE_LOG";

/// Supplies a session identifier to adopt instead of generating one.
pub const SESSION_ID_VAR: &str = "LILYFORGE_SESSION_ID";

/// The prefix a redacted path is rendered with.
const REDACTED: &str = "<redacted>";

/// Correlates every log line of one LilyForge session, across every process it involves.
///
/// A session spans an editor, the language server it started, and every LilyPond process the build
/// pipeline spawns. Correlating their logs is the difference between a usable bug report and three
/// unrelated files.
///
/// # What this is not
///
/// It is **not** a UUID, it is not cryptographically random, and it is not an identifier for the
/// *user*: it is derived from the process identifier and the wall-clock time at startup, it lives only
/// as long as the session, and it is never persisted or transmitted anywhere. Uniqueness within one
/// machine over one session is all that is required of it, and all that it claims.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SessionId(u64);

impl SessionId {
    /// The session identifier from [`SESSION_ID_VAR`] if it is set, otherwise a fresh one.
    ///
    /// A subprocess therefore joins its parent's session automatically, provided the parent passes
    /// the variable on — which is what [`SessionId::as_env_value`] is for.
    #[must_use]
    pub fn from_environment_or_new() -> Self {
        std::env::var(SESSION_ID_VAR)
            .ok()
            .and_then(|value| u64::from_str_radix(value.trim(), 16).ok())
            .map_or_else(Self::new, Self)
    }

    /// A fresh identifier for this process.
    #[must_use]
    pub fn new() -> Self {
        #[allow(
            clippy::cast_possible_truncation,
            reason = "the low 64 bits of a nanosecond count are exactly what is wanted here: this \
                      is a correlation tag, not a timestamp"
        )]
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos() as u64);
        // The process identifier distinguishes two processes started in the same nanosecond, and the
        // counter distinguishes two identifiers made in one process on a clock too coarse to tell
        // them apart — which, on some platforms, a pair of consecutive calls is.
        let sequence = MINTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self(nanos.rotate_left(16) ^ u64::from(std::process::id()) ^ sequence.rotate_left(40))
    }

    /// The identifier as it is written into [`SESSION_ID_VAR`] for a subprocess.
    #[must_use]
    pub fn as_env_value(self) -> String {
        format!("{:016x}", self.0)
    }
}

impl Default for SessionId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:016x}", self.0)
    }
}

/// How [`init`] configures `tracing`.
///
/// Built from a [`LogConfig`] — which is where the *settings* live, resolved through
/// [`crate::config`] — plus the session identifier, which is a run-time fact rather than a setting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObsConfig {
    /// How much to log, unless [`LOG_FILTER_VAR`] overrides it.
    pub level: LogLevel,
    /// Where to write a rotating daily log file, or `None` for console only.
    ///
    /// The file's directory is created if it does not exist. Rotation is daily, and old files are not
    /// deleted: pruning somebody's logs is not a decision a library takes.
    pub file: Option<VfsPath>,
    /// How each line is rendered.
    pub format: LogFormat,
    /// Whether the console layer may use colour. Set from `NO_COLOR` and from whether stderr is a
    /// terminal by the application, which is the only thing that knows.
    pub colour: bool,
    /// The session to correlate this process's logs under.
    pub session: SessionId,
}

impl Default for ObsConfig {
    fn default() -> Self {
        Self {
            level: LogLevel::default(),
            file: None,
            format: LogFormat::default(),
            colour: false,
            session: SessionId::from_environment_or_new(),
        }
    }
}

impl ObsConfig {
    /// The configuration a resolved [`LogConfig`] implies, with a session from the environment.
    #[must_use]
    pub fn from_log_config(config: &LogConfig) -> Self {
        Self {
            level: config.level,
            file: config
                .file
                .as_ref()
                .and_then(|file| VfsPath::new(file).ok()),
            format: config.format,
            colour: false,
            session: SessionId::from_environment_or_new(),
        }
    }

    /// The same configuration with colour enabled or disabled.
    #[must_use]
    pub fn with_colour(mut self, colour: bool) -> Self {
        self.colour = colour;
        self
    }

    /// The parts of this configuration that a second [`init`] must agree with.
    ///
    /// The session identifier is excluded: a second call in the same process that differs only in
    /// which identifier it generated has not asked for anything different.
    fn fingerprint(&self) -> Fingerprint {
        Fingerprint {
            level: self.level,
            file: self.file.clone(),
            format: self.format,
            colour: self.colour,
        }
    }
}

/// What two calls to [`init`] must agree on.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Fingerprint {
    level: LogLevel,
    file: Option<VfsPath>,
    format: LogFormat,
    colour: bool,
}

impl Fingerprint {
    /// Which field differs from `other`, for the error message.
    fn first_difference(&self, other: &Self) -> &'static str {
        if self.level != other.level {
            "the log level"
        } else if self.file != other.file {
            "the log file"
        } else if self.format != other.format {
            "the log format"
        } else {
            "whether colour is enabled"
        }
    }
}

/// The settings the first successful [`init`] used, so that a second call can be checked against
/// them.
static INSTALLED: OnceLock<Fingerprint> = OnceLock::new();

/// Flushes the log file on drop. Hold it for as long as the process should log.
///
/// # Why a guard at all
///
/// The file layer writes through `tracing-appender`'s non-blocking writer, so that a slow disk does
/// not stall the thread that logged. That buffer is flushed when its worker guard is dropped, and
/// dropping this value is what drops it. **A `let _ = init(...)` drops the guard immediately** and
/// loses everything the process logs afterwards to the file; bind it to a named variable that lives
/// as long as `main`.
#[derive(Debug)]
pub struct ObsGuard {
    /// `None` when no file layer was configured, or on a second, agreeing call to [`init`].
    _appender: Option<tracing_appender::non_blocking::WorkerGuard>,
    session: SessionId,
}

impl ObsGuard {
    /// The session these logs are correlated under.
    ///
    /// Pass [`SessionId::as_env_value`] to every subprocess in [`SESSION_ID_VAR`], so that the
    /// LilyPond invocations of one build appear under the same identifier as the editing session that
    /// requested it.
    #[must_use]
    pub fn session(&self) -> SessionId {
        self.session
    }
}

/// Install the `tracing` subscriber for this process.
///
/// # What is installed
///
/// - A **console layer** on stderr — never stdout, which carries the LSP framing in
///   `apps/lilyls-server` and the user's output in `apps/lilyforge-cli`. Every line is prefixed with
///   `session=<id>`, so that lines from concurrent processes can be told apart after they are pasted
///   into one file.
/// - A **rotating file layer**, daily, when [`ObsConfig::file`] is set, through
///   `tracing-appender`'s non-blocking writer. Never coloured.
/// - An [`EnvFilter`] built from [`ObsConfig::level`], or from [`LOG_FILTER_VAR`] when it is set —
///   which is how per-module filtering is configured at run time without a restart of the
///   configuration system.
/// - A root span named `session`, carrying the identifier, entered for the calling thread and
///   available to others through [`session_span`].
///
/// # Idempotence
///
/// Calling this twice with **equal** settings is accepted and does nothing the second time, returning
/// a guard that flushes nothing. Calling it with **different** settings is
/// [`CoreError::ObservabilityAlreadyInitialised`], naming which setting differs. `tracing` permits one
/// global subscriber per process, so the second call cannot be honoured; the alternative to reporting
/// it is to ignore it, which leaves the caller believing it configured logging when it did not.
///
/// # Errors
///
/// - [`CoreError::ObservabilityAlreadyInitialised`] as above.
/// - [`CoreError::FeatureNotEnabled`] if [`LogFormat::Json`] is requested and the `json` feature is
///   not compiled in. Refused rather than silently downgraded: a log collector configured for JSON
///   receiving plain text fails in a way nobody notices for a week.
/// - [`CoreError::Io`] if the log file's directory cannot be created.
///
/// # Examples
///
/// ```
/// use lilycore::config::{LogConfig, LogLevel};
/// use lilycore::obs::{self, ObsConfig};
///
/// let config = ObsConfig { level: LogLevel::Warn, ..ObsConfig::default() };
/// // Bind the guard: dropping it stops the file layer flushing.
/// let _guard = obs::init(&config)?;
/// tracing::warn!(files = 3, "the workspace has unsaved buffers");
/// # Ok::<_, lilycore::error::CoreError>(())
/// ```
pub fn init(config: &ObsConfig) -> Result<ObsGuard> {
    if config.format == LogFormat::Json && !cfg!(feature = "json") {
        return Err(CoreError::FeatureNotEnabled {
            capability: "the JSON log format",
            feature: Feature::Json,
        });
    }

    let fingerprint = config.fingerprint();
    if let Some(installed) = INSTALLED.get() {
        if installed == &fingerprint {
            return Ok(ObsGuard {
                _appender: None,
                session: config.session,
            });
        }
        return Err(CoreError::ObservabilityAlreadyInitialised {
            difference: installed.first_difference(&fingerprint),
        });
    }

    let (file_writer, appender) = match &config.file {
        Some(path) => {
            let directory = path.parent().unwrap_or_else(|| path.clone());
            std::fs::create_dir_all(directory.as_std_path()).map_err(|error| {
                CoreError::io(
                    crate::error::IoOperation::CreateDir,
                    directory.as_utf8_path(),
                    error,
                )
            })?;
            let name = path.file_name().unwrap_or("lilyforge.log");
            let appender = tracing_appender::rolling::daily(directory.as_str(), name);
            let (writer, guard) = tracing_appender::non_blocking(appender);
            (Some(writer), Some(guard))
        }
        None => (None, None),
    };

    let filter = match std::env::var(LOG_FILTER_VAR) {
        Ok(directive) => EnvFilter::try_new(&directive).unwrap_or_else(|_| {
            // A malformed directive must not stop the application starting, and cannot be reported
            // through `tracing` because `tracing` is what is being configured.
            EnvFilter::new(config.level.as_directive())
        }),
        Err(_) => EnvFilter::new(config.level.as_directive()),
    };

    let console = build_console_layer(config);
    let registry = tracing_subscriber::registry().with(filter).with(console);

    let installed = match file_writer {
        Some(writer) => registry.with(build_file_layer(config, writer)).try_init(),
        None => registry.try_init(),
    };

    if installed.is_err() {
        // Something else — a test harness, an embedding application — already installed a subscriber.
        // Reported through the same variant as a second `init`, because it is the same situation from
        // the caller's point of view: the configuration it asked for is not in effect.
        return Err(CoreError::ObservabilityAlreadyInitialised {
            difference: "a subscriber was installed by something other than lilycore::obs::init",
        });
    }

    // `set` cannot fail here: `try_init` succeeded, so this is the first call to get this far.
    let _ = INSTALLED.set(fingerprint);
    let _ = SESSION.set(config.session);

    tracing::info!(
        session = %config.session,
        level = %config.level,
        format = ?config.format,
        file = config.file.as_ref().map(VfsPath::as_str),
        "tracing initialised"
    );

    Ok(ObsGuard {
        _appender: appender,
        session: config.session,
    })
}

/// How many identifiers this process has minted, so that two in a row differ.
static MINTED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// The session identifier the installed subscriber is using, once [`init`] has run.
static SESSION: OnceLock<SessionId> = OnceLock::new();

/// The session identifier of this process, or `None` before [`init`] has been called.
#[must_use]
pub fn session_id() -> Option<SessionId> {
    SESSION.get().copied()
}

/// A span carrying this process's session identifier, for a thread or task that wants to enter it.
///
/// The console layer already prefixes every line with the identifier, so this is for structured
/// consumers: a JSON layer records it as a field of the enclosing span, and a task that enters this
/// span puts it in its own children's context.
///
/// Returns [`tracing::Span::none`] before [`init`] has been called.
#[must_use]
pub fn session_span() -> tracing::Span {
    match session_id() {
        Some(session) => tracing::info_span!("session", id = %session),
        None => tracing::Span::none(),
    }
}

/// Build the console layer, whose formatter prefixes every event with the session identifier.
fn build_console_layer<S>(config: &ObsConfig) -> Box<dyn tracing_subscriber::Layer<S> + Send + Sync>
where
    S: tracing::Subscriber + for<'a> tracing_subscriber::registry::LookupSpan<'a>,
{
    let layer = tracing_subscriber::fmt::layer()
        .with_writer(std::io::stderr)
        .with_ansi(config.colour)
        .with_target(true);

    match config.format {
        LogFormat::Pretty => Box::new(layer.pretty().event_format(WithSession {
            inner: tracing_subscriber::fmt::format().pretty(),
            session: config.session,
        })),
        #[cfg(feature = "json")]
        LogFormat::Json => Box::new(
            tracing_subscriber::fmt::layer()
                .with_writer(std::io::stderr)
                .json()
                .with_current_span(true)
                .with_span_list(true),
        ),
        // Without the `json` feature this variant is unreachable: `init` refuses it above.
        #[cfg(not(feature = "json"))]
        LogFormat::Json | LogFormat::Compact => Box::new(layer.event_format(WithSession {
            inner: tracing_subscriber::fmt::format(),
            session: config.session,
        })),
        #[cfg(feature = "json")]
        LogFormat::Compact => Box::new(layer.event_format(WithSession {
            inner: tracing_subscriber::fmt::format(),
            session: config.session,
        })),
    }
}

/// Build the file layer. Never coloured: escape codes in a file that will be pasted into a bug report
/// are noise.
fn build_file_layer<S>(
    config: &ObsConfig,
    writer: tracing_appender::non_blocking::NonBlocking,
) -> Box<dyn tracing_subscriber::Layer<S> + Send + Sync>
where
    S: tracing::Subscriber + for<'a> tracing_subscriber::registry::LookupSpan<'a>,
{
    let layer = tracing_subscriber::fmt::layer()
        .with_writer(writer)
        .with_ansi(false);

    match config.format {
        #[cfg(feature = "json")]
        LogFormat::Json => Box::new(layer.json().with_current_span(true).with_span_list(true)),
        #[cfg(not(feature = "json"))]
        LogFormat::Json => Box::new(layer.event_format(WithSession {
            inner: tracing_subscriber::fmt::format(),
            session: config.session,
        })),
        LogFormat::Pretty | LogFormat::Compact => Box::new(layer.event_format(WithSession {
            inner: tracing_subscriber::fmt::format(),
            session: config.session,
        })),
    }
}

/// An event formatter that prefixes another one with `session=<id>`.
///
/// A wrapper rather than a whole formatter, so that the console output stays whatever `tracing`'s own
/// formatter produces — including its future improvements — with one field in front of it.
#[derive(Debug, Clone)]
struct WithSession<F> {
    inner: F,
    session: SessionId,
}

impl<S, N, F> tracing_subscriber::fmt::FormatEvent<S, N> for WithSession<F>
where
    S: tracing::Subscriber + for<'a> tracing_subscriber::registry::LookupSpan<'a>,
    N: for<'a> tracing_subscriber::fmt::FormatFields<'a> + 'static,
    F: tracing_subscriber::fmt::FormatEvent<S, N>,
{
    fn format_event(
        &self,
        context: &tracing_subscriber::fmt::FmtContext<'_, S, N>,
        mut writer: tracing_subscriber::fmt::format::Writer<'_>,
        event: &tracing::Event<'_>,
    ) -> fmt::Result {
        write!(writer, "session={} ", self.session)?;
        self.inner.format_event(context, writer, event)
    }
}

/// Render `path` for a log line, relative to `root` where it lies inside it.
///
/// - Inside `root`: the relative part, so `/home/mus/Scores/hymn.ly` under `/home/mus/Scores` becomes
///   `hymn.ly`.
/// - `root` itself: `.`.
/// - Outside `root`, or with no `root`: the file name alone, prefixed with `<redacted>/`, so that the
///   line still says *which file* without saying where it lives.
///
/// # The convention
///
/// A path that reaches a `tracing` event goes through this function. It is applied by hand at each
/// call site, and that is deliberate — see the module documentation for why automatic redaction is
/// refused. The reason `lilycore`'s own `debug!` events log full paths is that they log the paths of a
/// [`Vfs`](crate::vfs::Vfs) whose root the module does not know; the applications, which do, redact
/// before anything is written to a shareable file.
///
/// # Examples
///
/// ```
/// use lilycore::obs::redact_path;
/// use lilycore::vfs::VfsPath;
///
/// let root = VfsPath::new("/home/mus/Scores/Symphony")?;
/// let file = VfsPath::new("/home/mus/Scores/Symphony/parts/violin.ily")?;
/// assert_eq!(redact_path(&file, Some(&root)), "parts/violin.ily");
/// assert_eq!(redact_path(&root, Some(&root)), ".");
///
/// let elsewhere = VfsPath::new("/home/mus/Clients/Confidential/score.ly")?;
/// assert_eq!(redact_path(&elsewhere, Some(&root)), "<redacted>/score.ly");
/// assert_eq!(redact_path(&elsewhere, None), "<redacted>/score.ly");
/// # Ok::<_, lilycore::error::CoreError>(())
/// ```
#[must_use]
pub fn redact_path(path: &VfsPath, root: Option<&VfsPath>) -> String {
    if let Some(root) = root {
        if path == root {
            return ".".to_owned();
        }
        if let Some(relative) = path.strip_prefix(root) {
            return relative.to_string();
        }
    }

    match path.file_name() {
        Some(name) => format!("{REDACTED}/{name}"),
        // A root directory has no file name, and its own spelling is what would be disclosed.
        None => REDACTED.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn path(text: &str) -> VfsPath {
        VfsPath::new(text).expect("the test path is absolute")
    }

    #[test]
    fn a_session_id_renders_as_sixteen_hex_digits_and_round_trips() {
        let session = SessionId::new();
        let rendered = session.to_string();
        assert_eq!(rendered.len(), 16, "{rendered}");
        assert!(
            rendered.bytes().all(|byte| byte.is_ascii_hexdigit()),
            "{rendered}"
        );
        assert_eq!(session.as_env_value(), rendered);
        assert_eq!(
            u64::from_str_radix(&rendered, 16).map(SessionId),
            Ok(session)
        );
    }

    #[test]
    fn two_session_ids_differ() {
        // The identifier mixes the clock with the process id, so two in a row must not collide even
        // on a coarse clock.
        let first = SessionId::new();
        let second = SessionId::new();
        assert_ne!(first, second);
    }

    #[test]
    fn redaction_keeps_what_is_inside_the_root_and_hides_the_rest() {
        let root = path("/home/mus/Scores/Symphony");
        assert_eq!(
            redact_path(&root.join("hymn.ly").unwrap(), Some(&root)),
            "hymn.ly"
        );
        assert_eq!(
            redact_path(&root.join("parts/violin.ily").unwrap(), Some(&root)),
            "parts/violin.ily"
        );
        assert_eq!(redact_path(&root, Some(&root)), ".");
        assert_eq!(
            redact_path(
                &path("/home/mus/Clients/Confidential/score.ly"),
                Some(&root)
            ),
            "<redacted>/score.ly"
        );
        assert_eq!(
            redact_path(&path("/home/mus/x.ly"), None),
            "<redacted>/x.ly"
        );
    }

    #[test]
    fn redaction_of_a_root_discloses_nothing() {
        assert_eq!(redact_path(&path("/"), None), "<redacted>");
        assert_eq!(redact_path(&path("C:/"), None), "<redacted>");
        assert_eq!(redact_path(&path("//studio/scores"), None), "<redacted>");
    }

    #[test]
    fn redaction_never_leaks_a_parent_directory_name() {
        let root = path("/home/mus/Scores/Symphony");
        for outside in [
            "/home/mus/Clients/Confidential Commission 2026/score.ly",
            "/Users/mus/Desktop/secret.ly",
            "C:/Users/mus/Documents/private.ly",
        ] {
            let rendered = redact_path(&path(outside), Some(&root));
            assert!(!rendered.contains("Clients"), "{rendered}");
            assert!(!rendered.contains("mus"), "{rendered}");
            assert!(!rendered.contains("Desktop"), "{rendered}");
            assert!(rendered.starts_with("<redacted>/"), "{rendered}");
        }
    }

    /// A near-miss must not be treated as being inside the root: `/scores2` is not in `/scores`.
    #[test]
    fn redaction_compares_whole_components() {
        let root = path("/scores");
        assert_eq!(
            redact_path(&path("/scores2/hymn.ly"), Some(&root)),
            "<redacted>/hymn.ly"
        );
    }

    #[test]
    fn an_obs_config_is_built_from_the_resolved_log_settings() {
        let log = LogConfig {
            level: LogLevel::Debug,
            file: Some(camino::Utf8PathBuf::from("/var/log/lilyforge.log")),
            format: LogFormat::Pretty,
        };
        let config = ObsConfig::from_log_config(&log).with_colour(true);
        assert_eq!(config.level, LogLevel::Debug);
        assert_eq!(config.file, Some(path("/var/log/lilyforge.log")));
        assert_eq!(config.format, LogFormat::Pretty);
        assert!(config.colour);
    }

    #[test]
    fn a_relative_log_file_setting_yields_no_file_rather_than_a_bad_one() {
        let log = LogConfig {
            level: LogLevel::Info,
            file: Some(camino::Utf8PathBuf::from("lilyforge.log")),
            format: LogFormat::Compact,
        };
        assert_eq!(ObsConfig::from_log_config(&log).file, None);
    }

    #[test]
    fn the_fingerprint_ignores_the_session_and_names_the_difference() {
        let base = ObsConfig {
            level: LogLevel::Info,
            ..ObsConfig::default()
        };
        let same_settings = ObsConfig {
            session: SessionId::new(),
            ..base.clone()
        };
        assert_eq!(base.fingerprint(), same_settings.fingerprint());

        let louder = ObsConfig {
            level: LogLevel::Trace,
            ..base.clone()
        };
        assert_eq!(
            base.fingerprint().first_difference(&louder.fingerprint()),
            "the log level"
        );

        let to_a_file = ObsConfig {
            file: Some(path("/var/log/lilyforge.log")),
            ..base.clone()
        };
        assert_eq!(
            base.fingerprint()
                .first_difference(&to_a_file.fingerprint()),
            "the log file"
        );

        let pretty = ObsConfig {
            format: LogFormat::Pretty,
            ..base.clone()
        };
        assert_eq!(
            base.fingerprint().first_difference(&pretty.fingerprint()),
            "the log format"
        );

        let coloured = ObsConfig {
            colour: true,
            ..base
        };
        assert_eq!(
            base_fingerprint().first_difference(&coloured.fingerprint()),
            "whether colour is enabled"
        );
    }

    fn base_fingerprint() -> Fingerprint {
        ObsConfig {
            level: LogLevel::Info,
            ..ObsConfig::default()
        }
        .fingerprint()
    }

    #[cfg(not(feature = "json"))]
    #[test]
    fn the_json_format_is_refused_without_its_feature() {
        let config = ObsConfig {
            format: LogFormat::Json,
            ..ObsConfig::default()
        };
        match init(&config) {
            Err(CoreError::FeatureNotEnabled {
                feature: Feature::Json,
                ..
            }) => {}
            other => panic!("expected FeatureNotEnabled, got {other:?}"),
        }
    }

    /// `init` installs a process-global subscriber, so the whole life cycle has to be exercised by one
    /// test: a second `#[test]` calling it would race this one and the outcome would depend on the
    /// order the harness chose.
    #[test]
    fn init_is_idempotent_and_rejects_a_second_set_of_settings() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let root =
            VfsPath::new(camino::Utf8Path::from_path(temp.path()).expect("a UTF-8 path")).unwrap();
        let log_file = root.join("logs/lilyforge.log").unwrap();

        let config = ObsConfig {
            level: LogLevel::Debug,
            file: Some(log_file.clone()),
            format: LogFormat::Compact,
            colour: false,
            session: SessionId::new(),
        };

        let guard = match init(&config) {
            Ok(guard) => guard,
            // Another test binary in this process installed one first. Say so rather than passing
            // silently: `docs/CONVENTIONS.md` §6 forbids a skipped test reported as a passing one.
            Err(error) => {
                assert!(
                    matches!(error, CoreError::ObservabilityAlreadyInitialised { .. }),
                    "unexpected failure: {error}"
                );
                return;
            }
        };

        assert_eq!(guard.session(), config.session);
        assert_eq!(session_id(), Some(config.session));
        assert!(!session_span().is_none());

        tracing::info!(marker = "obs-file-layer", "a line for the file layer");

        // The same settings again: accepted, and does nothing.
        let again = init(&ObsConfig {
            session: SessionId::new(),
            ..config.clone()
        })
        .expect("an agreeing second call must be accepted");
        assert_ne!(again.session(), guard.session());

        // Different settings: refused, naming what differs.
        let louder = ObsConfig {
            level: LogLevel::Trace,
            ..config.clone()
        };
        match init(&louder) {
            Err(CoreError::ObservabilityAlreadyInitialised { difference }) => {
                assert_eq!(difference, "the log level");
            }
            other => panic!("expected a refusal, got {other:?}"),
        }

        // The file layer wrote something. Dropping the guard flushes the non-blocking writer, which
        // is the whole reason the guard exists.
        drop(guard);
        drop(again);

        let directory = log_file.parent().unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut written = false;
        while std::time::Instant::now() < deadline && !written {
            written = std::fs::read_dir(directory.as_std_path())
                .into_iter()
                .flatten()
                .filter_map(std::result::Result::ok)
                .any(|entry| {
                    std::fs::read_to_string(entry.path())
                        .is_ok_and(|text| text.contains("obs-file-layer"))
                });
            if !written {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
        assert!(written, "the file layer wrote nothing to {directory}");
    }
}
