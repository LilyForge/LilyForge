// SPDX-License-Identifier: MIT OR Apache-2.0

//! The one representation of a problem, whatever produced it.
//!
//! **Owns**: [`Diagnostic`] and everything it is made of — [`Severity`], [`DiagnosticCode`],
//! [`DiagnosticSource`], [`RelatedSpan`], [`SuggestedFix`], [`Applicability`], [`DiagnosticTag`] —
//! plus the equivalence notion and [`dedup`].
//!
//! **Does not own**: the codes themselves. This module defines the *shape* `LP0001` has and refuses
//! anything that is not that shape; which numbers exist and what they mean is settled by the crates
//! that raise them, and `lilyparse`'s are catalogued in `docs/DIAGNOSTICS.md`.
//!
//! # Designed against its producers and its consumers
//!
//! Problems reach the user from three unrelated places, and must arrive as one uniform thing:
//!
//! | Producer | Raises | Needs |
//! |---|---|---|
//! | `lilyparse`, incremental parsing | `LP` codes | a span in a file that may be `\include`d, no `\version` dependence |
//! | `lilyparse`, semantic analysis | `LP` codes | *related* spans — "the conflicting `\override` is here" — and fixes |
//! | `lilybuild`, the real compiler | `LB` codes | provenance: which LilyPond version said this |
//!
//! | Consumer | Wants |
//! |---|---|
//! | Monaco, through `lilybridge` | severity, range in the negotiated encoding, message, tags |
//! | The Problems panel | grouping by file, by severity and by producing component |
//! | A third-party LSP client | a strict LSP `Diagnostic`, with `code`, `relatedInformation` and `tags` |
//!
//! Two consequences are visible in the design. A consumer never needs to know the origin in order to
//! display a diagnostic — [`DiagnosticSource`] exists for filtering and attribution, not for
//! branching on how to render. And a [`Diagnostic`] is a **value**: it holds no reference into a
//! document, so it survives the document being edited while it travels to the user interface
//! asynchronously.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use crate::error::{CoreError, DiagnosticCodeProblem, DiagnosticField, Result};
use crate::id::FileId;
use crate::span::Span;
use crate::text::{TextEdit, TextEdits};

/// How bad a problem is.
///
/// # The LSP mapping, defined here and nowhere else
///
/// | `Severity` | LSP `DiagnosticSeverity` | Meaning |
/// |---|---|---|
/// | [`Severity::Error`] | `1` | The score will not compile, or is certainly wrong |
/// | [`Severity::Warning`] | `2` | It compiles, and something is probably wrong |
/// | [`Severity::Information`] | `3` | Worth knowing, not a defect |
/// | [`Severity::Hint`] | `4` | An available improvement; editors render these unobtrusively |
///
/// `lilyls` uses [`Severity::to_lsp`] rather than inventing this table again. It is here, in the
/// crate every producer already depends on, because two components disagreeing about whether a
/// missing `\version` is a warning or a hint is a user-visible inconsistency that no single
/// component can detect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "lowercase"))]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Severity {
    /// The score will not compile, or is certainly wrong.
    Error,
    /// It compiles, and something is probably wrong.
    Warning,
    /// Worth knowing, and not a defect.
    Information,
    /// An available improvement.
    Hint,
}

impl Severity {
    /// The LSP `DiagnosticSeverity` number for this severity.
    #[must_use]
    pub const fn to_lsp(self) -> u8 {
        match self {
            Self::Error => 1,
            Self::Warning => 2,
            Self::Information => 3,
            Self::Hint => 4,
        }
    }

    /// The severity for an LSP `DiagnosticSeverity` number, or `None` if it is not one of the four.
    #[must_use]
    pub const fn from_lsp(value: u8) -> Option<Self> {
        match value {
            1 => Some(Self::Error),
            2 => Some(Self::Warning),
            3 => Some(Self::Information),
            4 => Some(Self::Hint),
            _ => None,
        }
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Information => "information",
            Self::Hint => "hint",
        };
        f.write_str(name)
    }
}

/// Which component's catalogue a [`DiagnosticCode`] belongs to.
///
/// The namespace prevents two crates from assigning the same number to different problems, which is
/// a mistake that cannot be corrected once users have scripts matching on codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum CodeProducer {
    /// `LC` — `lilycore`: at present, only problems in a configuration file.
    ///
    /// `lilycore` raises diagnostics of its own: a malformed setting is reported as a `Diagnostic`
    /// with a span into the offending TOML, and attributing those to another crate's catalogue
    /// would defeat the purpose of namespacing them. The addition is recorded in
    /// `crates/lilycore/CHANGELOG.md`.
    LilyCore,
    /// `LP` — `lilyparse`: lexing, parsing, and static semantic analysis.
    LilyParse,
    /// `LB` — `lilybuild`: everything derived from running LilyPond.
    LilyBuild,
    /// `LS` — `lilyls`: problems with the request, the workspace or the protocol.
    LilyLs,
    /// `GL` — `groblens`: the probe, the manifest, the geometry.
    GrobLens,
    /// `GT` — `grobtrace`: provenance, collisions, spacing.
    GrobTrace,
    /// `LF` — `lilyproject`: `lilyforge.toml` manifest diagnostics and include-graph problems.
    ///
    /// `lilyproject` raises its own diagnostics, for the same reason `LilyCore` exists.
    /// `lilyproject`'s own catalogue reserves the `LF1xxx` range for manifest problems
    /// (`docs/PROJECTS.md`), distinct from `lilyparse`'s `LP0xxx` source diagnostics. The addition
    /// is recorded in `crates/lilycore/CHANGELOG.md`.
    LilyProject,
}

