// SPDX-License-Identifier: MIT OR Apache-2.0

//! What a particular LilyPond can do, established by asking it.
//!
//! # Probed, never tabulated
//!
//! There is **no version-number lookup table in this module and there must never be one.** Not
//! `if version >= 2.26 { supports_cairo = true }`, not a `match` on a minor number, nothing. Every
//! answer here comes from the output of the binary that will actually be run.
//!
//! That is not fastidiousness. The ecosystem is expected to meet LilyPond releases that postdate
//! any given LilyForge release, distribution builds with options compiled out, and the user's own
//! build from source. A table is a claim about a program we have not seen; a probe is a
//! measurement of the one in front of us. The two differ exactly when it matters.
//!
//! The observable consequence, which `tests/capability.rs` asserts: feeding this module captured
//! `-dhelp` output from 2.24 and from 2.26 produces two different [`Capabilities`], and no code
//! path involved in producing them compares a version to anything.
//!
//! # The two sources
//!
//! | Question | Source | Localised? |
//! |---|---|---|
//! | Which `-d` options exist, and their defaults | `lilypond -dhelp` | Names and defaults: no. Descriptions: not in 2.24 or 2.26 |
//! | Which backends exist | the `backend` option's description in `-dhelp` | as above |
//! | Which `--formats` values exist | `lilypond --help` | Descriptions: **yes**. Option *names*: no |
//!
//! Both are parsed for the parts that are not localised — option names, Scheme symbol literals and
//! long-option spellings — and never for prose. `crate::exec` additionally forces `LC_ALL=C` on
//! every probe, so the fallback path is deterministic too.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::cache::BinaryFingerprint;

/// The `-d` options LilyForge itself depends on.
///
/// **This is not a version table.** It is the list of options *this codebase* uses, declared in one
/// place so that a LilyPond lacking one is reported as a missing capability with a name, rather
/// than as an obscure failure at the point of use three phases later. Whether each is present is
/// always answered by [`Capabilities::supports_option`], which reads probed data.
///
/// Each entry is here because a named consumer needs it: `point-and-click` and `crop`, `preview`
/// and `clip-systems` for `lilybuild`'s preview builds; `debug-skylines` for `grobtrace`'s
/// collision analysis; `job-count` and `separate-log-files` for `lilybuild`'s scheduler;
/// `include-settings` for `groblens`'s probe injection; `embed-source-code` for `lilybuild`.
pub const REQUIRED_OPTIONS: &[&str] = &[
    "clip-systems",
    "crop",
    "debug-skylines",
    "embed-source-code",
    "include-settings",
    "job-count",
    "point-and-click",
    "preview",
    "separate-log-files",
];

/// The line `lilypond -dhelp` opens its listing with.
///
/// Matched only to find where the listing starts, and matched loosely — on `ly:set-option` alone —
/// because the surrounding words are prose. An output without it is reported as
/// [`ProbeProblem::NoOptionHelp`](crate::error::ProbeProblem::NoOptionHelp) rather than parsed
/// hopefully.
const OPTION_HELP_MARKER: &str = "ly:set-option";

/// An output backend.
///
/// The three LilyPond has had are named; anything else a future release adds arrives as
/// [`Backend::Other`] rather than being dropped, so that `toolchain info` can report a backend this
/// crate has never heard of.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum Backend {
    /// PostScript, the historical default and still the default in 2.24 and 2.26.
    Ps,
    /// SVG. [ADR-0007][adr] makes this the inspection substrate for the whole ecosystem: it is the
    /// only backend whose output can be indexed and correlated back to grobs.
    ///
    /// [adr]: https://github.com/LilyForge/LilyForge/blob/main/docs/adr/0007-svg-primary-backend.md
    Svg,
    /// Cairo. Present from 2.25; absent in 2.24.
    Cairo,
    /// A backend this crate does not know about.
    Other(String),
}

