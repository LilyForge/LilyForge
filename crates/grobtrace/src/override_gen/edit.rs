// SPDX-License-Identifier: MIT OR Apache-2.0

//! Lossless [`TextEdit`] generation, diffing, and [`OverrideProposal`] assembly.
//!
//! # Insertion points come from spans, never from text search
//!
//! Anchors begin at real grob source positions. For inclusive ranges, the current source CST
//! supplies the complete endpoint event (including chord duration and postfixes), never a raw
//! text search or an assumed context end. A representative end grob is required; arbitrary
//! moment-to-source resolution, reused music and ambiguous scopes are explicitly unsupported.

use groblens::manifest::GrobId;
use groblens::sourcemap::GrobSourceMap;
use lilycore::span::{Span, TextSize};
use lilycore::text::{Text, TextEdit, TextEdits};
use lilyparse::builtins::BuiltinDb;
use lilyparse::semantic::ContextTree;
use lilyparse::syntax::{SyntaxElement, SyntaxKind, SyntaxNode};

use super::intent::{DesiredValue, EditIntent, OverrideRequest};
use super::select::{self, OverrideForm, SelectError};

/// Where to insert the generated statement(s) — resolved once, from real spans, before any text
/// is produced.
#[derive(Debug, Clone, Copy)]
pub struct InsertionAnchor {
    /// Where the `\tweak`/`\override` statement itself goes: immediately before this span.
    pub statement_at: Span,
    /// A zero-width insertion after the entire last included event and its postfixes,
    /// before the next musical event; for [`EditIntent::Range`] only.
    pub revert_at: Option<Span>,
}

impl InsertionAnchor {
    /// Resolve an anchor for `request`, using only spans already known to
    /// [`groblens::sourcemap::GrobSourceMap`]. For a range use [`Self::resolve_in_source`]:
    /// point-click spans alone cannot establish the end of an inclusive event. The context-tree
    /// argument is retained for source compatibility.
    ///
    /// # Errors
    ///
    /// [`OverrideError::NoInsertionContext`] when the target grob has no known source attachment,
    /// or for any [`EditIntent::Range`] (source syntax is required).
    pub fn resolve(
        request: &OverrideRequest,
        source_map: &GrobSourceMap,
        context_tree: Option<&ContextTree>,
    ) -> Result<Self, OverrideError> {
        let statement_at = source_map
            .span_of(&request.grob)
            .ok_or(OverrideError::NoInsertionContext)?;

        // A point-click span is zero-width, before the event. Without source syntax it cannot
        // establish an inclusive endpoint. In particular, a context end is not a range end.
        let _ = context_tree;
        if matches!(request.intent, EditIntent::Range(_)) {
            return Err(OverrideError::NoInsertionContext);
        }
        Ok(Self {
            statement_at,
            revert_at: None,
        })
    }

