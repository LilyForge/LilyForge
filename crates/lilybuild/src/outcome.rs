// SPDX-License-Identifier: MIT OR Apache-2.0

//! What a build produced: [`BuildOutcome`], [`BuildStatus`], [`Invocation`], [`RawLog`].
//!
//! Per EH-4 (`docs/CONVENTIONS.md` §3): a failing LilyPond invocation is not an error, it is data.
//! Every build that actually ran — clean, warned, failed, timed out, or cancelled — ends here.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::time::Duration;

use lilycore::diagnostic::{CodeProducer, Diagnostic, DiagnosticCode, DiagnosticSource, Severity};
use lilycore::id::FileId;
use lilycore::obs::redact_path;
use lilycore::span::{Span, TextSize};
use lilycore::vfs::VfsPath;
use lilytool::LilyPondVersion;

use crate::artifact::Artifact;
pub use crate::parse::BuildMeta;
use crate::process::LogLine;
use crate::progress::BuildPhase;

/// The default number of lines [`RawLog`] keeps at each end before eliding the middle. Half go to
/// the head, half to the tail, so a hung build's setup and its most recent activity are both kept.
pub const DEFAULT_LOG_CAPACITY: usize = 4000;

/// `LB0001` — LilyPond rejected the command line LilyForge constructed (exit `2`).
///
/// This is always a LilyForge defect: every option is validated against the toolchain's own
/// capabilities before anything is spawned, so a command line reaching LilyPond and being refused
/// means the validation itself was wrong. Loud on purpose.
pub const COMMAND_LINE_REJECTED: DiagnosticCode = DiagnosticCode::new(CodeProducer::LilyBuild, 1);

/// How a build ended.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(tag = "status", rename_all = "kebab-case"))]
pub enum BuildStatus {
    /// Exit `0`, no diagnostics at all.
    Succeeded,
    /// Exit `0`, but with diagnostics. **Still a success**: EH-4 makes a warning-only build a
    /// normal outcome, not a defect. `docs/CLI.md` exits `0` for this, deliberately.
    SucceededWithWarnings,
    /// A non-zero exit, or one or more `Severity::Error` diagnostics.
    Failed,
    /// The build exceeded its timeout and was killed. Carries whatever was parsed from the partial
    /// log — discarding it would throw away the most useful evidence about why the build did not
    /// finish.
    TimedOut,
    /// The build was cancelled through its `CancellationToken` and the child was killed.
    Cancelled,
    /// The build did not run at all.
    NotRun {
        /// Why not: no suitable toolchain, an unwritable output directory before the child was
        /// even considered, and similar.
        reason: String,
    },
}

impl BuildStatus {
    /// Derive a status from an exit code and the diagnostics parsed from the build's output.
    ///
    /// **The exit code alone does not tell you whether the build was clean.** Exit `0` with
    /// diagnostics is [`BuildStatus::SucceededWithWarnings`], never plain
    /// [`BuildStatus::Succeeded`]. Exit `2` means LilyPond rejected LilyForge's own command line —
    /// which validation should have prevented — so a [`COMMAND_LINE_REJECTED`] diagnostic is pushed
    /// onto `diagnostics` to make the LilyForge defect loud.
    pub fn derive(
        exit_code: Option<i32>,
        diagnostics: &mut Vec<Diagnostic>,
        entry: FileId,
    ) -> Self {
        match exit_code {
            Some(0) => {
                if diagnostics.is_empty() {
                    Self::Succeeded
                } else {
                    Self::SucceededWithWarnings
                }
            }
            Some(2) => {
                diagnostics.push(Diagnostic {
                    severity: Severity::Error,
                    code: COMMAND_LINE_REJECTED,
                    message: "LilyPond rejected the command line LilyForge constructed for it; \
                              this is a LilyForge defect, not a problem with the score"
                        .to_owned(),
                    primary: Span::empty(entry, TextSize::ZERO),
                    related: Vec::new(),
                    source: DiagnosticSource::LilyBuild {
                        lilypond_version: String::new(),
                    },
                    fixes: Vec::new(),
                    tags: Vec::new(),
                });
                Self::Failed
            }
            Some(_) | None => Self::Failed,
        }
    }
}

/// The invocation that produced a [`BuildOutcome`], complete enough to reproduce it by hand.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Invocation {
    /// The LilyPond binary that was run.
    pub binary: VfsPath,
    /// Its version.
    pub binary_version: LilyPondVersion,
    /// The argument vector, `lilypond` itself excluded.
    pub argv: Vec<String>,
    /// The working directory it ran in.
    pub cwd: VfsPath,
    /// The environment variables LilyForge set on the child.
    pub env: Vec<(String, String)>,
    /// The locale chosen for `LC_ALL`/`LANG`.
    pub locale: String,
    /// Whether that locale was confirmed present, or chosen unconfirmed.
    pub locale_confirmed: bool,
}