impl CodeProducer {
    /// The two-letter prefix that codes from this producer carry.
    #[must_use]
    pub const fn prefix(self) -> &'static str {
        match self {
            Self::LilyCore => "LC",
            Self::LilyParse => "LP",
            Self::LilyBuild => "LB",
            Self::LilyLs => "LS",
            Self::GrobLens => "GL",
            Self::GrobTrace => "GT",
            Self::LilyProject => "LF",
        }
    }

    /// The producer with this prefix, or `None`. Case-sensitive: the prefixes are upper case.
    #[must_use]
    pub const fn from_prefix(prefix: &str) -> Option<Self> {
        match prefix.as_bytes() {
            b"LC" => Some(Self::LilyCore),
            b"LP" => Some(Self::LilyParse),
            b"LB" => Some(Self::LilyBuild),
            b"LS" => Some(Self::LilyLs),
            b"GL" => Some(Self::GrobLens),
            b"GT" => Some(Self::GrobTrace),
            b"LF" => Some(Self::LilyProject),
            _ => None,
        }
    }
}

impl fmt::Display for CodeProducer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.prefix())
    }
}

/// A stable, namespaced identifier for one class of problem: `LP0001`.
///
/// # Why this is a type and not a string
///
/// Codes appear in user-facing output, in `--json` output, in `docs/DIAGNOSTICS.md`, and in the
/// scripts users write against them. A code, once assigned, is never reused for a different meaning
/// ([`docs/GLOSSARY.md`][glossary]). A free-form string would let a producer emit `parse-error`,
/// `LP-1`, `lp0001` and `LP0001` for the same problem across four releases, and nothing would
/// notice. This type makes an unstructured code impossible to construct: there is no constructor
/// that takes a whole string without validating it, and the namespace is a variant of
/// [`CodeProducer`] rather than two characters someone typed.
///
/// [glossary]: https://github.com/LilyForge/LilyForge/blob/main/docs/GLOSSARY.md
///
/// # The number
///
/// [`DiagnosticCode::new`] is `const` and total, so a catalogue is a list of `const` items:
///
/// ```
/// use lilycore::diagnostic::{CodeProducer, DiagnosticCode};
///
/// const MISSING_VERSION: DiagnosticCode =
///     DiagnosticCode::new(CodeProducer::LilyParse, 1);
///
/// assert_eq!(MISSING_VERSION.to_string(), "LP0001");
/// ```
///
/// Numbers are rendered with at least four digits, which is the form `docs/DIAGNOSTICS.md`'s
/// catalogue uses. The type accepts any `u16`, and a number above `9999` simply renders with five
/// digits; a fallible constructor would have forced every catalogue entry to either unwrap — which
/// [`docs/CONVENTIONS.md`][conv] §1.4 forbids — or stop being a `const`.
///
/// [conv]: https://github.com/LilyForge/LilyForge/blob/main/docs/CONVENTIONS.md
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(into = "String", try_from = "String"))]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(with = "String"))]
pub struct DiagnosticCode {
    producer: CodeProducer,
    number: u16,
}

impl DiagnosticCode {
    /// The code `number` in `producer`'s namespace.
    #[must_use]
    pub const fn new(producer: CodeProducer, number: u16) -> Self {
        Self { producer, number }
    }

    /// Which catalogue this code belongs to.
    #[must_use]
    pub const fn producer(self) -> CodeProducer {
        self.producer
    }

    /// The number within that catalogue.
    #[must_use]
    pub const fn number(self) -> u16 {
        self.number
    }
}

impl fmt::Display for DiagnosticCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{:04}", self.producer.prefix(), self.number)
    }
}

impl FromStr for DiagnosticCode {
    type Err = CoreError;

    /// Parse a rendered code, as it appears in output the user may paste back at us.
    ///
    /// # Errors
    ///
    /// [`CoreError::DiagnosticCode`], with a [`DiagnosticCodeProblem`] saying which of the four ways
    /// the string was wrong.
    fn from_str(s: &str) -> Result<Self> {
        let fail = |reason| {
            Err(CoreError::DiagnosticCode {
                code: s.to_owned(),
                reason,
            })
        };

        let Some((prefix, digits)) = s.split_at_checked(2) else {
            return fail(DiagnosticCodeProblem::TooShort);
        };
        if digits.is_empty() {
            return fail(DiagnosticCodeProblem::TooShort);
        }
        let Some(producer) = CodeProducer::from_prefix(prefix) else {
            return fail(DiagnosticCodeProblem::UnknownProducer {
                prefix: prefix.to_owned(),
            });
        };
        if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return fail(DiagnosticCodeProblem::NonDigitNumber);
        }
        let Ok(number) = digits.parse::<u16>() else {
            return fail(DiagnosticCodeProblem::NumberOutOfRange { max: u16::MAX });
        };

        Ok(Self { producer, number })
    }
}

impl TryFrom<String> for DiagnosticCode {
    type Error = CoreError;

    fn try_from(value: String) -> Result<Self> {
        value.parse()
    }
}

impl From<DiagnosticCode> for String {
    fn from(code: DiagnosticCode) -> Self {
        code.to_string()
    }
}

/// Which component raised a diagnostic, with the provenance needed to attribute it.
///
/// Used for filtering — "hide compiler warnings" — and for attribution — "LilyPond 2.24.4 said
/// this, and you are now building with 2.26.0". **Not** for deciding how to render: a consumer that
/// branches on this to display a diagnostic has reintroduced the translation layer this type exists
/// to remove.
///
/// The version on [`DiagnosticSource::LilyBuild`] is the one architectural exception to `lilycore`
/// knowing nothing about LilyPond. It is a provenance label — a string this crate never interprets —
/// and not domain knowledge.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum DiagnosticSource {
    /// The foundations themselves: a problem in a configuration file.
    LilyCore,
    /// Static analysis of the source text: the lexer, the parser or the semantic model.
    LilyParse,
    /// A real LilyPond invocation, by the version named.
    LilyBuild {
        /// The LilyPond version whose output this was parsed from, as that version reports itself.
        lilypond_version: String,
    },
    /// The language server itself: a malformed request, an unreadable workspace file.
    LilyLs,
    /// Grob and geometry inspection.
    GrobLens,
    /// Provenance, collision and spacing analysis.
    GrobTrace,
    /// Projects and workspaces: the manifest, the include graph, entry-point inference.
    LilyProject,
}