impl Backend {
    /// The backend's name as LilyPond spells it.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Ps => "ps",
            Self::Svg => "svg",
            Self::Cairo => "cairo",
            Self::Other(name) => name,
        }
    }

    /// The backend a name denotes.
    ///
    /// Never fails: an unrecognised name becomes [`Backend::Other`], because the alternative is
    /// discarding a capability the installed LilyPond really has.
    #[must_use]
    pub fn parse(name: &str) -> Self {
        match name {
            "ps" => Self::Ps,
            "svg" => Self::Svg,
            "cairo" => Self::Cairo,
            other => Self::Other(other.to_owned()),
        }
    }
}

impl std::fmt::Display for Backend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// One `-d` option and the default it was probed with.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct OptionInfo {
    /// The option's name, as `-d<name>` accepts it.
    pub name: String,
    /// Its default, as the **Scheme datum LilyPond printed**, or `None` if the listing gave none.
    ///
    /// Verbatim, which means `#f` rather than `false`, `'()` rather than an empty list, and
    /// `"midi"` **with** its quotation marks. Interpreting it is the caller's, because only the
    /// caller knows what type the option is; discarding the syntax here would make `""` and `#f`
    /// indistinguishable.
    pub default: Option<String>,
}

/// Everything one LilyPond installation was observed to support.
///
/// Carries its own provenance: the [`BinaryFingerprint`] of the binary it was probed from and when
/// the probe ran, so that a cached instance can be checked against the binary on disk rather than
/// trusted. See [`crate::cache`].
///
/// # Examples
///
/// ```
/// # use lilytool::Capabilities;
/// // The listing `lilypond -dhelp` prints, abbreviated to three entries.
/// let capabilities = Capabilities::from_option_help(
///     "Options supported by `ly:set-option':\n\
///      \n\
///      \x20 backend ('ps)               Select backend.  Possible values are 'ps',\n\
///      \x20                             'cairo', and 'svg'.\n\
///      \x20 point-and-click (#t)        Add point & click links to PDF and SVG output.\n\
///      \x20 include-settings ('())      If string FOO is given as an argument, include\n\
///      \x20                             file `FOO' (using LilyPond syntax).\n",
/// )
/// .expect("the listing is well formed");
///
/// assert!(capabilities.supports_option("point-and-click"));
/// assert_eq!(capabilities.option_default("point-and-click"), Some("#t"));
/// // A nested Scheme datum survives intact.
/// assert_eq!(capabilities.option_default("include-settings"), Some("'()"));
/// // Backends come from the `backend` option's own description, not from a table.
/// assert!(capabilities.supports_backend(&lilytool::Backend::Svg));
/// assert_eq!(capabilities.backends().len(), 3);
/// ```
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Capabilities {
    /// Sorted by name, so that lookup is a binary search and the serialised form is stable.
    options: Vec<OptionInfo>,
    backends: Vec<Backend>,
    formats: Vec<String>,
    /// Milliseconds since the Unix epoch. Stored as an integer rather than as a `SystemTime`
    /// because this type is serialised into the CLI's `--json` output as well as into the cache,
    /// and `SystemTime`'s `serde` representation is a two-field struct that no consumer wants to
    /// read.
    probed_at_unix_ms: u64,
    /// `None` on a [`Capabilities`] parsed from captured output rather than probed from a binary,
    /// which is what the tests and the benchmark do.
    fingerprint: Option<BinaryFingerprint>,
}

impl Capabilities {
    /// Parse the listing `lilypond -dhelp` prints.
    ///
    /// The result has no fingerprint and a probe timestamp of now; [`Capabilities::probed_from`]
    /// attaches the provenance when the listing really did come from a binary.
    ///
    /// # Errors
    ///
    /// [`ToolError::Probe`](crate::error::ToolError::Probe) — via
    /// [`ParseFailure`] — if the listing marker is absent or the listing contains no options at
    /// all. A listing that is merely *shorter* than expected is not an error: a distribution may
    /// genuinely compile options out, and reporting that faithfully is the point of the crate.
    pub fn from_option_help(dhelp: &str) -> Result<Self, ParseFailure> {
        Self::from_probe_output(dhelp, None)
    }