impl Invocation {
    /// A copy-pasteable rendering for a bug report, with every absolute path redacted against
    /// `root`. **Never executed** — see [`crate::cmdline::CommandLine::display`], which this
    /// wraps.
    #[must_use]
    pub fn display(&self, root: Option<&VfsPath>) -> String {
        let mut rendered = format!("cd {} && lilypond", redact_path(&self.cwd, root));
        for arg in &self.argv {
            rendered.push(' ');
            match VfsPath::new(arg) {
                Ok(path) => rendered.push_str(&redact_path(&path, root)),
                Err(_) => rendered.push_str(arg),
            }
        }
        rendered
    }
}

/// A build's output, bounded and with its elisions marked.
///
/// An unbounded log is a memory leak with a long fuse: a runaway `\repeat unfold` can emit
/// warnings for as long as it is allowed to run. [`RawLog`] keeps the first half of its capacity
/// and the last half, because both ends matter to a reader — the setup that led to a hang, and the
/// most recent activity before it.
#[derive(Debug, Clone)]
pub struct RawLog {
    capacity: usize,
    head: Vec<LogLine>,
    tail: VecDeque<LogLine>,
    elided: usize,
}

impl RawLog {
    /// A log that keeps at most `capacity` lines in total.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(2),
            head: Vec::new(),
            tail: VecDeque::new(),
            elided: 0,
        }
    }

    /// Append one line, eliding from the middle once `capacity` is exceeded.
    pub fn push(&mut self, line: LogLine) {
        let head_capacity = self.capacity / 2;
        if self.head.len() < head_capacity {
            self.head.push(line);
            return;
        }
        self.tail.push_back(line);
        let tail_capacity = self.capacity - self.head.len();
        while self.tail.len() > tail_capacity {
            self.tail.pop_front();
            self.elided += 1;
        }
    }

    /// How many lines were dropped from the middle.
    #[must_use]
    pub const fn elided(&self) -> usize {
        self.elided
    }

    /// The kept lines, head first, in the order they arrived. Does **not** include the elision
    /// marker; see [`RawLog::render`] for text that does.
    pub fn lines(&self) -> impl Iterator<Item = &LogLine> {
        self.head.iter().chain(self.tail.iter())
    }

    /// Render the whole log as text, with an elision marker where lines were dropped.
    #[must_use]
    pub fn render(&self) -> String {
        let mut rendered = String::new();
        for line in &self.head {
            rendered.push_str(&line.text);
            rendered.push('\n');
        }
        if self.elided > 0 {
            let _ = writeln!(rendered, "… {} lines elided …", self.elided);
        }
        for line in &self.tail {
            rendered.push_str(&line.text);
            rendered.push('\n');
        }
        rendered
    }
}

impl Default for RawLog {
    fn default() -> Self {
        Self::new(DEFAULT_LOG_CAPACITY)
    }
}

/// Serialises as the flat, ordered line list plus the elision count — not the internal head/tail
/// split, which is an implementation detail of how elision is achieved rather than part of the
/// JSON contract `docs/CLI.md` documents.
#[cfg(feature = "serde")]
impl serde::Serialize for RawLog {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct as _;
        let lines: Vec<&LogLine> = self.lines().collect();
        let mut state = serializer.serialize_struct("RawLog", 2)?;
        state.serialize_field("lines", &lines)?;
        state.serialize_field("elided", &self.elided)?;
        state.end()
    }
}

/// A build's complete result.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub struct BuildOutcome {
    /// How it ended.
    pub status: BuildStatus,
    /// The child's exit code, or `None` if it was killed by a signal or never ran.
    pub exit_code: Option<i32>,
    /// Every diagnostic parsed from its output, sorted (`lilycore::diagnostic::sort`) by the
    /// caller if display order is wanted — this crate returns them in the order they were parsed.
    pub diagnostics: Vec<Diagnostic>,
    /// The path behind every `FileId` a diagnostic in this outcome can name — every file in the
    /// compilation unit, plus any external file a diagnostic happened to name.
    ///
    /// A `FileId` means nothing outside the `Vfs` that issued it (its own documented invariant),
    /// and this build's `Vfs` does not otherwise leave this crate — so without this map, a
    /// diagnostic's location would be unrecoverable by any caller. Skipped from the outcome's own
    /// `--json` shape: a raw `FileId` is an internal index, not part of the CLI's contract, and
    /// `apps/lilyforge-cli` resolves through this map to build its own path-and-position DTO.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub files: std::collections::BTreeMap<FileId, VfsPath>,
    /// Every artifact confirmed to exist and to belong to this build.
    pub artifacts: Vec<Artifact>,
    /// Metadata parsed from the output that is not itself a diagnostic.
    pub meta: BuildMeta,
    /// Each recognised phase and how long the build had been running when it started.
    pub phases: Vec<(BuildPhase, Duration)>,
    /// The invocation that produced this outcome.
    pub invocation: Invocation,
    /// The bounded raw log.
    pub log: RawLog,
}