    /// Resolve with the current source syntax. Ranges require two event anchors in one linear
    /// sequence and matching runtime context/moments. Unsupported or ambiguous music is refused.
    ///
    /// # Errors
    ///
    /// [`OverrideError::NoInsertionContext`] if an inclusive event boundary cannot be proved.
    pub fn resolve_in_source(
        request: &OverrideRequest,
        source_map: &GrobSourceMap,
        context_tree: Option<&ContextTree>,
        text: &str,
        db: &BuiltinDb,
    ) -> Result<Self, OverrideError> {
        let EditIntent::Range(range) = &request.intent else {
            return Self::resolve(request, source_map, context_tree);
        };
        let end = range
            .end_grob
            .as_ref()
            .ok_or(OverrideError::NoInsertionContext)?;
        if range.start > range.end
            || request.grob.moment != range.start
            || end.moment != range.end
            || request.grob.context_path != range.context_path
            || end.context_path != range.context_path
            || end.grob_type != request.grob.grob_type
            || request.grob.piece.is_some()
            || end.piece.is_some()
        {
            return Err(OverrideError::NoInsertionContext);
        }
        let start_at = source_map
            .span_of(&request.grob)
            .ok_or(OverrideError::NoInsertionContext)?;
        let end_at = source_map
            .span_of(end)
            .ok_or(OverrideError::NoInsertionContext)?;
        if start_at.file != end_at.file {
            return Err(OverrideError::AnchorInAnotherFile);
        }
        let text = Text::from_str(text).map_err(|_| OverrideError::NoInsertionContext)?;
        let parsed = lilyparse::parser::parse_with_builtins(&text, Some(db));
        if !parsed.errors().is_empty() {
            return Err(OverrideError::NoInsertionContext);
        }
        let root = parsed.syntax();
        let event_at = |at: Span| {
            root.descendants().find(|node| {
                matches!(node.kind(), SyntaxKind::NoteEvent | SyntaxKind::ChordEvent)
                    && node.text_range().contains(at.range.start())
            })
        };
        let start_node = event_at(start_at).ok_or(OverrideError::NoInsertionContext)?;
        let end_node = event_at(end_at).ok_or(OverrideError::NoInsertionContext)?;
        let sequence = start_node
            .parent()
            .ok_or(OverrideError::NoInsertionContext)?;
        if sequence.kind() != SyntaxKind::SequentialMusic
            || end_node
                .parent()
                .is_none_or(|p| p.text_range() != sequence.text_range())
            || start_node.text_range().start() > end_node.text_range().start()
        {
            return Err(OverrideError::NoInsertionContext);
        }
        // Repeats, assignments/reused music and arbitrary music functions can execute these
        // written events at other moments/contexts. Octave-mode wrappers preserve event order.
        let mut ancestor = sequence.parent();
        while let Some(node) = ancestor {
            if matches!(
                node.kind(),
                SyntaxKind::RepeatExpr | SyntaxKind::AlternativeExpr | SyntaxKind::Assignment
            ) || (node.kind() == SyntaxKind::MusicFunctionCall
                && !matches!(
                    node.first_token()
                        .as_ref()
                        .map(lilyparse::syntax::SyntaxToken::text),
                    Some("\\relative" | "\\absolute" | "\\fixed" | "\\transpose")
                ))
            {
                return Err(OverrideError::NoInsertionContext);
            }
            ancestor = node.parent();
        }
        for (node, id) in [(&start_node, &request.grob), (&end_node, end)] {
            if source_map
                .grobs_at(Span {
                    file: start_at.file,
                    range: node.text_range(),
                })
                .iter()
                .any(|other| {
                    other.grob_type == id.grob_type
                        && (other.context_path != id.context_path || other.moment != id.moment)
                })
            {
                return Err(OverrideError::NoInsertionContext);
            }
        }
        let boundary = after_range_event(&sequence, &start_node, &end_node)?;
        let start = start_node.text_range().start();
        Ok(Self {
            statement_at: Span::empty(start_at.file, start),
            revert_at: Some(Span::empty(start_at.file, boundary)),
        })
    }
}

/// The end of an event includes its postfix siblings, but never the next music item.
fn after_range_event(
    sequence: &SyntaxNode,
    start_node: &SyntaxNode,
    end_node: &SyntaxNode,
) -> Result<TextSize, OverrideError> {
    let start = start_node.text_range().start();
    let end_start = end_node.text_range().start();
    let mut boundary = end_node.text_range().end();
    let mut previous_node: Option<SyntaxNode> = None;
    for element in sequence.children_with_tokens() {
        let at = element.text_range();
        if at.end() <= start {
            if let SyntaxElement::Node(node) = element {
                previous_node = Some(node);
            }
            continue;
        }
        if at.start() == start
            && previous_node.as_ref().is_some_and(|node| {
                matches!(
                    node.kind(),
                    SyntaxKind::TweakStmt | SyntaxKind::OnceModifier
                )
            })
        {
            return Err(OverrideError::NoInsertionContext);
        }
        if at.start() <= end_start {
            // A scope-changing statement, nested music or unknown function inside the range
            // could defeat the requested effect or redirect its context.
            if !range_element_is_safe(&element) {
                return Err(OverrideError::NoInsertionContext);
            }
        } else {
            match &element {
                SyntaxElement::Node(node) if node.kind() == SyntaxKind::ScriptEvent => {
                    boundary = at.end();
                }
                SyntaxElement::Token(token)
                    if token.kind() == SyntaxKind::Punct
                        || token.kind() == SyntaxKind::Shorthand =>
                {
                    boundary = at.end();
                }
                SyntaxElement::Token(token) if is_trivia(token.kind()) => {}
                // These are valid next statements; insert before them, after all postfixes.
                SyntaxElement::Node(node)
                    if matches!(
                        node.kind(),
                        SyntaxKind::NoteEvent
                            | SyntaxKind::ChordEvent
                            | SyntaxKind::OverrideStmt
                            | SyntaxKind::RevertStmt
                            | SyntaxKind::OnceModifier
                            | SyntaxKind::TweakStmt
                            | SyntaxKind::SetStmt
                            | SyntaxKind::UnsetStmt
                    ) =>
                {
                    break
                }
                SyntaxElement::Token(token) if token.kind() == SyntaxKind::RBrace => break,
                _ => return Err(OverrideError::NoInsertionContext),
            }
        }
    }
    Ok(boundary)
}