    /// Parse `-dhelp` together with the `--help` output that carries the format list.
    ///
    /// # Errors
    ///
    /// As [`Capabilities::from_option_help`]. A `--help` output that yields no formats is recorded
    /// as an empty format list rather than refused, for the same reason.
    pub fn from_probe_output(dhelp: &str, help: Option<&str>) -> Result<Self, ParseFailure> {
        if !dhelp.contains(OPTION_HELP_MARKER) {
            return Err(ParseFailure::NoOptionHelp);
        }

        let raw = parse_option_help(dhelp);
        if raw.is_empty() {
            return Err(ParseFailure::NoOptionHelp);
        }

        let backends = raw
            .iter()
            .find(|option| option.name == "backend")
            .map(|option| scheme_symbols_in(&option.description))
            .unwrap_or_default()
            .into_iter()
            .map(|name| Backend::parse(&name))
            .collect();

        let formats = help.map(parse_formats).unwrap_or_default();

        let mut options: Vec<OptionInfo> = raw
            .into_iter()
            .map(|option| OptionInfo {
                name: option.name,
                default: option.default,
            })
            .collect();
        options.sort();
        options.dedup_by(|a, b| a.name == b.name);

        Ok(Self {
            options,
            backends,
            formats,
            probed_at_unix_ms: now_unix_ms(),
            fingerprint: None,
        })
    }

    /// The same capabilities, recorded as having been probed from a particular binary.
    #[must_use]
    pub fn probed_from(mut self, fingerprint: BinaryFingerprint) -> Self {
        self.fingerprint = Some(fingerprint);
        self
    }

    /// Whether `name` is an option this LilyPond accepts.
    #[must_use]
    pub fn supports_option(&self, name: &str) -> bool {
        self.index_of(name).is_some()
    }

    /// The default of `name`, as the Scheme datum LilyPond printed. See [`OptionInfo::default`].
    #[must_use]
    pub fn option_default(&self, name: &str) -> Option<&str> {
        let index = self.index_of(name)?;
        self.options.get(index)?.default.as_deref()
    }

    /// Whether `backend` is one this LilyPond can render with.
    #[must_use]
    pub fn supports_backend(&self, backend: &Backend) -> bool {
        self.backends.contains(backend)
    }

    /// Every backend, in the order the listing named them.
    #[must_use]
    pub fn backends(&self) -> &[Backend] {
        &self.backends
    }

    /// Every value `--formats` accepts, in the order `--help` listed them.
    #[must_use]
    pub fn formats(&self) -> &[String] {
        &self.formats
    }

    /// Every option, sorted by name.
    #[must_use]
    pub fn options(&self) -> &[OptionInfo] {
        &self.options
    }

    /// Which of [`REQUIRED_OPTIONS`] this installation lacks, sorted.
    ///
    /// Empty on every LilyPond 2.24 and 2.26 tested. A non-empty result is a real finding: the
    /// phases that consume those options will not work, and saying so here is better than
    /// discovering it during a build.
    #[must_use]
    pub fn missing_required_options(&self) -> Vec<&'static str> {
        REQUIRED_OPTIONS
            .iter()
            .filter(|name| !self.supports_option(name))
            .copied()
            .collect()
    }

    /// When the probe ran, in milliseconds since the Unix epoch.
    #[must_use]
    pub const fn probed_at_unix_ms(&self) -> u64 {
        self.probed_at_unix_ms
    }

    /// When the probe ran.
    ///
    /// `None` if the recorded instant is not representable as a [`SystemTime`] on this platform,
    /// which in practice means a cache file whose timestamp was corrupted.
    #[must_use]
    pub fn probed_at(&self) -> Option<SystemTime> {
        UNIX_EPOCH.checked_add(Duration::from_millis(self.probed_at_unix_ms))
    }

    /// How long ago the probe ran, or `None` if the recorded instant is in the future — which a
    /// clock adjustment makes possible and which is not this crate's business to correct.
    #[must_use]
    pub fn age(&self) -> Option<Duration> {
        SystemTime::now().duration_since(self.probed_at()?).ok()
    }

    /// The binary this was probed from, if it was probed from one.
    #[must_use]
    pub const fn fingerprint(&self) -> Option<&BinaryFingerprint> {
        self.fingerprint.as_ref()
    }

    fn index_of(&self, name: &str) -> Option<usize> {
        self.options
            .binary_search_by(|option| option.name.as_str().cmp(name))
            .ok()
    }
}