impl DiagnosticSource {
    /// The producing component's name, for display and for filtering.
    #[must_use]
    pub const fn component(&self) -> &'static str {
        match self {
            Self::LilyCore => "lilycore",
            Self::LilyParse => "lilyparse",
            Self::LilyBuild { .. } => "lilybuild",
            Self::LilyLs => "lilyls",
            Self::GrobLens => "groblens",
            Self::GrobTrace => "grobtrace",
            Self::LilyProject => "lilyproject",
        }
    }

    /// Whether two sources are the same component, ignoring any provenance they carry.
    ///
    /// Two diagnostics from two different LilyPond versions are from the same component; that is the
    /// comparison [`Diagnostic::is_equivalent_to`] needs.
    #[must_use]
    pub fn is_same_component(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}

impl fmt::Display for DiagnosticSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LilyBuild { lilypond_version } => {
                write!(f, "lilybuild (LilyPond {lilypond_version})")
            }
            other => f.write_str(other.component()),
        }
    }
}

/// A hint to the editor about how to render a diagnostic, matching LSP `DiagnosticTag`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "lowercase"))]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum DiagnosticTag {
    /// The code is unnecessary: an unused variable, a redundant `\override`. Editors fade it out.
    Unnecessary,
    /// The construct is deprecated. Editors strike it through.
    Deprecated,
}

impl DiagnosticTag {
    /// The LSP `DiagnosticTag` number.
    #[must_use]
    pub const fn to_lsp(self) -> u8 {
        match self {
            Self::Unnecessary => 1,
            Self::Deprecated => 2,
        }
    }
}

/// How confident a [`SuggestedFix`] is.
///
/// The distinction is load-bearing, not decorative: `lilyls` may offer any fix as a code action, but
/// may only apply one automatically — on save, or through "fix all" — if it is
/// [`Applicability::MachineApplicable`]. Silently rewriting a user's score with a guess is worse than
/// leaving the problem alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Applicability {
    /// Certainly correct. Safe to apply without the user reading it.
    MachineApplicable,
    /// Probably what was meant, but a guess. Offer it; never apply it unasked.
    MaybeIncorrect,
    /// Contains placeholders the user must fill in. Insert it and put the cursor in the first one.
    HasPlaceholders,
}

/// A concrete change that would resolve a diagnostic.
///
/// # Invariants
///
/// - The edits' ranges are all against the document version the diagnostic was computed against.
///   Applying a stale fix is the caller's responsibility to prevent, which is why `lilyls` carries a
///   document version alongside.
/// - Edits may span **several files** — moving an `\override` into a `\layout` block in the main file
///   while deleting it from an included one — which is why each carries its own [`FileId`].
/// - The order of `edits` is not significant; overlap within one file is a defect, detected by
///   [`SuggestedFix::edits_by_file`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SuggestedFix {
    /// What the fix does, as the editor will show it in the code-action menu.
    pub title: String,
    /// The edits, each in its own file.
    pub edits: Vec<(FileId, TextEdit)>,
    /// Whether it is safe to apply without the user reading it.
    pub applicability: Applicability,
}

impl SuggestedFix {
    /// A fix that makes one edit in one file.
    #[must_use]
    pub fn single(
        title: impl Into<String>,
        file: FileId,
        edit: TextEdit,
        applicability: Applicability,
    ) -> Self {
        Self {
            title: title.into(),
            edits: vec![(file, edit)],
            applicability,
        }
    }

    /// The edits grouped by file and validated, ready to apply.
    ///
    /// The form [`Text::apply`](crate::text::Text::apply) takes. Files come out in ascending
    /// [`FileId`] order, which is a stable order within one session and therefore makes an applied
    /// fix reproducible.
    ///
    /// # Errors
    ///
    /// [`CoreError::OverlappingEdits`] if two edits in the same file overlap. A fix that cannot be
    /// applied is a defect in whatever generated it, and this is where it is caught rather than
    /// halfway through rewriting the user's score.
    pub fn edits_by_file(&self) -> Result<Vec<(FileId, TextEdits)>> {
        let mut grouped: BTreeMap<FileId, Vec<TextEdit>> = BTreeMap::new();
        for (file, edit) in &self.edits {
            grouped.entry(*file).or_default().push(edit.clone());
        }
        grouped
            .into_iter()
            .map(|(file, edits)| TextEdits::new(edits).map(|edits| (file, edits)))
            .collect()
    }
}

/// A second place the reader needs to look, with its own message.
///
/// "The conflicting `\override` is here", "this `\new Staff` is what the property applies to",
/// "defined here". Maps onto LSP `DiagnosticRelatedInformation`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct RelatedSpan {
    /// Where to look. Frequently in a different file from the diagnostic's primary span.
    pub span: Span,
    /// Why to look there.
    pub message: String,
}

impl RelatedSpan {
    /// A related location and its message.
    #[must_use]
    pub fn new(span: Span, message: impl Into<String>) -> Self {
        Self {
            span,
            message: message.into(),
        }
    }
}