fn is_trivia(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::Whitespace | SyntaxKind::LineComment | SyntaxKind::BlockComment
    )
}

fn range_element_is_safe(element: &SyntaxElement) -> bool {
    match element {
        SyntaxElement::Node(node) => matches!(
            node.kind(),
            SyntaxKind::NoteEvent | SyntaxKind::ChordEvent | SyntaxKind::ScriptEvent
        ),
        SyntaxElement::Token(token) => {
            is_trivia(token.kind())
                || matches!(token.kind(), SyntaxKind::Punct | SyntaxKind::Shorthand)
        }
    }
}

/// A proposal's selected mechanism, edits, and rationale — see the module documentation.
#[derive(Debug, Clone)]
pub struct OverrideProposal {
    /// The request this proposal answers.
    pub request: OverrideRequest,
    /// The mechanism selected.
    pub form: OverrideForm,
    /// The exact source edits.
    pub edits: TextEdits,
    /// The file the edits apply to.
    pub file: lilycore::id::FileId,
    /// A unified diff of the edits against the original text.
    pub diff: String,
    /// Why `form` was selected over the alternatives.
    pub rationale: String,
    /// Grobs this proposal explicitly does not intend to affect — checked by [`super::verify::verify`].
    pub protected_non_targets: Vec<GrobId>,
    /// Not run until [`super::verify::verify`] is called.
    pub verification: super::verify::VerificationState,
}

/// Why a proposal could not be generated.
#[derive(Debug, thiserror::Error)]
pub enum OverrideError {
    /// No safe insertion point could be identified — see [`InsertionAnchor::resolve`].
    #[error("cannot identify a safe insertion context for this grob")]
    NoInsertionContext,
    /// [`select::select_form`] refused.
    #[error(transparent)]
    Select(#[from] SelectError),
    /// The requested property is not a real grob property for this grob type.
    #[error("{grob_type} has no property {property:?}")]
    UnknownProperty {
        /// The grob type.
        grob_type: String,
        /// The property name.
        property: String,
    },
    /// The requested value's shape does not match the property's own type predicate.
    #[error("{property:?} expects a value matching `{predicate}`, not the given shape")]
    ValueShapeMismatch {
        /// The property name.
        property: String,
        /// The type predicate `BuiltinDb` records for it.
        predicate: String,
    },
    /// `request.source_revision` does not match the source's current revision.
    #[error("the requested edit's source revision is stale")]
    StaleRevision,
    /// The insertion point lies in another file than the one whose text was supplied — the grob
    /// was created by music in an `\include`d file. Its offsets mean nothing in this text.
    #[error("this grob's music is in another file than the one being edited")]
    AnchorInAnotherFile,
}

/// Everything [`propose`] needs.
#[derive(Debug)]
pub struct ProposalInput<'a> {
    /// The request.
    pub request: OverrideRequest,
    /// The version-matched builtin database, for property/value validation.
    pub builtin_db: &'a BuiltinDb,
    /// This build's grob source map.
    pub source_map: &'a GrobSourceMap,
    /// Optional static context tree, retained for caller compatibility. A context end alone
    /// cannot establish an inclusive range endpoint and is no longer used as a fallback.
    pub context_tree: Option<&'a ContextTree>,
    /// Whether the target grob has a stable, directed music-event attachment a `\tweak` could use
    /// — the caller's own answer (from the manifest's `cause` field / `GrobSourceMap`), since
    /// this crate does not re-derive causation here.
    pub tweak_legal: bool,
    /// The file being edited.
    pub file: lilycore::id::FileId,
    /// The file's current text, to validate `source_revision` against and to render the diff.
    pub current_text: String,
    /// A content-derived revision of `current_text`, compared against
    /// `request.source_revision`.
    pub current_revision: u64,
    /// Every other grob of the same type currently known, to record as protected non-targets for
    /// [`super::verify::verify`] — never inferred, always the caller's own already-queried list.
    pub adjacent_same_type: Vec<GrobId>,
}