/// Why a `-dhelp` listing could not be read.
///
/// A separate, tiny enum rather than a [`ToolError`](crate::error::ToolError) variant, because
/// parsing does not know which binary produced the text; the caller that does attaches the path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseFailure {
    /// The listing marker was absent, or the listing had no entries.
    NoOptionHelp,
}

impl std::fmt::Display for ParseFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the `ly:set-option' help block is absent or empty")
    }
}

impl std::error::Error for ParseFailure {}

/// One entry as `-dhelp` presents it, description included.
///
/// The description is deliberately **not** carried into [`OptionInfo`]: names and defaults are
/// parsed and descriptions ignored, for a sound reason: a description is prose, it is the part a
/// future release is most likely to translate, and exposing it would invite somebody downstream to
/// match on it. It is kept here only long enough to read the backend list out of the one entry that
/// carries it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RawOption {
    name: String,
    default: Option<String>,
    description: String,
}

/// Parse the body of a `-dhelp` listing.
///
/// The shape, verified against 2.24.4 and 2.26.0 (`crates/lilytool/tests/data/`):
///
/// ```text
/// Options supported by `ly:set-option':
///
///   anti-alias-factor (1)       Render at higher resolution (using given
///                               positive integer factor <= 8) and scale down
///   compile-scheme-code (#f)
///                               Use the Guile byte-compiler to run Scheme code,
///   datadir ("/opt/homebrew/…")
///                               LilyPond prefix for data files (read-only).
///   include-settings ('())      If string FOO is given as an argument, …
/// ```
///
/// An entry begins at exactly two spaces of indentation; a description continues at thirty. The
/// default may run onto its own line, may contain a quoted string with arbitrary contents, and may
/// contain nested parentheses — `include-settings` really does default to `'()`. So the default is
/// read by a balanced-parenthesis scan that treats a string as opaque, never by looking for the
/// first `)`.
fn parse_option_help(text: &str) -> Vec<RawOption> {
    let mut options: Vec<RawOption> = Vec::new();
    let mut lines = text.lines().peekable();

    while let Some(line) = lines.next() {
        let Some((name, after_name)) = entry_start(line) else {
            continue;
        };

        // The default may not close on this line. Keep pulling lines until the parentheses
        // balance, or until a line that starts another entry — which means this one was malformed
        // and we should not swallow its successor.
        let mut buffer = after_name.to_owned();
        let (default, mut rest) = loop {
            match balanced_parenthesised(&buffer) {
                Some((default, rest)) => break (Some(default), rest.to_owned()),
                None => match lines.peek() {
                    Some(next) if entry_start(next).is_none() => {
                        let next = lines.next().unwrap_or_default();
                        buffer.push(' ');
                        buffer.push_str(next.trim());
                    }
                    _ => break (None, String::new()),
                },
            }
        };

        // Whatever followed the default on its line, plus every continuation line, is the
        // description. A continuation is indented past an entry's two spaces and does not itself
        // start an entry.
        while let Some(next) = lines.peek() {
            if next.trim().is_empty() || entry_start(next).is_some() || !next.starts_with("   ") {
                break;
            }
            let next = lines.next().unwrap_or_default();
            if !rest.is_empty() {
                rest.push(' ');
            }
            rest.push_str(next.trim());
        }

        options.push(RawOption {
            name,
            default,
            description: rest.trim().to_owned(),
        });
    }

    options
}