/// One problem, however it was found.
///
/// # Invariants
///
/// - **A value, not a view.** It holds no reference into any document and no lock. It survives the
///   document it describes being edited, because it travels to the user interface asynchronously and
///   the user keeps typing while it does.
/// - **`primary` names its own file.** A diagnostic raised while analysing an `\include`d file
///   carries that file's [`FileId`], so the Problems panel attributes it
///   correctly without knowing anything about the include graph.
/// - **`code` is stable.** See [`DiagnosticCode`].
///
/// # Equality
///
/// [`PartialEq`] is exact, structural equality of every field — the only thing `==` can honestly
/// mean. The looser notion, which is the one deduplication needs, is
/// [`is_equivalent_to`](Self::is_equivalent_to), and it is a named method precisely so that nobody
/// discovers by surprise that `==` meant something clever.
///
/// # Examples
///
/// ```
/// use lilycore::diagnostic::{CodeProducer, Diagnostic, DiagnosticCode, DiagnosticSource, Severity};
/// use lilycore::id::FileId;
/// use lilycore::span::{Span, TextRange, TextSize};
///
/// let span = Span::new(FileId::from_raw(0), TextRange::new(TextSize::new(0), TextSize::new(4))?);
/// let diagnostic = Diagnostic::builder(
///         DiagnosticCode::new(CodeProducer::LilyParse, 1),
///         Severity::Warning,
///     )
///     .message("no \\version statement; convert-ly cannot know what to upgrade from")
///     .primary(span)
///     .source(DiagnosticSource::LilyParse)
///     .build()?;
///
/// assert_eq!(diagnostic.code.to_string(), "LP0001");
/// assert_eq!(diagnostic.severity.to_lsp(), 2);
/// # Ok::<_, lilycore::error::CoreError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Diagnostic {
    /// How bad it is.
    pub severity: Severity,
    /// Which problem it is.
    pub code: DiagnosticCode,
    /// What to tell the user. One sentence, no trailing full stop, naming the particular.
    pub message: String,
    /// Where the problem is.
    pub primary: Span,
    /// Other places the reader needs to look.
    pub related: Vec<RelatedSpan>,
    /// Which component found it.
    pub source: DiagnosticSource,
    /// Changes that would resolve it.
    pub fixes: Vec<SuggestedFix>,
    /// Rendering hints for the editor.
    pub tags: Vec<DiagnosticTag>,
}

impl Diagnostic {
    /// Start building a diagnostic.
    ///
    /// The code and the severity are required up front because they are the two fields a producer
    /// always knows; the rest are supplied by the builder's methods. Nine crates construct these,
    /// and a struct literal with eight fields is a place where `related` and `fixes` get transposed
    /// once and nobody notices for a year.
    #[must_use]
    pub fn builder(code: DiagnosticCode, severity: Severity) -> DiagnosticBuilder {
        DiagnosticBuilder {
            code,
            severity,
            message: None,
            primary: None,
            source: None,
            related: Vec::new(),
            fixes: Vec::new(),
            tags: Vec::new(),
        }
    }

    /// Whether this diagnostic and `other` are, for the user, the same problem.
    ///
    /// # The equivalence notion, precisely
    ///
    /// Two diagnostics are equivalent when **all** of the following hold:
    ///
    /// 1. their [`severity`](Self::severity) is equal;
    /// 2. their [`primary`](Self::primary) span is equal — the same file and the same byte range;
    /// 3. **either** they come from different components, **or** their [`code`](Self::code) is equal.
    ///
    /// Message, related spans, fixes and tags are ignored, and so is the LilyPond version on a
    /// compiler diagnostic.
    ///
    /// Clause 3 is the whole point. The parser and LilyPond both notice a missing closing brace, at
    /// the same place, at the same severity, and they word it differently and code it differently —
    /// `LP` versus `LB`. Requiring the codes to match would never deduplicate anything across
    /// producers, which is the case that produces the doubled Problems panel. Dropping the clause
    /// entirely would merge two genuinely different problems that `lilyparse` happened to raise at
    /// the same span.
    ///
    /// # What this deliberately gets wrong
    ///
    /// Two *different* problems that two *different* components report at the identical span and
    /// severity are treated as one, and the second is dropped. That is a real loss, accepted because
    /// it is rare and because the alternative — showing the user the same missing brace twice, from
    /// two components, on every build — is not. [`dedup`] keeps the **first** of each equivalence
    /// class, so a caller controls which survives by ordering its input: `lilyls` puts compiler
    /// diagnostics first, because they are what the user will see when they run LilyPond themselves.
    ///
    /// The relation is reflexive and symmetric, and is **not transitive**, since clause 3 depends on
    /// the pair. [`dedup`] therefore compares each candidate against every kept diagnostic in its
    /// group rather than against a canonical representative.
    #[must_use]
    pub fn is_equivalent_to(&self, other: &Self) -> bool {
        if self.severity != other.severity || self.primary != other.primary {
            return false;
        }
        !self.source.is_same_component(&other.source) || self.code == other.code
    }

    /// The key diagnostics are sorted by: file, then start offset, then end offset, then severity,
    /// then code, then message.
    ///
    /// Private, because the ordering is exposed as [`sort`] rather than as an `Ord` implementation:
    /// a derived `Ord` would order by field declaration order, which is meaningless, and a
    /// hand-written one would make `<` on a diagnostic look like a comparison of severity.
    fn sort_key(&self) -> (u32, u32, u32, Severity, DiagnosticCode, &str) {
        (
            self.primary.file.as_raw(),
            self.primary.range.start().to_u32(),
            self.primary.range.end().to_u32(),
            self.severity,
            self.code,
            self.message.as_str(),
        )
    }
}

/// Sort diagnostics into the order a Problems panel displays them.
///
/// By file, then by position in the file, then by severity, then by code, then by message. The last
/// three make the order **total and deterministic**, so that the panel does not reshuffle equal-
/// looking rows between builds and so that a snapshot test of diagnostic output is stable.
///
/// # Examples
///
/// ```
/// # use lilycore::diagnostic::*;
/// # use lilycore::id::FileId;
/// # use lilycore::span::{Span, TextRange, TextSize};
/// # fn at(file: u32, start: u32) -> Span {
/// #     Span::new(FileId::from_raw(file), TextRange::at(TextSize::new(start), TextSize::new(1)).unwrap())
/// # }
/// # fn diag(file: u32, start: u32) -> Diagnostic {
/// #     Diagnostic::builder(DiagnosticCode::new(CodeProducer::LilyParse, 1), Severity::Error)
/// #         .message("m").primary(at(file, start)).source(DiagnosticSource::LilyParse).build().unwrap()
/// # }
/// let mut diagnostics = vec![diag(1, 0), diag(0, 9), diag(0, 2)];
/// sort(&mut diagnostics);
/// assert_eq!(
///     diagnostics.iter().map(|d| (d.primary.file.as_raw(), d.primary.range.start().to_u32())).collect::<Vec<_>>(),
///     vec![(0, 2), (0, 9), (1, 0)],
/// );
/// ```
pub fn sort(diagnostics: &mut [Diagnostic]) {
    diagnostics.sort_by(|left, right| left.sort_key().cmp(&right.sort_key()));
}