/// Generate the smallest correct source edit for `input.request`.
///
/// Side-effect free: never touches the working tree. Applying an edit is the caller's decision and
/// the caller's act; this crate only proposes.
///
/// # Errors
///
/// See [`OverrideError`].
pub fn propose(input: ProposalInput<'_>) -> Result<OverrideProposal, OverrideError> {
    let ProposalInput {
        request,
        builtin_db,
        source_map,
        context_tree,
        tweak_legal,
        file,
        current_text,
        current_revision,
        adjacent_same_type,
    } = input;

    if request.source_revision != current_revision {
        return Err(OverrideError::StaleRevision);
    }

    let predicate = validate_property(builtin_db, &request)?;

    let form = select::select_form(&request.intent, tweak_legal)?;
    let rationale = select::rationale(form, &request.intent);

    // Check the file before interpreting any source offsets in the supplied text.
    if source_map
        .span_of(&request.grob)
        .is_some_and(|at| at.file != file)
    {
        return Err(OverrideError::AnchorInAnotherFile);
    }
    let anchor = InsertionAnchor::resolve_in_source(
        &request,
        source_map,
        context_tree,
        &current_text,
        builtin_db,
    )?;
    if anchor.statement_at.file != file || anchor.revert_at.is_some_and(|at| at.file != file) {
        return Err(OverrideError::AnchorInAnotherFile);
    }

    let statement = render_statement(form, &request, &predicate);
    let mut edit_list = vec![TextEdit::insertion(
        anchor.statement_at.range.start(),
        statement,
    )];
    if let (Some(revert_at), OverrideForm::ScopedOverride) = (anchor.revert_at, form) {
        let revert = format!("\n{}", render_revert(&request));
        edit_list.push(TextEdit::insertion(revert_at.range.start(), revert));
    }
    let edits = TextEdits::new(edit_list).map_err(|_| OverrideError::NoInsertionContext)?;

    let diff = unified_diff(&current_text, &edits, file);

    Ok(OverrideProposal {
        request,
        form,
        edits,
        file,
        diff,
        rationale,
        protected_non_targets: adjacent_same_type,
        verification: super::verify::VerificationState::NotRun,
    })
}

/// Check the property and the value's shape, answering the property's type predicate.
fn validate_property(
    builtin_db: &BuiltinDb,
    request: &OverrideRequest,
) -> Result<String, OverrideError> {
    let Some(property_name) = request.property_path.last() else {
        return Err(OverrideError::UnknownProperty {
            grob_type: request.grob.grob_type.clone(),
            property: String::new(),
        });
    };
    let Some(info) = builtin_db.grob_property(property_name) else {
        return Err(OverrideError::UnknownProperty {
            grob_type: request.grob.grob_type.clone(),
            property: property_name.clone(),
        });
    };
    if !value_matches_predicate(&request.desired_value, &info.type_predicate) {
        return Err(OverrideError::ValueShapeMismatch {
            property: property_name.clone(),
            predicate: info.type_predicate.clone(),
        });
    }
    Ok(info.type_predicate.clone())
}

/// A conservative, real (not fabricated) check against the handful of predicate names common
/// enough to name explicitly; an unrecognised predicate is accepted rather than refused — this
/// crate does not implement a general Scheme predicate evaluator, and a false refusal is worse
/// than an unchecked pass-through for a predicate outside this list.
fn value_matches_predicate(value: &DesiredValue, predicate: &str) -> bool {
    match predicate {
        "boolean?" => matches!(value, DesiredValue::Bool(_)),
        "number?" | "positive?" | "non-negative?" | "index?" => {
            matches!(value, DesiredValue::Number(_))
        }
        "string?" | "markup?" => matches!(value, DesiredValue::Str(_)),
        "symbol?" | "color?" | "direction?" => matches!(value, DesiredValue::Symbol(_)),
        "pair?" | "number-pair?" | "cheap-list?" => matches!(value, DesiredValue::Pair(..)),
        _ => true,
    }
}