/// If `line` starts an option entry, its name and the text after the name.
///
/// An entry is two spaces, a lower-case identifier, a space, and an opening parenthesis. The
/// indentation is part of the pattern on purpose: a description that happens to begin with a word
/// and a bracket is indented thirty spaces and cannot be mistaken for an entry.
fn entry_start(line: &str) -> Option<(String, &str)> {
    let rest = line.strip_prefix("  ")?;
    if rest.starts_with(' ') {
        return None;
    }

    let name_len = rest
        .find(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'))
        .unwrap_or(rest.len());
    let (name, after) = rest.split_at(name_len);
    if name.is_empty() || !name.starts_with(|c: char| c.is_ascii_lowercase()) {
        return None;
    }

    let after = after.strip_prefix(' ')?;
    if !after.starts_with('(') {
        return None;
    }
    Some((name.to_owned(), after))
}

/// Split `text`, which must start with `(`, into the contents of that parenthesis and the rest.
///
/// Returns `None` if the parentheses do not balance within `text`. Quoted strings are opaque, so a
/// `)` inside `"…"` does not close anything, and a `\"` inside a string does not end it — which
/// matters because `datadir`'s default is a path in quotes and `pixmap-format`'s is a bare word in
/// them.
fn balanced_parenthesised(text: &str) -> Option<(String, &str)> {
    let mut chars = text.char_indices();
    if chars.next()?.1 != '(' {
        return None;
    }

    let mut depth = 1_usize;
    let mut in_string = false;
    let mut escaped = false;

    for (index, character) in chars {
        if in_string {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                in_string = false;
            }
            continue;
        }

        match character {
            '"' => in_string = true,
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    let inner = text.get(1..index)?.to_owned();
                    let rest = text.get(index + 1..)?;
                    return Some((inner, rest));
                }
            }
            _ => {}
        }
    }

    None
}

