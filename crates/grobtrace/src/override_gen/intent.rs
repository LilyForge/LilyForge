// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`OverrideRequest`] and the explicit semantic reach a caller states for it.

use groblens::manifest::{GrobId, ProbeMoment};

/// A value the Override Generator can render as valid LilyPond/Scheme source, and only these
/// shapes — never an arbitrary string spliced into the source unchecked.
#[derive(Debug, Clone, PartialEq)]
pub enum DesiredValue {
    /// `##t`/`##f`.
    Bool(bool),
    /// A numeric literal.
    Number(f64),
    /// `#'symbol`.
    Symbol(String),
    /// `#"string"`.
    Str(String),
    /// `#(cons A B)`.
    Pair(Box<DesiredValue>, Box<DesiredValue>),
}

impl DesiredValue {
    /// Render as the Scheme literal LilyPond source would use after a grob property, e.g.
    /// `\override NoteHead.color = #red` uses a symbol/procedure the caller already resolved —
    /// this renders the *value* half only, always as an explicit `#`-prefixed Scheme literal
    /// rather than a bare LilyPond pitch/duration token, which keeps rendering total and
    /// unambiguous regardless of property.
    #[must_use]
    pub fn render(&self) -> String {
        match self {
            Self::Bool(true) => "##t".to_owned(),
            Self::Bool(false) => "##f".to_owned(),
            Self::Number(n) => format!("#{n}"),
            Self::Symbol(s) => format!("#'{s}"),
            Self::Str(s) => format!("#{s:?}"),
            Self::Pair(a, b) => format!("#(cons {} {})", a.render_bare(), b.render_bare()),
        }
    }

    /// The same value without the leading `#` — for nesting inside another `#(...)` form.
    fn render_bare(&self) -> String {
        match self {
            Self::Bool(true) => "#t".to_owned(),
            Self::Bool(false) => "#f".to_owned(),
            Self::Number(n) => n.to_string(),
            Self::Symbol(s) => format!("'{s}"),
            Self::Str(s) => format!("{s:?}"),
            Self::Pair(a, b) => format!("(cons {} {})", a.render_bare(), b.render_bare()),
        }
    }
}

/// An inclusive moment range, and the context it is scoped to — [`EditIntent::Range`]'s payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MomentRange {
    /// The range's first moment, inclusive.
    pub start: ProbeMoment,
    /// The range's last moment, inclusive.
    pub end: ProbeMoment,
    /// Which runtime context path the range applies to — a `\revert` is only correctly placed
    /// inside the same context the `\override` was.
    pub context_path: Vec<String>,
    /// A representative grob at exactly `end`, in `context_path` (typically identified via
    /// `groblens::query::at_moment`). Kept optional for caller compatibility, but generation
    /// refuses `None`: an enclosing context end is not a substitute for a finite range end.
    /// The source parser places `\revert` after the complete event, including its postfixes.
    pub end_grob: Option<GrobId>,
}

/// The caller-stated semantic reach of a requested change. The generator never infers this from a
/// single clicked grob, because one click cannot say whether the user meant this note, this voice
/// or the whole score.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditIntent {
    /// One tweakable music object.
    SingleObject,
    /// One grob occurrence at one musical moment.
    SingleMoment,
    /// An explicit finite range.
    Range(MomentRange),
    /// The remainder of a context, from this point to its end.
    ContextRemainder,
    /// A score-wide or context-definition change (`\layout { \context { ... } }`).
    ContextDefinition,
}

/// A request to change one property of one grob's rendering.
#[derive(Debug, Clone, PartialEq)]
pub struct OverrideRequest {
    /// The target grob.
    pub grob: GrobId,
    /// The property path to change.
    pub property_path: Vec<String>,
    /// The value it should take.
    pub desired_value: DesiredValue,
    /// How far the change should reach.
    pub intent: EditIntent,
    /// A content-derived marker of the source revision this request was built against — checked at
    /// proposal time against the *current* source so a proposal is refused rather than applied
    /// against source that has since changed underneath it.
    pub source_revision: u64,
}