/// The colours LilyPond defines as Scheme variables, the same fifteen in 2.24 and 2.26: `#red`
/// names one of them. Any other name is an unbound variable, and a fatal error.
const PREDEFINED_COLOURS: &[&str] = &[
    "black",
    "white",
    "red",
    "green",
    "blue",
    "cyan",
    "magenta",
    "yellow",
    "grey",
    "darkred",
    "darkgreen",
    "darkblue",
    "darkcyan",
    "darkmagenta",
    "darkyellow",
];

/// The value as LilyPond source for a property with type predicate `predicate`.
///
/// A colour named by a symbol is the one case where the plain rendering is wrong: `#'red` is the
/// *symbol* `red`, which `color?` does not accept — LilyPond takes it without a warning and draws
/// the grob in black. A predefined colour is written as its variable, `#red`, the way LilyPond
/// source usually reads; every other name goes through `x11-color`, which knows every X11 name on
/// every supported release.
fn render_value(value: &DesiredValue, predicate: &str) -> String {
    match value {
        DesiredValue::Symbol(name) if predicate == "color?" => {
            if PREDEFINED_COLOURS.contains(&name.as_str()) {
                format!("#{name}")
            } else {
                format!("#(x11-color '{name})")
            }
        }
        _ => value.render(),
    }
}

fn render_statement(form: OverrideForm, request: &OverrideRequest, predicate: &str) -> String {
    let path = request.property_path.join(".");
    let value = render_value(&request.desired_value, predicate);
    match form {
        OverrideForm::Tweak => format!("\\tweak {path} {value} "),
        OverrideForm::OnceOverride => {
            format!(
                "\\once \\override {}.{path} = {value} ",
                request.grob.grob_type
            )
        }
        OverrideForm::ScopedOverride => {
            format!(
                "\\temporary \\override {}.{path} = {value}\n",
                request.grob.grob_type
            )
        }
        OverrideForm::PersistentOverride => {
            format!("\\override {}.{path} = {value}\n", request.grob.grob_type)
        }
        OverrideForm::LayoutContext => format!(
            "\\layout {{ \\context {{ \\{} \\override {}.{path} = {value} }} }}\n",
            request
                .grob
                .context_path
                .first()
                .map_or("Score", |s| s.split('=').next().unwrap_or(s.as_str())),
            request.grob.grob_type,
        ),
    }
}

fn render_revert(request: &OverrideRequest) -> String {
    format!(
        "\\revert {}.{}\n",
        request.grob.grob_type,
        request.property_path.join(".")
    )
}