/// Remove diagnostics that are [equivalent](Diagnostic::is_equivalent_to) to one already present,
/// keeping the first of each class.
///
/// The input is **not** reordered: the relative order of the kept diagnostics is the order they were
/// given in, because that order is how the caller expresses which producer it prefers. Call [`sort`]
/// afterwards if display order is wanted.
///
/// # Performance
///
/// Diagnostics are grouped by primary span and severity — the two conditions equivalence requires —
/// and compared only within a group. Groups are tiny in practice: two or three diagnostics at one
/// span is a lot. The cost is therefore linear in the number of diagnostics plus quadratic in the
/// size of the largest group.
///
/// # Examples
///
/// ```
/// # use lilycore::diagnostic::*;
/// # use lilycore::id::FileId;
/// # use lilycore::span::{Span, TextRange, TextSize};
/// # let span = Span::new(FileId::from_raw(0), TextRange::at(TextSize::new(4), TextSize::new(1)).unwrap());
/// # fn build(code: DiagnosticCode, source: DiagnosticSource, span: Span, message: &str) -> Diagnostic {
/// #     Diagnostic::builder(code, Severity::Error).message(message).primary(span).source(source).build().unwrap()
/// # }
/// // The parser and LilyPond both notice the same missing brace.
/// let from_parser = build(
///     DiagnosticCode::new(CodeProducer::LilyParse, 12),
///     DiagnosticSource::LilyParse, span, "unclosed `{`",
/// );
/// let from_compiler = build(
///     DiagnosticCode::new(CodeProducer::LilyBuild, 3),
///     DiagnosticSource::LilyBuild { lilypond_version: "2.26.0".into() },
///     span, "syntax error, unexpected end of input",
/// );
///
/// let mut diagnostics = vec![from_compiler.clone(), from_parser];
/// dedup(&mut diagnostics);
/// // The caller put the compiler first, so the compiler's wording is what survives.
/// assert_eq!(diagnostics, vec![from_compiler]);
/// ```
pub fn dedup(diagnostics: &mut Vec<Diagnostic>) {
    let mut kept: BTreeMap<(u32, u32, u32, Severity), Vec<usize>> = BTreeMap::new();
    let mut keep = vec![true; diagnostics.len()];

    for (index, diagnostic) in diagnostics.iter().enumerate() {
        let group = kept
            .entry((
                diagnostic.primary.file.as_raw(),
                diagnostic.primary.range.start().to_u32(),
                diagnostic.primary.range.end().to_u32(),
                diagnostic.severity,
            ))
            .or_default();

        let duplicate = group
            .iter()
            .filter_map(|&other| diagnostics.get(other))
            .any(|other| diagnostic.is_equivalent_to(other));

        if duplicate {
            // The vector is `keep`'s exact length, so the index is in range.
            if let Some(slot) = keep.get_mut(index) {
                *slot = false;
            }
        } else {
            group.push(index);
        }
    }

    let mut index = 0;
    diagnostics.retain(|_| {
        let survives = keep.get(index).copied().unwrap_or(true);
        index += 1;
        survives
    });
}

/// Builds a [`Diagnostic`] field by field. Created by [`Diagnostic::builder`].
#[derive(Debug, Clone)]
pub struct DiagnosticBuilder {
    code: DiagnosticCode,
    severity: Severity,
    message: Option<String>,
    primary: Option<Span>,
    source: Option<DiagnosticSource>,
    related: Vec<RelatedSpan>,
    fixes: Vec<SuggestedFix>,
    tags: Vec<DiagnosticTag>,
}

impl DiagnosticBuilder {
    /// What to tell the user. Required.
    #[must_use]
    pub fn message(mut self, message: impl Into<String>) -> Self {
        self.message = Some(message.into());
        self
    }

    /// Where the problem is. Required.
    #[must_use]
    pub fn primary(mut self, span: Span) -> Self {
        self.primary = Some(span);
        self
    }

    /// Which component found it. Required.
    #[must_use]
    pub fn source(mut self, source: DiagnosticSource) -> Self {
        self.source = Some(source);
        self
    }

    /// Add another place the reader needs to look.
    #[must_use]
    pub fn related(mut self, span: Span, message: impl Into<String>) -> Self {
        self.related.push(RelatedSpan::new(span, message));
        self
    }

    /// Add a change that would resolve the problem.
    #[must_use]
    pub fn fix(mut self, fix: SuggestedFix) -> Self {
        self.fixes.push(fix);
        self
    }

    /// Add a rendering hint.
    #[must_use]
    pub fn tag(mut self, tag: DiagnosticTag) -> Self {
        self.tags.push(tag);
        self
    }