/// Every Scheme symbol literal in `text`, in order, without duplicates.
///
/// A symbol literal is an apostrophe that is **not** preceded by an alphanumeric character,
/// followed by an identifier. The lookbehind is what keeps `don't` and `LilyPond's` out of the
/// result, and it is a property of Scheme's own syntax rather than of English, so it holds
/// whatever language the surrounding prose is in.
///
/// This is how the backend list is obtained: `backend`'s description is the only place either
/// LilyPond release states which backends it has.
fn scheme_symbols_in(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut found: Vec<String> = Vec::new();

    for (index, character) in text.char_indices() {
        if character != '\'' {
            continue;
        }
        let preceded_by_word = index
            .checked_sub(1)
            .and_then(|before| bytes.get(before))
            .is_some_and(u8::is_ascii_alphanumeric);
        if preceded_by_word {
            continue;
        }

        let Some(rest) = text.get(index + 1..) else {
            continue;
        };
        let len = rest
            .find(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'))
            .unwrap_or(rest.len());
        let Some(symbol) = rest.get(..len) else {
            continue;
        };
        if symbol.is_empty() || found.iter().any(|seen| seen == symbol) {
            continue;
        }
        found.push(symbol.to_owned());
    }

    found
}

/// How many lines after the `--formats` entry to keep looking for format flags.
///
/// A bound rather than a trust: if the shape of `--help` ever changes so much that the terminator
/// is never reached, this stops the scan swallowing the whole option list.
const FORMAT_SCAN_LIMIT: usize = 16;

/// Every value `--formats` accepts, read out of `lilypond --help`.
///
/// LilyPond documents them as an aside: the `-f, --formats=` entry ends with "Also as separate
/// options:" and the flags follow, one per line, each taking no argument. The scan therefore starts
/// at that entry and stops at the first option that *does* take an argument, which in 2.24 and 2.26
/// is `-O, --pspdfopt=KEY`. On both, that yields `pdf`, `svg`, `png`, `ps`, `eps`.
///
/// Only option *spellings* are read, never the descriptions beside them, so the result does not
/// depend on the locale — verified against an Italian `--help`, where the descriptions are
/// translated and `--pdf` is still `--pdf`.
///
/// An empty result is returned rather than guessed at. A caller that finds no formats knows it
/// found none, which is a fact; a caller handed a plausible list would not.
fn parse_formats(help: &str) -> Vec<String> {
    let mut lines = help.lines().skip_while(|line| !line.contains("--formats"));
    if lines.next().is_none() {
        return Vec::new();
    }

    let mut formats: Vec<String> = Vec::new();
    for line in lines.take(FORMAT_SCAN_LIMIT) {
        if line.trim().is_empty() {
            break;
        }
        let Some(option) = long_option(line) else {
            continue;
        };
        match option {
            LongOption::Flag(name) => {
                if !formats.iter().any(|seen| seen == name) {
                    formats.push(name.to_owned());
                }
            }
            // The first option that takes an argument ends the aside.
            LongOption::TakesArgument => break,
        }
    }

    formats
}

/// A long option declared on a `--help` line.
enum LongOption<'a> {
    /// `--name`, taking no argument.
    Flag(&'a str),
    /// `--name=VALUE` or `--name[=VALUE]`.
    TakesArgument,
}

/// The first long option declared on `line`, if the line declares one.
///
/// Continuation lines of a description do not declare options and yield `None`, which is what keeps
/// wrapped prose from being read as a format name.
fn long_option(line: &str) -> Option<LongOption<'_>> {
    let trimmed = line.trim_start();
    if !trimmed.starts_with('-') {
        return None;
    }

    let after_dashes = trimmed.find("--").and_then(|at| trimmed.get(at + 2..))?;
    let len = after_dashes
        .find(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'))
        .unwrap_or(after_dashes.len());
    let name = after_dashes.get(..len)?;
    if name.is_empty() {
        return None;
    }

    match after_dashes.get(len..).and_then(|rest| rest.chars().next()) {
        Some('=' | '[') => Some(LongOption::TakesArgument),
        _ => Some(LongOption::Flag(name)),
    }
}

/// Now, in milliseconds since the Unix epoch, or zero on a machine whose clock predates it.
fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code; the allowance is an
    // inner attribute on the `#[cfg(test)]` module and nowhere wider.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn an_entry_is_recognised_only_at_two_spaces_of_indentation() {
        assert!(entry_start("  backend ('ps)   Select backend.").is_some());
        // Thirty spaces: a description continuation, whatever it happens to say.
        assert!(entry_start("                              backend ('ps) is nice").is_none());
        assert!(entry_start("Options supported by `ly:set-option':").is_none());
        assert!(entry_start("  Backend ('ps)").is_none());
        assert!(entry_start("  backend 'ps").is_none());
    }

    #[test]
    fn a_default_containing_nested_parentheses_survives() {
        // `include-settings` really does default to `'()` in 2.26; a scan for the first `)` reads
        // it as `'(` and loses the rest of the line.
        let options = parse_option_help(
            "Options supported by `ly:set-option':\n  include-settings ('())      If string FOO\n",
        );
        assert_eq!(options.len(), 1);
        assert_eq!(options[0].default.as_deref(), Some("'()"));
        assert_eq!(options[0].description, "If string FOO");
    }

    #[test]
    fn a_default_containing_a_quoted_parenthesis_survives() {
        let options = parse_option_help(
            "Options supported by `ly:set-option':\n  datadir (\"/opt/lily (2.26)/share\")\n                              LilyPond prefix.\n",
        );
        assert_eq!(
            options[0].default.as_deref(),
            Some("\"/opt/lily (2.26)/share\"")
        );
        assert_eq!(options[0].description, "LilyPond prefix.");
    }

    #[test]
    fn a_description_on_its_own_line_is_joined() {
        let options = parse_option_help(
            "Options supported by `ly:set-option':\n  compile-scheme-code (#f)\n                              Use the Guile byte-compiler to run\n                              Scheme code.\n",
        );
        assert_eq!(options.len(), 1);
        assert_eq!(
            options[0].description,
            "Use the Guile byte-compiler to run Scheme code."
        );
    }

    #[test]
    fn backends_come_from_the_backend_description_in_either_spelling() {
        // 2.26 quotes both ends; 2.24 quotes only the front. Both are real.
        let modern =
            scheme_symbols_in("Select backend.  Possible values are 'ps', 'cairo', and 'svg'.");
        assert_eq!(modern, ["ps", "cairo", "svg"]);

        let older = scheme_symbols_in("Select backend.  Possible values are 'ps and 'svg.");
        assert_eq!(older, ["ps", "svg"]);
    }

    #[test]
    fn an_apostrophe_inside_a_word_is_not_a_symbol() {
        assert!(scheme_symbols_in("LilyPond's backend doesn't matter here").is_empty());
    }

    #[test]
    fn formats_are_read_from_the_aside_and_stop_at_the_first_option_with_an_argument() {
        let help = "\
Usage: lilypond [OPTION]... FILE...

Options:
  -f, --formats=FORMATs            dump FORMAT,...  Also as separate options:
      --pdf                        generate PDF files (default)
      --svg                        generate SVG files
      --png                        generate PNG files
      --ps                         generate PostScript files
  -E, --eps                        generate Encapsulated PostScript files
  -O, --pspdfopt=KEY               set ps/pdf optimization to KEY, which is
                                     either 'size' (default), 'TeX', or
  -d, --define-default=SYM[=VAL]   set Scheme option SYM to VAL
";
        assert_eq!(parse_formats(help), ["pdf", "svg", "png", "ps", "eps"]);
    }

    #[test]
    fn formats_do_not_depend_on_the_locale() {
        // The Italian `--help` of 2.26.0, verbatim. Descriptions translated, spellings not.
        let help = "\
Opzioni:
  -f, --formats=FORMATO                       scarica FORMATO,...  Anche come opzioni separate:
      --pdf                                   genera file PDF (predefinito)
      --svg                                   genera file SVG
      --png                                   genera file PNG
      --ps                                    genera file PostScript
  -E, --eps                                   genera file Encapsulated PostScript
  -O, --pspdfopt=CHIAVE                       set ps/pdf optimization to KEY
";
        assert_eq!(parse_formats(help), ["pdf", "svg", "png", "ps", "eps"]);
    }

    #[test]
    fn a_help_output_without_a_formats_entry_yields_no_formats_rather_than_a_guess() {
        assert!(parse_formats("Usage: something else entirely\n").is_empty());
    }

    #[test]
    fn a_listing_without_the_marker_is_refused() {
        assert_eq!(
            Capabilities::from_option_help("  backend ('ps)  Select backend.\n"),
            Err(ParseFailure::NoOptionHelp)
        );
    }

    #[test]
    fn an_empty_listing_is_refused() {
        assert_eq!(
            Capabilities::from_option_help("Options supported by `ly:set-option':\n\n"),
            Err(ParseFailure::NoOptionHelp)
        );
    }

    #[test]
    fn options_are_sorted_and_looked_up_by_binary_search() {
        let capabilities = Capabilities::from_option_help(
            "Options supported by `ly:set-option':\n  zebra (#f)  Last.\n  alpha (#t)  First.\n",
        )
        .unwrap();
        assert_eq!(
            capabilities
                .options()
                .iter()
                .map(|o| o.name.as_str())
                .collect::<Vec<_>>(),
            ["alpha", "zebra"]
        );
        assert!(capabilities.supports_option("alpha"));
        assert!(capabilities.supports_option("zebra"));
        assert!(!capabilities.supports_option("beta"));
        assert_eq!(capabilities.option_default("alpha"), Some("#t"));
        assert_eq!(capabilities.option_default("beta"), None);
    }

    #[test]
    fn an_unknown_backend_is_kept_rather_than_dropped() {
        let capabilities = Capabilities::from_option_help(
            "Options supported by `ly:set-option':\n  backend ('ps)   Possible values are 'ps and 'quantum.\n",
        )
        .unwrap();
        assert_eq!(
            capabilities.backends(),
            [Backend::Ps, Backend::Other("quantum".to_owned())]
        );
        assert!(!capabilities.supports_backend(&Backend::Svg));
    }

    #[test]
    fn the_required_options_this_codebase_uses_are_reported_by_name_when_absent() {
        let capabilities = Capabilities::from_option_help(
            "Options supported by `ly:set-option':\n  crop (#f)  Generate cropped output.\n",
        )
        .unwrap();
        let missing = capabilities.missing_required_options();
        assert!(!missing.contains(&"crop"), "{missing:?}");
        assert!(missing.contains(&"point-and-click"), "{missing:?}");
        assert_eq!(missing.len(), REQUIRED_OPTIONS.len() - 1);
    }
}