/// A small, hand-rolled unified-diff-shaped preview over `edits` — no third-party diff
/// dependency (`docs/DEPENDENCIES.md` records the reasoning: every edit this generator produces
/// is a pure insertion at a known offset, so which text is new is already known by construction,
/// with no need for a general diff algorithm to rediscover it).
///
/// Every original line is preserved unchanged; a line is marked `+` when any part of it falls
/// inside an inserted byte range, tracked directly while building the patched text — never by
/// comparing line *content*, which would misclassify a coincidentally repeated line.
fn unified_diff(original: &str, edits: &TextEdits, file: lilycore::id::FileId) -> String {
    use std::fmt::Write as _;
    let _ = file;
    let mut offset = 0usize;
    let mut patched = String::new();
    let mut inserted_ranges: Vec<(usize, usize)> = Vec::new();
    for edit in edits {
        let start: usize = edit.range.start().to_usize();
        let end: usize = edit.range.end().to_usize();
        patched.push_str(&original[offset..start.min(original.len())]);
        let insert_start = patched.len();
        patched.push_str(&edit.new_text);
        inserted_ranges.push((insert_start, patched.len()));
        offset = end.min(original.len());
    }
    patched.push_str(&original[offset.min(original.len())..]);

    let mut out = String::from("--- a/source\n+++ b/source\n");
    let original_line_count = original.lines().count().max(1);
    let patched_line_count = patched.lines().count().max(1);
    let _ = writeln!(
        out,
        "@@ -1,{original_line_count} +1,{patched_line_count} @@"
    );

    let mut cursor = 0usize;
    for line in patched.split_inclusive('\n') {
        let line_start = cursor;
        let line_end = cursor + line.len();
        cursor = line_end;
        let is_new = inserted_ranges
            .iter()
            .any(|&(s, e)| s < line_end && e > line_start);
        out.push(if is_new { '+' } else { ' ' });
        out.push_str(line.trim_end_matches('\n'));
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use groblens::manifest::ProbeMoment;
    use lilycore::id::FileId;
    use lilycore::span::{TextRange, TextSize};
    use lilyparse::builtins::BuiltinDbVersion;

    use super::*;

    const SCORE: &str = "\\include \"music.ily\"\n\\header { title = \"T\" }\n";

    fn db() -> &'static BuiltinDb {
        BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).expect("2.26.0 is embedded")
    }

    fn input(source_map: &GrobSourceMap, grob: GrobId, file: FileId) -> ProposalInput<'_> {
        ProposalInput {
            request: OverrideRequest {
                grob,
                property_path: vec!["color".to_owned()],
                desired_value: DesiredValue::Symbol("red".to_owned()),
                intent: EditIntent::SingleObject,
                source_revision: 0,
            },
            builtin_db: db(),
            source_map,
            context_tree: None,
            tweak_legal: true,
            file,
            current_text: SCORE.to_owned(),
            current_revision: 0,
            adjacent_same_type: Vec::new(),
        }
    }

    fn note_head() -> GrobId {
        GrobId {
            grob_type: "NoteHead".to_owned(),
            context_path: vec!["Voice".to_owned(), "Staff".to_owned(), "Score".to_owned()],
            moment: ProbeMoment::zero(),
            ordinal: 0,
            piece: None,
        }
    }

    /// The Override Generator report: a note in `music.ily`, proposed against the entry file's
    /// text, put a `\tweak` inside `\header` — its offset into `music.ily` landed on an unrelated
    /// spot in `score.ly`. Refused instead.
    #[test]
    fn an_anchor_in_another_file_is_refused_rather_than_misplaced() {
        let at = TextSize::from(30_u32);
        let music = FileId::from_raw(1);
        let source_map: GrobSourceMap = [(
            note_head(),
            Span {
                file: music,
                range: TextRange::empty(at),
            },
        )]
        .into_iter()
        .collect();

        let result = propose(input(&source_map, note_head(), FileId::from_raw(0)));
        assert!(
            matches!(result, Err(OverrideError::AnchorInAnotherFile)),
            "{result:?}"
        );

        // Against the file that holds the music, the same request is placed at the note.
        let proposal = propose(input(&source_map, note_head(), music)).expect("a proposal");
        assert_eq!(proposal.file, music);
        let edit = proposal.edits.iter().next().expect("one edit");
        assert_eq!(edit.range, TextRange::empty(at));
    }

    /// The report after applying: the note stayed black. `\tweak color #'red` sets the symbol
    /// `red`, which LilyPond ignores without a warning; a colour name must become a colour.
    #[test]
    fn a_colour_named_by_a_symbol_is_written_as_that_colour() {
        let at = TextSize::from(30_u32);
        let file = FileId::from_raw(0);
        let source_map: GrobSourceMap = [(
            note_head(),
            Span {
                file,
                range: TextRange::empty(at),
            },
        )]
        .into_iter()
        .collect();

        let proposal = propose(input(&source_map, note_head(), file)).expect("a proposal");
        let edit = proposal.edits.iter().next().expect("one edit");
        assert_eq!(edit.new_text, "\\tweak color #red ");

        // A name LilyPond has no variable for would be a fatal unbound variable as `#orange`.
        assert_eq!(
            render_value(&DesiredValue::Symbol("orange".to_owned()), "color?"),
            "#(x11-color 'orange)"
        );

        // A property that really takes a symbol keeps the plain rendering.
        assert_eq!(
            render_value(&DesiredValue::Symbol("up".to_owned()), "ly:dir?"),
            "#'up"
        );
    }

    fn range_fixture(text: &str) -> (OverrideRequest, GrobSourceMap) {
        let start = note_head();
        let end = GrobId {
            moment: ProbeMoment {
                main: num_rational::Ratio::new(1, 4),
                ..ProbeMoment::zero()
            },
            ..start.clone()
        };
        let file = FileId::from_raw(0);
        let map = [
            (
                start.clone(),
                Span::empty(
                    file,
                    TextSize::from_usize(text.find("c4").unwrap()).unwrap(),
                ),
            ),
            (
                end.clone(),
                Span::empty(
                    file,
                    TextSize::from_usize(text.find("d4").unwrap()).unwrap(),
                ),
            ),
        ]
        .into_iter()
        .collect();
        let request = OverrideRequest {
            grob: start.clone(),
            property_path: vec!["font-size".into()],
            desired_value: DesiredValue::Number(3.0),
            source_revision: 0,
            intent: EditIntent::Range(super::super::intent::MomentRange {
                start: start.moment,
                end: end.moment,
                context_path: start.context_path.clone(),
                end_grob: Some(end),
            }),
        };
        (request, map)
    }

    #[test]
    fn inclusive_range_requires_source_syntax_and_an_exact_endpoint() {
        let text = "\\new Staff { c4 d4 e4 }";
        let (mut request, map) = range_fixture(text);
        assert!(InsertionAnchor::resolve(&request, &map, None).is_err());
        let parsed =
            lilyparse::parser::parse_with_builtins(&Text::from_str(text).unwrap(), Some(db()));
        let contexts = ContextTree::build(&parsed.syntax(), db());
        let EditIntent::Range(range) = &mut request.intent else {
            unreachable!()
        };
        range.end_grob = None;
        // Even a known context end must not silently extend a finite range to later notes.
        assert!(
            InsertionAnchor::resolve_in_source(&request, &map, Some(&contexts), text, db())
                .is_err()
        );
    }

    #[test]
    fn ambiguous_or_scope_changing_ranges_are_refused() {
        for text in [
            "{ c4 { d4 } e4 }",
            "{ c4 \\override NoteHead.font-size = #1 d4 e4 }",
            "{ \\once \\override NoteHead.font-size = #1 c4 d4 e4 }",
            "{ \\tweak font-size #1 c4 d4 e4 }",
            "music = { c4 d4 } \\music \\music",
            "\\repeat unfold 2 { c4 d4 }",
            "{ c4 d4 \\unknown e4 }",
            "{ c4 d4",
            "\\grace { c4 d4 }",
        ] {
            let (request, map) = range_fixture(text);
            assert!(
                matches!(
                    InsertionAnchor::resolve_in_source(&request, &map, None, text, db()),
                    Err(OverrideError::NoInsertionContext)
                ),
                "{text}"
            );
        }
    }

    #[test]
    fn range_context_moments_and_source_order_must_agree() {
        let text = "{ c4 d4 e4 }";
        for change in 0..4 {
            let (mut request, map) = range_fixture(text);
            let EditIntent::Range(range) = &mut request.intent else {
                unreachable!()
            };
            match change {
                0 => range.context_path = vec!["Voice=other".into()],
                1 => range.end = ProbeMoment::zero(),
                2 => range.start = range.end,
                _ => range.end_grob.as_mut().unwrap().context_path = vec!["Staff=other".into()],
            }
            assert!(InsertionAnchor::resolve_in_source(&request, &map, None, text, db()).is_err());
        }
        let text = "{ d4 c4 e4 }";
        let (request, map) = range_fixture(text);
        assert!(InsertionAnchor::resolve_in_source(&request, &map, None, text, db()).is_err());
    }

    #[test]
    fn a_reused_source_anchor_is_refused() {
        let text = "{ c4 d4 e4 }";
        let (request, map) = range_fixture(text);
        let mut reused = request.grob.clone();
        reused.moment.main = num_rational::Ratio::new(1, 1);
        let mut entries = vec![(reused, map.span_of(&request.grob).unwrap())];
        entries.push((request.grob.clone(), map.span_of(&request.grob).unwrap()));
        let EditIntent::Range(range) = &request.intent else {
            unreachable!()
        };
        let end = range.end_grob.as_ref().unwrap();
        entries.push((end.clone(), map.span_of(end).unwrap()));
        let map = entries.into_iter().collect();
        assert!(InsertionAnchor::resolve_in_source(&request, &map, None, text, db()).is_err());
    }
}