    /// Finish.
    ///
    /// # Errors
    ///
    /// [`CoreError::IncompleteDiagnostic`], naming the first missing required field. A missing field
    /// is a defect in the producer rather than bad user input, but it is reported as a value because
    /// [`docs/CONVENTIONS.md`][conv] §1.4 admits no panic — and because a producer that has lost
    /// track of a span should not take the whole analysis pass down with it.
    ///
    /// [conv]: https://github.com/LilyForge/LilyForge/blob/main/docs/CONVENTIONS.md
    pub fn build(self) -> Result<Diagnostic> {
        let message = self.message.ok_or(CoreError::IncompleteDiagnostic {
            missing: DiagnosticField::Message,
        })?;
        let primary = self.primary.ok_or(CoreError::IncompleteDiagnostic {
            missing: DiagnosticField::Primary,
        })?;
        let source = self.source.ok_or(CoreError::IncompleteDiagnostic {
            missing: DiagnosticField::Source,
        })?;

        Ok(Diagnostic {
            severity: self.severity,
            code: self.code,
            message,
            primary,
            related: self.related,
            source,
            fixes: self.fixes,
            tags: self.tags,
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::span::{TextRange, TextSize};

    fn span(file: u32, start: u32, end: u32) -> Span {
        Span::new(
            FileId::from_raw(file),
            TextRange::new(TextSize::new(start), TextSize::new(end)).unwrap(),
        )
    }

    fn build(
        code: DiagnosticCode,
        severity: Severity,
        source: DiagnosticSource,
        at: Span,
        message: &str,
    ) -> Diagnostic {
        Diagnostic::builder(code, severity)
            .message(message)
            .primary(at)
            .source(source)
            .build()
            .expect("every required field is set")
    }

    fn parse_code(number: u16) -> DiagnosticCode {
        DiagnosticCode::new(CodeProducer::LilyParse, number)
    }

    fn build_code(number: u16) -> DiagnosticCode {
        DiagnosticCode::new(CodeProducer::LilyBuild, number)
    }

    fn compiler() -> DiagnosticSource {
        DiagnosticSource::LilyBuild {
            lilypond_version: "2.26.0".to_owned(),
        }
    }

    #[test]
    fn codes_render_with_their_namespace_and_four_digits() {
        assert_eq!(parse_code(1).to_string(), "LP0001");
        assert_eq!(build_code(42).to_string(), "LB0042");
        assert_eq!(
            DiagnosticCode::new(CodeProducer::LilyLs, 9999).to_string(),
            "LS9999"
        );
        assert_eq!(
            DiagnosticCode::new(CodeProducer::GrobLens, 0).to_string(),
            "GL0000"
        );
        assert_eq!(
            DiagnosticCode::new(CodeProducer::GrobTrace, 12345).to_string(),
            "GT12345"
        );
    }

    #[test]
    fn codes_round_trip_through_their_rendering() {
        for code in [
            parse_code(1),
            build_code(9999),
            DiagnosticCode::new(CodeProducer::LilyLs, 0),
            DiagnosticCode::new(CodeProducer::GrobLens, 12345),
            DiagnosticCode::new(CodeProducer::GrobTrace, u16::MAX),
        ] {
            assert_eq!(code.to_string().parse::<DiagnosticCode>().unwrap(), code);
        }
    }

    #[test]
    fn an_unstructured_code_cannot_be_parsed() {
        type Check = fn(&DiagnosticCodeProblem) -> bool;
        let cases: [(&str, Check); 6] = [
            ("", |reason| {
                matches!(reason, DiagnosticCodeProblem::TooShort)
            }),
            ("LP", |reason| {
                matches!(reason, DiagnosticCodeProblem::TooShort)
            }),
            ("XX0001", |reason| {
                matches!(reason, DiagnosticCodeProblem::UnknownProducer { .. })
            }),
            ("lp0001", |reason| {
                matches!(reason, DiagnosticCodeProblem::UnknownProducer { .. })
            }),
            ("LPxxxx", |reason| {
                matches!(reason, DiagnosticCodeProblem::NonDigitNumber)
            }),
            ("LP99999999", |reason| {
                matches!(reason, DiagnosticCodeProblem::NumberOutOfRange { .. })
            }),
        ];

        for (input, expected) in cases {
            match input.parse::<DiagnosticCode>() {
                Err(CoreError::DiagnosticCode { code, reason }) => {
                    assert_eq!(code, input);
                    assert!(expected(&reason), "{input:?} produced {reason:?}");
                }
                other => panic!("{input:?} should not parse, got {other:?}"),
            }
        }
    }

    #[test]
    fn a_code_that_is_short_of_a_boundary_does_not_split_a_character() {
        // `split_at_checked` refuses a non-boundary index rather than panicking.
        assert!("é1".parse::<DiagnosticCode>().is_err());
    }

    #[test]
    fn the_lsp_severity_mapping_is_the_documented_one() {
        assert_eq!(Severity::Error.to_lsp(), 1);
        assert_eq!(Severity::Warning.to_lsp(), 2);
        assert_eq!(Severity::Information.to_lsp(), 3);
        assert_eq!(Severity::Hint.to_lsp(), 4);
        for severity in [
            Severity::Error,
            Severity::Warning,
            Severity::Information,
            Severity::Hint,
        ] {
            assert_eq!(Severity::from_lsp(severity.to_lsp()), Some(severity));
        }
        assert_eq!(Severity::from_lsp(0), None);
        assert_eq!(Severity::from_lsp(5), None);
    }

    #[test]
    fn the_lsp_tag_mapping_is_the_documented_one() {
        assert_eq!(DiagnosticTag::Unnecessary.to_lsp(), 1);
        assert_eq!(DiagnosticTag::Deprecated.to_lsp(), 2);
    }

    #[test]
    fn the_builder_reports_the_first_missing_field() {
        let missing_message = Diagnostic::builder(parse_code(1), Severity::Error).build();
        assert!(matches!(
            missing_message,
            Err(CoreError::IncompleteDiagnostic {
                missing: DiagnosticField::Message
            })
        ));

        let missing_primary = Diagnostic::builder(parse_code(1), Severity::Error)
            .message("m")
            .build();
        assert!(matches!(
            missing_primary,
            Err(CoreError::IncompleteDiagnostic {
                missing: DiagnosticField::Primary
            })
        ));

        let missing_source = Diagnostic::builder(parse_code(1), Severity::Error)
            .message("m")
            .primary(span(0, 0, 1))
            .build();
        assert!(matches!(
            missing_source,
            Err(CoreError::IncompleteDiagnostic {
                missing: DiagnosticField::Source
            })
        ));
    }

    #[test]
    fn the_builder_collects_related_spans_fixes_and_tags_in_order() {
        let diagnostic = Diagnostic::builder(parse_code(7), Severity::Warning)
            .message("redundant `\\override`")
            .primary(span(0, 10, 20))
            .source(DiagnosticSource::LilyParse)
            .related(span(1, 0, 5), "the effective one is here")
            .related(span(1, 30, 35), "and it is reverted here")
            .fix(SuggestedFix::single(
                "remove the redundant override",
                FileId::from_raw(0),
                TextEdit::deletion(TextRange::new(TextSize::new(10), TextSize::new(20)).unwrap()),
                Applicability::MachineApplicable,
            ))
            .tag(DiagnosticTag::Unnecessary)
            .build()
            .unwrap();

        assert_eq!(diagnostic.related.len(), 2);
        assert_eq!(diagnostic.related[0].message, "the effective one is here");
        assert_eq!(diagnostic.fixes.len(), 1);
        assert_eq!(
            diagnostic.fixes[0].applicability,
            Applicability::MachineApplicable
        );
        assert_eq!(diagnostic.tags, vec![DiagnosticTag::Unnecessary]);
    }

    #[test]
    fn equivalence_merges_across_producers_at_the_same_span() {
        let at = span(0, 4, 5);
        let parser = build(
            parse_code(12),
            Severity::Error,
            DiagnosticSource::LilyParse,
            at,
            "a",
        );
        let compiler = build(build_code(3), Severity::Error, compiler(), at, "b");
        assert!(parser.is_equivalent_to(&compiler));
        assert!(compiler.is_equivalent_to(&parser));
    }

    #[test]
    fn equivalence_keeps_two_different_problems_from_one_producer() {
        let at = span(0, 4, 5);
        let first = build(
            parse_code(12),
            Severity::Error,
            DiagnosticSource::LilyParse,
            at,
            "a",
        );
        let second = build(
            parse_code(13),
            Severity::Error,
            DiagnosticSource::LilyParse,
            at,
            "b",
        );
        assert!(!first.is_equivalent_to(&second));
    }

    #[test]
    fn equivalence_requires_the_same_span_and_severity() {
        let parser = build(
            parse_code(12),
            Severity::Error,
            DiagnosticSource::LilyParse,
            span(0, 4, 5),
            "a",
        );
        let elsewhere = build(
            build_code(3),
            Severity::Error,
            compiler(),
            span(0, 6, 7),
            "b",
        );
        let other_file = build(
            build_code(3),
            Severity::Error,
            compiler(),
            span(1, 4, 5),
            "b",
        );
        let other_severity = build(
            build_code(3),
            Severity::Warning,
            compiler(),
            span(0, 4, 5),
            "b",
        );

        assert!(!parser.is_equivalent_to(&elsewhere));
        assert!(!parser.is_equivalent_to(&other_file));
        assert!(!parser.is_equivalent_to(&other_severity));
    }

    #[test]
    fn equivalence_ignores_the_lilypond_version() {
        let at = span(0, 4, 5);
        let old = build(
            build_code(3),
            Severity::Error,
            DiagnosticSource::LilyBuild {
                lilypond_version: "2.24.4".to_owned(),
            },
            at,
            "a",
        );
        let new = build(build_code(3), Severity::Error, compiler(), at, "a");
        assert!(old.is_equivalent_to(&new));
        // But they are not equal: `PartialEq` is structural.
        assert_ne!(old, new);
    }

    #[test]
    fn equality_is_structural_and_says_so() {
        let at = span(0, 4, 5);
        let one = build(
            parse_code(1),
            Severity::Error,
            DiagnosticSource::LilyParse,
            at,
            "a",
        );
        let two = build(
            parse_code(1),
            Severity::Error,
            DiagnosticSource::LilyParse,
            at,
            "b",
        );
        assert!(
            one.is_equivalent_to(&two),
            "the same code at the same span is the same problem"
        );
        assert_ne!(one, two, "but the messages differ, so `==` must be false");
    }

    #[test]
    fn dedup_keeps_the_first_of_each_class_and_preserves_order() {
        let first = span(0, 4, 5);
        let second = span(0, 9, 10);

        let compiler_first = build(
            build_code(3),
            Severity::Error,
            compiler(),
            first,
            "compiler",
        );
        let parser_first = build(
            parse_code(12),
            Severity::Error,
            DiagnosticSource::LilyParse,
            first,
            "parser",
        );
        let parser_second = build(
            parse_code(20),
            Severity::Warning,
            DiagnosticSource::LilyParse,
            second,
            "other",
        );

        let mut diagnostics = vec![compiler_first.clone(), parser_first, parser_second.clone()];
        dedup(&mut diagnostics);
        assert_eq!(diagnostics, vec![compiler_first, parser_second]);
    }

    #[test]
    fn dedup_is_stable_when_nothing_is_equivalent() {
        let mut diagnostics = vec![
            build(
                parse_code(1),
                Severity::Error,
                DiagnosticSource::LilyParse,
                span(0, 1, 2),
                "a",
            ),
            build(
                parse_code(2),
                Severity::Error,
                DiagnosticSource::LilyParse,
                span(0, 3, 4),
                "b",
            ),
            build(
                parse_code(3),
                Severity::Error,
                DiagnosticSource::LilyParse,
                span(1, 0, 1),
                "c",
            ),
        ];
        let before = diagnostics.clone();
        dedup(&mut diagnostics);
        assert_eq!(diagnostics, before);
    }

    #[test]
    fn dedup_handles_an_empty_input() {
        let mut diagnostics: Vec<Diagnostic> = Vec::new();
        dedup(&mut diagnostics);
        assert!(diagnostics.is_empty());
    }

    /// The relation is not transitive, so `dedup` must compare against every kept member of a
    /// group. Here `a` (parser, code 1) and `c` (compiler) are equivalent, `b` (parser, code 2) and
    /// `c` are equivalent, but `a` and `b` are not.
    #[test]
    fn dedup_compares_against_every_kept_member_of_a_group() {
        let at = span(0, 4, 5);
        let a = build(
            parse_code(1),
            Severity::Error,
            DiagnosticSource::LilyParse,
            at,
            "a",
        );
        let b = build(
            parse_code(2),
            Severity::Error,
            DiagnosticSource::LilyParse,
            at,
            "b",
        );
        let c = build(build_code(9), Severity::Error, compiler(), at, "c");

        let mut diagnostics = vec![a.clone(), b.clone(), c];
        dedup(&mut diagnostics);
        assert_eq!(
            diagnostics,
            vec![a, b],
            "the compiler's duplicate of both must go"
        );
    }

    #[test]
    fn sort_orders_by_file_then_position_then_severity_then_code() {
        let mut diagnostics = vec![
            build(
                parse_code(9),
                Severity::Error,
                DiagnosticSource::LilyParse,
                span(1, 0, 1),
                "z",
            ),
            build(
                parse_code(2),
                Severity::Error,
                DiagnosticSource::LilyParse,
                span(0, 9, 10),
                "y",
            ),
            build(
                parse_code(3),
                Severity::Warning,
                DiagnosticSource::LilyParse,
                span(0, 2, 3),
                "x",
            ),
            build(
                parse_code(1),
                Severity::Error,
                DiagnosticSource::LilyParse,
                span(0, 2, 3),
                "w",
            ),
        ];
        sort(&mut diagnostics);
        let order: Vec<_> = diagnostics
            .iter()
            .map(|d| {
                (
                    d.primary.file.as_raw(),
                    d.primary.range.start().to_u32(),
                    d.severity,
                )
            })
            .collect();
        assert_eq!(
            order,
            vec![
                (0, 2, Severity::Error),
                (0, 2, Severity::Warning),
                (0, 9, Severity::Error),
                (1, 0, Severity::Error),
            ]
        );
    }

    #[test]
    fn a_fix_groups_its_edits_by_file_in_a_stable_order() {
        let fix = SuggestedFix {
            title: "move the override into \\layout".to_owned(),
            edits: vec![
                (
                    FileId::from_raw(1),
                    TextEdit::deletion(
                        TextRange::new(TextSize::new(10), TextSize::new(20)).unwrap(),
                    ),
                ),
                (
                    FileId::from_raw(0),
                    TextEdit::insertion(TextSize::new(5), "  \\override "),
                ),
                (
                    FileId::from_raw(1),
                    TextEdit::deletion(
                        TextRange::new(TextSize::new(30), TextSize::new(31)).unwrap(),
                    ),
                ),
            ],
            applicability: Applicability::MaybeIncorrect,
        };

        let grouped = fix.edits_by_file().unwrap();
        assert_eq!(grouped.len(), 2);
        assert_eq!(grouped[0].0, FileId::from_raw(0));
        assert_eq!(grouped[0].1.len(), 1);
        assert_eq!(grouped[1].0, FileId::from_raw(1));
        assert_eq!(grouped[1].1.len(), 2);
    }

    #[test]
    fn a_fix_with_overlapping_edits_in_one_file_is_rejected() {
        let fix = SuggestedFix {
            title: "broken".to_owned(),
            edits: vec![
                (
                    FileId::from_raw(0),
                    TextEdit::new(
                        TextRange::new(TextSize::new(0), TextSize::new(5)).unwrap(),
                        "a",
                    ),
                ),
                (
                    FileId::from_raw(0),
                    TextEdit::new(
                        TextRange::new(TextSize::new(3), TextSize::new(8)).unwrap(),
                        "b",
                    ),
                ),
            ],
            applicability: Applicability::MachineApplicable,
        };
        assert!(matches!(
            fix.edits_by_file(),
            Err(CoreError::OverlappingEdits { .. })
        ));
    }

    #[test]
    fn a_source_displays_its_component_and_its_provenance() {
        assert_eq!(DiagnosticSource::LilyParse.to_string(), "lilyparse");
        assert_eq!(compiler().to_string(), "lilybuild (LilyPond 2.26.0)");
        assert_eq!(compiler().component(), "lilybuild");
        assert!(compiler().is_same_component(&DiagnosticSource::LilyBuild {
            lilypond_version: "2.24.4".to_owned()
        }));
        assert!(!compiler().is_same_component(&DiagnosticSource::LilyParse));
    }

    #[cfg(feature = "serde")]
    #[test]
    fn a_diagnostic_round_trips_through_json() {
        let original = Diagnostic::builder(parse_code(1), Severity::Warning)
            .message("no \\version statement")
            .primary(span(0, 0, 4))
            .source(compiler())
            .related(span(1, 2, 3), "included from here")
            .fix(SuggestedFix::single(
                "add \\version \"2.26.0\"",
                FileId::from_raw(0),
                TextEdit::insertion(TextSize::ZERO, "\\version \"2.26.0\"\n"),
                Applicability::MachineApplicable,
            ))
            .tag(DiagnosticTag::Deprecated)
            .build()
            .unwrap();

        let json = serde_json::to_string(&original).unwrap();
        // The code is a string on the wire, which is what appears in `--json` output and in LSP.
        assert!(json.contains("\"LP0001\""), "{json}");
        assert!(json.contains("\"machine-applicable\""), "{json}");
        let restored: Diagnostic = serde_json::from_str(&json).unwrap();
        assert_eq!(restored, original);
    }

    #[cfg(feature = "serde")]
    #[test]
    fn a_malformed_code_on_the_wire_is_rejected() {
        assert!(serde_json::from_str::<DiagnosticCode>("\"XX0001\"").is_err());
        assert_eq!(
            serde_json::from_str::<DiagnosticCode>("\"LB0042\"").unwrap(),
            build_code(42)
        );
    }
}
