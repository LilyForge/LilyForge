// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`reparse`]: reuse the syntax tree's green-tree interning to redo only the smallest subtree an
//! edit actually touches.
//!
//! # The algorithm, precisely
//!
//! 1. Apply `edits` to `old_text` via [`Text::apply`], getting the new text and the
//!    [`OffsetMap`] that moves old positions forward.
//! 2. Compute `combined_range`: the smallest [`TextRange`], in **old** coordinates, covering
//!    every edit (`TextEdits`'s own invariant — sorted, non-overlapping — makes this just the
//!    first edit's start to the last edit's end).
//! 3. Descend from the root, at each step choosing the child **node** whose old range fully
//!    contains `combined_range` — via [`SyntaxNode::children_with_tokens`], not
//!    [`SyntaxNode::children`], so the *index* recorded at each level is the true position in the
//!    green children array the eventual splice needs. Descent only continues through a node kind
//!    this crate knows how to reenter standalone (see [`descendable_children_entry`]); reaching a
//!    kind it does not (a `\markup`/`\lyricmode`/`\chordmode`/`\figuremode`/`\drummode`/embedded
//!    Scheme container, or a `\score`/`\book`/`\bookpart`/`\header`/`\layout`/`\paper`/`\midi`
//!    body) stops descent there — reparsing one of those wholesale when an edit lands inside it
//!    is still far cheaper than a whole-file reparse, and, critically, is still *correct*: none of
//!    them can be reentered from a fresh ambient lexer mode without first proving what mode a
//!    fresh lexer should start in, which is exactly the hazard `crate::parser::reentry`'s module
//!    documentation explains.
//! 4. From the deepest candidate found, try a *reentrant* reparse of just its own text (mapped
//!    through the edit) via [`crate::parser::reentry::reparse_one`]. Validate the attempt against
//!    the mode-boundary-escalation hazard (this module's *Escalation* section); on success, splice
//!    the new green subtree into the old tree, reusing every untouched sibling's [`GreenChild`] by
//!    identity (`Clone` on a [`GreenNode`]/[`GreenToken`] is an `Arc` clone — see
//!    `crate::syntax::green`'s module documentation), and rebuild every ancestor on the path back
//!    to the root. On failure, retry one level shallower (the immediate parent, reparsed
//!    wholesale), and so on.
//! 5. If even the shallowest candidate (a direct top-level construct) fails validation — or no
//!    candidate was found at all, because the edit spans more than one top-level construct or lands
//!    in the trivia between them — fall back to [`crate::parser::parse`] on the whole new text.
//!    This is the "always correct" guarantee: escalation has a bottom, and the bottom is a full,
//!    from-scratch parse.
//!
//! # Escalation: what "the reentrant attempt cannot be trusted" means here
//!
//! Three cheap, independent checks, each catching a distinct way an edit can make the old node's
//! *assumed* boundary wrong for the *new* text:
//!
//! - **Exact consumption.** The reentrant parse must consume every byte it was given — checked by
//!   comparing the resulting node's `text_range().end()` against the given text's own length.
//!   Falling short means the dispatcher stopped early (an inserted token this construct's own
//!   grammar does not accept immediately after it — `crate::parser::recovery::Parser::at_top_level_sync`
//!   desynchronising inside what should have been self-contained content, most concretely), which
//!   means content just past the assumed boundary needs to be re-attributed, not silently dropped.
//! - **No trailing unterminated trivia.** The resulting subtree's last token must not be one of
//!   the lexer's "unterminated"/error-shaped kinds (`UnterminatedString`,
//!   `UnterminatedBlockComment`, `UnterminatedSchemeString`, `UnterminatedSchemeBlockComment`,
//!   `UnrecognizedSchemeExtendedSymbol`, the catch-all `Error`). Any of these means a comment or
//!   string that used to terminate cleanly inside the old boundary no longer does — in the real,
//!   whole-file text it may swallow far more than what was extracted, which this bounded reentrant
//!   attempt cannot see for itself.
//! - **Mode depth returns to the base frame.** [`crate::parser::reentry::ReentryAttempt::ended_at_base_depth`]
//!   — an embedded Scheme region (`#(`/`$(`/`#{ … #}`) opened but never closed within the given
//!   text. Comments and strings are resolved within a single lexer call regardless of termination
//!   success (`crate::lexer`'s own documentation), so they never move the mode stack; Scheme
//!   regions are exactly the case this third check exists for.
//!
//! Any failed check discards the attempt and widens to the parent — never partially applies it.

use lilycore::span::{TextRange, TextSize};
use lilycore::text::{OffsetMap, Text, TextEdits};

use crate::parser::reentry::{self, ReentryPoint};
use crate::parser::{parse, Parse, SyntaxError};
use crate::syntax::green::{GreenChild, GreenNode};
use crate::syntax::{SyntaxElement, SyntaxKind, SyntaxNode};

/// Reparses `old_text` incrementally after `edits`, reusing every green subtree the edits do not
/// touch. Structurally indistinguishable from `parse(&new_text)` for any `edits` — see
/// `tests/differential_incremental.rs` for the randomised proof — while reallocating only the path
/// from the smallest affected node back to the root.
///
/// # Examples
///
/// An edit far from a subtree leaves that subtree's own green allocation untouched — reused by
/// `Arc` identity, not merely by structural equality (`crate::syntax::green::GreenNode`'s own
/// `PartialEq`, per ADR-0001):
///
/// ```
/// use lilycore::span::{TextRange, TextSize};
/// use lilycore::text::{Text, TextEdit, TextEdits};
/// use lilyparse::incremental::reparse;
/// use lilyparse::parser::parse;
///
/// let old_text = Text::from_str("music = { c4 d4 e4 }\n\\score { \\music }\n")?;
/// let old_parse = parse(&old_text);
///
/// // Edit deep inside `music`'s own value; `\score` never changes.
/// let edits = TextEdits::new(vec![TextEdit::new(
///     TextRange::new(TextSize::new(17), TextSize::new(17))?,
///     " f4",
/// )])?;
/// let new_parse = reparse(&old_parse, &old_text, &edits);
///
/// let old_score = &old_parse.top_level()[1];
/// let new_score = &new_parse.top_level()[1];
/// assert_eq!(old_score.green(), new_score.green(), "the untouched `\\score` keeps its allocation");
/// # Ok::<_, lilycore::error::CoreError>(())
/// ```
///
/// # Never fails
///
/// Always returns a `Parse`, exactly like [`crate::parser::parse`] itself. If `edits` do not
/// actually apply to `old_text` (out of bounds, off a UTF-8 boundary — a caller error
/// [`TextEdits::new`] cannot catch without seeing `old_text`, since that validates only internal
/// consistency between edits, never applicability to one particular document), `reparse`
/// conservatively returns `old`'s own tree, structurally reused wholesale, rather than guessing at
/// a text that does not exist. `crate::db::AnalysisHost::apply_edit` is the fallible entry point
/// that calls [`Text::apply`] itself and reports this case as a real `HostError` *before* ever
/// reaching this function; a caller going through `AnalysisHost` never observes this fallback.
///
/// # Logging
///
/// Emits exactly one `tracing::debug!` event per call, at the point the outcome is known: which
/// node (if any) was reentered, how far the candidate chain had to escalate before something
/// validated (see this module's *Escalation* section), and the call's elapsed time. Never traces
/// inside `crate::parser::reentry::reparse_one` or [`crate::parser::parse`] themselves — those
/// reach into the lexer's and parser's own hot inner loops, which this module's documentation (and
/// theirs) keeps free of `tracing` calls.
#[must_use]
pub fn reparse(old: &Parse, old_text: &Text, edits: &TextEdits) -> Parse {
    let start = std::time::Instant::now();
    if edits.is_empty() {
        tracing::debug!(target: "reparse", outcome = "no_op", elapsed = ?start.elapsed());
        return reentry::parse_from_parts(old.syntax().green().clone(), old.errors().to_vec());
    }
    let Ok((new_text, offset_map)) = old_text.apply(edits) else {
        tracing::debug!(target: "reparse", outcome = "edits_did_not_apply", elapsed = ?start.elapsed());
        return reentry::parse_from_parts(old.syntax().green().clone(), old.errors().to_vec());
    };
    let Some(combined_old_range) = combined_range(edits) else {
        tracing::debug!(target: "reparse", outcome = "full", reason = "no_combined_range", elapsed = ?start.elapsed());
        return parse(&new_text);
    };
    if let Some((result, target_kind, level, candidate_count)) =
        try_incrementally(old, &new_text, &offset_map, combined_old_range)
    {
        tracing::debug!(
            target: "reparse",
            outcome = "incremental",
            node = ?target_kind,
            escalated = (level + 1 < candidate_count),
            level,
            candidate_count,
            elapsed = ?start.elapsed(),
        );
        return result;
    }
    tracing::debug!(target: "reparse", outcome = "full", reason = "no_candidate_validated", elapsed = ?start.elapsed());
    parse(&new_text)
}

/// The smallest old-coordinate [`TextRange`] covering every edit — sound because
/// [`TextEdits::new`] already sorts by `(start, end)` and rejects overlap, so the first edit has
/// the minimum start and the last has the maximum end.
fn combined_range(edits: &TextEdits) -> Option<TextRange> {
    let first = edits.iter().next()?;
    let last = edits.iter().last()?;
    TextRange::new(first.range.start(), last.range.end()).ok()
}

/// One node reachable by descent: the node itself, how to reenter the grammar to reparse it
/// standalone, and its index in its parent's green children array (nodes and tokens alike, so it
/// is a true splice position, not merely a position among sibling nodes).
struct Candidate {
    node: SyntaxNode,
    entry: ReentryPoint,
    parent_index: usize,
}

/// Which [`ReentryPoint`] correctly reparses a direct child of a node of `kind`, or `None` if this
/// crate does not reenter `kind`'s children standalone — see this module's documentation for
/// exactly which kinds those are and why.
fn descendable_children_entry(kind: SyntaxKind) -> Option<ReentryPoint> {
    match kind {
        SyntaxKind::SourceFile => Some(ReentryPoint::TopLevelItem),
        SyntaxKind::SequentialMusic
        | SyntaxKind::SimultaneousMusic
        | SyntaxKind::RepeatExpr
        | SyntaxKind::AlternativeExpr
        | SyntaxKind::TupletExpr
        | SyntaxKind::NewContextExpr => Some(ReentryPoint::MusicItem),
        // `Assignment`'s only possible node-shaped child is its own value (the identifier and `=`
        // are tokens, never nodes, so `find_containing_child` can only ever land on the value) —
        // reentering there via `crate::parser::structure::Parser::parse_value`'s own dispatch
        // rather than stopping at the whole `Assignment` is what lets a `SequentialMusic`/
        // `SimultaneousMusic`/`MarkupExpr`/`SchemeExpr` value join the same candidate chain
        // (and therefore the same cascade/ancestor safety checks) as any other container.
        SyntaxKind::Assignment => Some(ReentryPoint::Value),
        _ => None,
    }
}

/// The first direct child **node** of `parent` whose old range fully contains `range`, paired
/// with its index among `parent`'s green children (nodes and tokens together).
///
/// A pure insertion (`range` empty) sitting exactly at a child's own start boundary is
/// deliberately **not** treated as contained by that child, even though [`TextRange::contains_range`]
/// says it is: [`OffsetMap`]'s own documented rule maps an insertion point to *after* the inserted
/// text (`crate::incremental::reparse`'s module documentation notwithstanding, this is
/// `lilycore::text::OffsetMap`'s convention, not this crate's), so mapping this child's own
/// `old_range.start()` through it would land *past* the very text this function is deciding to
/// attribute to the child — silently excluding it from the extraction in [`try_splice_at_level`].
/// Insertion at a node's own *end* boundary has no such problem (mapping `old_range.end()` lands
/// after the insertion too, which is exactly where this function wants the node's new end to
/// reach), so only the start side needs the exception.
fn find_containing_child(parent: &SyntaxNode, range: TextRange) -> Option<(usize, SyntaxNode)> {
    for (index, element) in parent.children_with_tokens().enumerate() {
        if let SyntaxElement::Node(node) = element {
            let node_range = node.text_range();
            let pure_insertion_at_own_start =
                range.is_empty() && range.start() == node_range.start();
            if !pure_insertion_at_own_start && node_range.contains_range(range) {
                return Some((index, node));
            }
        }
    }
    None
}

/// On success: the spliced [`Parse`], the [`SyntaxKind`] of the node that was actually reentered,
/// its index (`level`) into the candidate chain, and the chain's total length — everything
/// [`reparse`]'s single outcome log needs to report which node was targeted and how far escalation
/// went, without this function doing any tracing of its own.
fn try_incrementally(
    old: &Parse,
    new_text: &Text,
    offset_map: &OffsetMap,
    combined_old_range: TextRange,
) -> Option<(Parse, SyntaxKind, usize, usize)> {
    let root = old.syntax();
    let root_green = root.green().clone();

    let mut candidates: Vec<Candidate> = Vec::new();
    let mut parent = root.clone();
    loop {
        let Some(entry) = descendable_children_entry(parent.kind()) else {
            break;
        };
        let Some((index, child)) = find_containing_child(&parent, combined_old_range) else {
            break;
        };
        candidates.push(Candidate {
            node: child.clone(),
            entry,
            parent_index: index,
        });
        parent = child;
    }

    let candidate_count = candidates.len();
    for level in (0..candidate_count).rev() {
        if let Some(spliced) = try_splice_at_level(
            old,
            &candidates,
            level,
            &root,
            &root_green,
            new_text,
            offset_map,
        ) {
            let (new_root_green, sub_errors, old_target_range, new_target_range) = spliced;
            let errors = rebuild_errors(
                old,
                &sub_errors,
                old_target_range,
                new_target_range,
                offset_map,
                &candidates[level].node,
            );
            let parse = reentry::parse_from_parts(new_root_green, errors);
            return Some((parse, candidates[level].node.kind(), level, candidate_count));
        }
    }
    None
}

/// Attempts a reentrant reparse of `candidates[level]` and, if it validates, splices it in and
/// rebuilds every ancestor up to the root. Returns the new root green tree, the reentrant
/// sub-parse's own errors (still in sub-text-relative coordinates), and the target's old and new
/// (mapped) ranges — everything [`try_incrementally`] needs to finish reconstructing the error
/// list without redoing this work.
#[allow(clippy::type_complexity)]
fn try_splice_at_level(
    old: &Parse,
    candidates: &[Candidate],
    level: usize,
    old_root: &SyntaxNode,
    root_green: &GreenNode,
    new_text: &Text,
    offset_map: &OffsetMap,
) -> Option<(GreenNode, Vec<SyntaxError>, TextRange, TextRange)> {
    let target = &candidates[level].node;
    let old_range = target.text_range();
    let new_range = offset_map.map_range(old_range);
    let assumed_len = new_range.len().to_usize();
    let parent = if level == 0 {
        old_root.clone()
    } else {
        candidates[level - 1].node.clone()
    };

    // A "cascade" hazard: when several nested unclosed constructs all give up at the same final
    // position (an inner one fails to close, so every ancestor around it fails too, each
    // recording its *own* `unclosed` diagnostic at that same coordinate), reparsing only `target`
    // can tell whether *target's own* diagnosis still holds, but has no way to know whether an
    // ancestor beyond it — one this splice does not touch — would *also* still be unclosed after
    // the edit. `crate::incremental::reparse`'s error-reconciliation can only safely discard-and-
    // regenerate the one diagnostic that is unambiguously target's own; more than one old
    // `unclosed`-shaped error sharing this exact position is the signal that ambiguity exists, so
    // this attempt is not trusted — escalating to a shallower candidate (whose own reparse *would*
    // cover the ancestor in question) is the safe response, right down to a full reparse if no
    // level resolves it.
    let cascaded_unclosed_count = old
        .errors()
        .iter()
        .filter(|error| {
            error.message.contains("to close this construct")
                && error.range.start() == old_range.end()
        })
        .count();
    if cascaded_unclosed_count > 1 {
        return None;
    }

    // The other half of the same hazard: an *ancestor* beyond `target` can independently share
    // `target`'s own old end — not as a dedup artifact this time, but because that ancestor's own
    // closing delimiter is, and remains, simply absent regardless of anything happening inside
    // `target`. A `SequentialMusic`'s missing `'}'` does not depend on whether a `SchemeExpr`
    // nested somewhere inside it happens to close cleanly after this edit; reparsing only
    // `target` can never re-determine that ancestor's status, so if one exists at this exact
    // position, this splice cannot be trusted to have the complete picture — escalating to a
    // shallower candidate, whose own reparse *would* cover that ancestor, is the safe response.
    let ancestor_shares_this_end = candidates[..level]
        .iter()
        .any(|ancestor| ancestor.node.text_range().end() == old_range.end());
    if ancestor_shares_this_end {
        return None;
    }

    // A third shape of the same hazard, sideways rather than up or down: a *preceding sibling*
    // that is itself cascading-unclosed can be relying on target's own old content to eventually
    // desynchronise it (`crate::parser::recovery::Parser::at_top_level_sync` matching a keyword
    // this target starts with, most concretely — `\score` recognised as a sync token, `\s` after
    // an edit truncates it, not recognised). Editing target can make that no longer true, which
    // un-syncs the sibling and lets it swallow straight through where target used to begin —
    // turning what were two top-level constructs into one. Reparsing only `target` cannot detect
    // this either, so any earlier sibling in the same parent whose own old end coincides with an
    // `unclosed`-shaped diagnostic is the same "not safe to trust this splice" signal as above.
    let preceding_sibling_is_cascading_unclosed = parent
        .children()
        .take_while(|sibling| sibling.text_range().start() < old_range.start())
        .any(|sibling| {
            let sibling_end = sibling.text_range().end();
            old.errors().iter().any(|error| {
                error.message.contains("to close this construct")
                    && error.range.start() == sibling_end
            })
        });
    if preceding_sibling_is_cascading_unclosed {
        return None;
    }

    // A construct that closed cleanly in the old text can become *unclosed* by the edit — and an
    // unclosed construct's own recovery (`crate::parser::recovery::Parser::unclosed`) keeps
    // calling `skip_trivia` right up to the real end of input, swallowing trailing trivia (and,
    // if genuinely unbounded, further siblings) that `old_range` — computed *before* the edit,
    // when this same trivia belonged to the *parent* instead — never included. Extracting exactly
    // `new_range` would hide this: bounded to that length, the reentrant parse would look like it
    // closed cleanly right at the boundary this function already assumed, when a real whole-file
    // parse would not have stopped there at all. Extracting a wider, *cushioned* window — out to
    // the end of the enclosing scope this candidate was found in — gives a construct that
    // genuinely needs more room the room to prove it, so the length check below can catch it
    // instead of being fooled by its own assumption.
    //
    // The immediate parent's own old end is not always wide enough: when the target is its
    // parent's *last* piece of content (the overwhelmingly common case — a construct's body is
    // usually the last thing before its own closing delimiter), the parent's end coincides
    // exactly with the target's own end, and mapping it gives no extra room at all. Walk up
    // through ancestors — grandparent, great-grandparent, and so on — until finding one whose old
    // end genuinely extends past the target's, or run out and use the whole document's end. This
    // stays bounded by tree depth, never by document size: it is a handful of extra comparisons,
    // not a wider scan of the text itself.
    let mut probe_level = level;
    let enclosing_old_end = loop {
        let ancestor_old_end = if probe_level == 0 {
            old_root.text_range().end()
        } else {
            candidates[probe_level - 1].node.text_range().end()
        };
        if ancestor_old_end > old_range.end() || probe_level == 0 {
            break ancestor_old_end;
        }
        probe_level -= 1;
    };
    let cushion_end = offset_map.map(enclosing_old_end);
    let cushioned_range =
        TextRange::new(new_range.start(), cushion_end.max(new_range.end())).ok()?;
    let cushioned_source = extract_range(new_text, cushioned_range);
    let cushioned_text = Text::from_str(&cushioned_source).ok()?;

    // A validly-scoped target's own range never *starts* with trivia in a well-formed tree — every
    // grammar production calls `skip_trivia` before `start_node`, which is precisely what attaches
    // leading trivia to the *enclosing* node instead (`crate::parser::reentry`'s own module
    // documentation). If the edit's replacement text happens to begin with whitespace or a comment
    // right at this boundary, the reentrant dispatcher below would see that trivia with no frame
    // open yet to receive it and silently drop it (`crate::syntax::builder::TreeBuilder::push_child`'s
    // documented behaviour for an unattached token) — which can make the resulting node's length
    // *coincidentally* equal `assumed_len` by sheer accident of the dropped byte count, passing the
    // check below for entirely the wrong reason. Rejecting a leading-trivia boundary up front,
    // before ever invoking the dispatcher, closes that hole: it means this candidate's assumed
    // start is no longer where a real construct begins, so escalating to the parent (which starts
    // earlier, before this trivia) is the only correct move anyway.
    if starts_with_trivia(&cushioned_text) {
        return None;
    }

    // Two hazards live at the *preceding* sibling's own boundary, not target's:
    //
    // - Maximal munch: the lexer's `CommandWord`/`Word` scanning is greedy
    //   (`crate::lexer::mod`'s `scan_command_or_shorthand`/word scanning consume every
    //   word-continuing character available), so an edit can change how the token immediately
    //   before this target gets lexed, by giving it new word-continuing characters to swallow.
    // - Adjacency-sensitivity: several grammar productions decide their own shape from whether
    //   *no* trivia separates them from whatever follows
    //   (`crate::parser::driver::Parser::immediately_adjacent` — a postfix event's payload, a
    //   chord pitch's string number, a duration's augmentation dots and multiplier, a chord-mode
    //   modifier chain). An edit that adds or removes the trivia sitting between the preceding
    //   sibling and this target changes *that sibling's own* parse, which this splice — reentering
    //   only at target's own start — has no way to redo.
    //
    // Both are checked from the *old* tree's real structure, not assumed: find the actual
    // preceding element (`crate::syntax::SyntaxNode::children_with_tokens`, so trivia is visible
    // as its own element rather than silently skipped), not merely "the previous entry" —
    // `is_none()` (target is its parent's first child) means there is no preceding context to
    // threaten at all.
    if !preceding_context_is_stable(&parent, target, new_text, offset_map, new_range.start()) {
        return None;
    }

    let attempt = reentry::reparse_one(&cushioned_text, candidates[level].entry);
    if !attempt.ended_at_base_depth {
        return None;
    }
    let sub_root = attempt.parse.syntax();
    if is_unspliceable_root_kind(sub_root.kind()) {
        return None;
    }
    if sub_root.text_range().end().to_usize() != assumed_len {
        return None;
    }
    if sub_root
        .last_token()
        .is_some_and(|token| is_unterminated_or_error_kind(token.kind()))
    {
        return None;
    }

    let mut replacement = sub_root.green().clone();
    for i in (0..=level).rev() {
        let parent_green = if i == 0 {
            root_green.clone()
        } else {
            candidates[i - 1].node.green().clone()
        };
        replacement = replace_child_at(
            &parent_green,
            candidates[i].parent_index,
            GreenChild::Node(replacement),
        );
    }

    Some((
        replacement,
        attempt.parse.errors().to_vec(),
        old_range,
        new_range,
    ))
}

/// Replaces the child at `index` in `parent`'s green children array with `new_child`, reusing every
/// other child exactly as-is — an `Arc` clone, per [`GreenNode`]/[`GreenToken`]'s own `Clone` impl,
/// which is the whole of what gives an untouched sibling the identity the interning-identity test
/// checks for.
fn replace_child_at(parent: &GreenNode, index: usize, new_child: GreenChild) -> GreenNode {
    let mut children: Vec<GreenChild> = parent.children().to_vec();
    if let Some(slot) = children.get_mut(index) {
        *slot = new_child;
    }
    GreenNode::new_interned(parent.kind(), children.into_boxed_slice())
}

/// Extracts the exact text `range` covers from `text`, without materialising `text` in full —
/// only the chunks (`Text::chunks`) overlapping `range` are ever touched.
fn extract_range(text: &Text, range: TextRange) -> String {
    let start = range.start().to_usize();
    let end = range.end().to_usize();
    let mut out = String::with_capacity(end.saturating_sub(start));
    let mut offset = 0usize;
    for chunk in text.chunks() {
        let chunk_start = offset;
        let chunk_end = offset + chunk.len();
        if chunk_end > start && chunk_start < end {
            let local_start = start.saturating_sub(chunk_start).min(chunk.len());
            let local_end = end.saturating_sub(chunk_start).min(chunk.len());
            out.push_str(&chunk[local_start..local_end]);
        }
        offset = chunk_end;
        if offset >= end {
            break;
        }
    }
    out
}

/// Whether `text`'s very first token (via a throwaway [`crate::lexer::Lexer`], base LilyPond mode
/// — exactly the ambient mode every reentry point in this module starts at) is trivia.
fn starts_with_trivia(text: &Text) -> bool {
    crate::lexer::Lexer::new(text)
        .next_token()
        .is_some_and(|token| token.kind.is_trivia())
}

/// Whether `kind` is a trivia kind (whitespace, a comment, a BOM) at the tree ([`SyntaxKind`])
/// level, as opposed to [`crate::lexer::TokenKind::is_trivia`] at the token level this module
/// otherwise uses — needed here because [`crate::syntax::SyntaxElement::kind`] answers in
/// [`SyntaxKind`], not [`crate::lexer::TokenKind`].
fn is_trivia(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::Whitespace
            | SyntaxKind::LineComment
            | SyntaxKind::BlockComment
            | SyntaxKind::UnterminatedBlockComment
            | SyntaxKind::SchemeLineComment
            | SyntaxKind::SchemeBlockComment
            | SyntaxKind::UnterminatedSchemeBlockComment
            | SyntaxKind::SchemeDatumComment
            | SyntaxKind::Bom
    )
}

/// The text of the last token in `node`'s subtree, however deeply nested — the text a lexer
/// resuming immediately after `node` would have just finished consuming. Owned rather than
/// borrowed: `SyntaxNode::last_token` returns a fresh, owned `SyntaxToken` (red-tree nodes are not
/// cached — `crate::syntax::red`'s own module documentation), so its text cannot be borrowed past
/// this function's return without holding that temporary alive, and this crate forbids `unsafe`
/// code that would paper over it. The string involved is one token's worth, not the document's.
fn last_token_text(node: &SyntaxNode) -> Option<String> {
    node.last_token().map(|token| token.text().to_owned())
}

/// Whether the *preceding* significant sibling of `target` (in `parent`) is still safe to leave
/// untouched once `target`'s own content becomes what it is at `new_target_start` — see this
/// function's call site for the two distinct hazards this checks. Returns `true` (nothing to
/// check) when `target` is its parent's first child: a parent's own opening delimiter or keyword
/// is never word-continuing from arbitrary content and never itself adjacency-sensitive to what
/// follows it, so there is nothing to guard against there.
fn preceding_context_is_stable(
    parent: &SyntaxNode,
    target: &SyntaxNode,
    new_text: &Text,
    offset_map: &OffsetMap,
    new_target_start: TextSize,
) -> bool {
    let target_range = target.text_range();
    let Some(immediate_predecessor) = parent
        .children_with_tokens()
        .take_while(|element| element.text_range().start() < target_range.start())
        .last()
    else {
        return true; // `target` is the first child: no preceding context at all.
    };
    let old_had_gap = is_trivia(immediate_predecessor.kind());

    let preceding_significant = if old_had_gap {
        // Walk further back for the nearest non-trivia element, to check *its* stability — the
        // immediate predecessor being trivia does not mean there is no real preceding sibling.
        parent
            .children_with_tokens()
            .take_while(|element| element.text_range().start() < target_range.start())
            .filter(|element| !is_trivia(element.kind()))
            .last()
    } else {
        Some(immediate_predecessor)
    };
    let Some(preceding_significant) = preceding_significant else {
        return true; // Only trivia precedes `target` — nothing with a lexable boundary to guard.
    };

    let preceding_old_end = preceding_significant.text_range().end();
    let preceding_new_end = offset_map.map(preceding_old_end);

    // Adjacency-sensitivity, part one: did whether trivia separates the preceding significant
    // sibling from `target` actually change?
    let new_has_gap = new_target_start != preceding_new_end;
    if old_had_gap != new_has_gap {
        return false;
    }

    // Adjacency-sensitivity, part two: several grammar productions that peek at "the next
    // significant token, with no trivia in between" do not merely branch on whether one exists —
    // they match on its *kind* (`crate::parser::music::Parser::parse_script_event`'s payload,
    // most concretely: it accepts `CommandWord`/`String`/`Word`/`Unsigned`/`Punct`/`Shorthand`
    // immediately after a postfix direction, but not `UnterminatedString`). Two adjacent kinds can
    // therefore each individually pass "still adjacent, same preceding token" and yet the
    // preceding construct's own shape is still wrong, because what it actually looked at changed
    // kind. Only checked when still adjacent in both — a gap already forces escalation above, and
    // an `immediately_adjacent()`-gated production never inspects the kind at all without one.
    if !old_had_gap {
        let old_next_kind = target.first_token().map(|token| token.kind());
        let new_next_kind = next_significant_kind(new_text, preceding_new_end);
        if old_next_kind != new_next_kind {
            return false;
        }
    }

    // Maximal munch: re-lex the preceding significant token's own text immediately followed by
    // whatever *really* sits between it and the end of this splice's cushion in the new text (not
    // an artificial concatenation — genuine trivia, if `new_has_gap`, must still be there for the
    // probe to reflect reality), and check the first resulting token still ends exactly where the
    // preceding token used to.
    let Some(preceding_node) = preceding_significant.as_node() else {
        // A bare preceding token (not wrapped in its own node) — `last_token` only walks subtrees,
        // so fall back to the token's own text directly.
        let Some(preceding_token) = preceding_significant.as_token() else {
            return true;
        };
        return token_boundary_is_stable(preceding_token.text(), new_text, preceding_new_end);
    };
    let Some(preceding_text) = last_token_text(preceding_node) else {
        return true;
    };
    token_boundary_is_stable(&preceding_text, new_text, preceding_new_end)
}

/// The [`SyntaxKind`] of the first significant (non-trivia) token starting at or after `from` in
/// `new_text`, or `None` if there is none. [`SyntaxKind`] (not
/// [`crate::lexer::TokenKind`]) specifically, so it compares directly against
/// [`SyntaxNode::first_token`]'s own [`SyntaxKind`].
fn next_significant_kind(new_text: &Text, from: TextSize) -> Option<SyntaxKind> {
    let rest_range = TextRange::new(from, from.max(new_text.len())).ok()?;
    let rest_source = extract_range(new_text, rest_range);
    let rest_text = Text::from_str(&rest_source).ok()?;
    let mut lexer = crate::lexer::Lexer::new(&rest_text);
    loop {
        let token = lexer.next_token()?;
        if !token.kind.is_trivia() {
            return Some(SyntaxKind::from(token.kind));
        }
    }
}

/// The shared tail of [`preceding_context_is_stable`]'s maximal-munch check: does `preceding_text`
/// still lex as one whole token once real new-text content picks up right after
/// `preceding_new_end`?
fn token_boundary_is_stable(
    preceding_text: &str,
    new_text: &Text,
    preceding_new_end: TextSize,
) -> bool {
    if preceding_text.is_empty() {
        return true;
    }
    let end_of_document = new_text.len();
    let Ok(rest_range) = TextRange::new(preceding_new_end, preceding_new_end.max(end_of_document))
    else {
        return true;
    };
    let rest_source = extract_range(new_text, rest_range);
    let probe_source = format!("{preceding_text}{rest_source}");
    let Ok(probe_text) = Text::from_str(&probe_source) else {
        return true;
    };
    let Some(first_token) = crate::lexer::Lexer::new(&probe_text).next_token() else {
        return true;
    };
    first_token.range.end().to_usize() == preceding_text.len()
}

/// Whether a reentrant sub-parse's own root kind disqualifies it from being spliced at all,
/// whatever its length or contents.
///
/// [`SyntaxKind::SourceFile`] is `TreeBuilder::finish`'s documented fallback for a dispatcher that
/// never called `start_node` (the given text was entirely trivia, or genuinely empty) — a sentinel
/// that must never be mistaken for a real reentrant result, since no dispatcher this crate
/// reenters through ever legitimately produces a `SourceFile`-kind node itself.
///
/// [`SyntaxKind::ErrorNode`] means the dispatcher did run but did not consume the text as the
/// construct this candidate claims to be. Splicing it in keeps every ancestor's old extent, and
/// that is exactly what can no longer be assumed: the tokens the dispatcher could not use are
/// still there, and an enclosing scope may well have used them. Concretely, and how this was
/// found — replacing the note in `{ c4 ^\markup { … } d4 }` with `}` reparses that one child as an
/// error node of exactly the same length, satisfying the length check for entirely the wrong
/// reason, while a from-scratch parse ends the `SequentialMusic` at the new `}` and leaves the old
/// closing brace dangling as an error of its own. Two different trees for one text.
///
/// Refusing escalates to the parent, whose own reparse *does* see the delimiter in the scope that
/// owns it — and if that fails too, escalation has a bottom (a full reparse). This is a wider
/// refusal than the delimiter case alone strictly needs, deliberately: a candidate that did not
/// parse as itself is the point at which this splice's central assumption, that only the target's
/// own subtree changed shape, has stopped being justified by anything.
fn is_unspliceable_root_kind(kind: SyntaxKind) -> bool {
    matches!(kind, SyntaxKind::SourceFile | SyntaxKind::ErrorNode)
}

fn is_unterminated_or_error_kind(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::UnterminatedString
            | SyntaxKind::UnterminatedBlockComment
            | SyntaxKind::UnterminatedSchemeString
            | SyntaxKind::UnterminatedSchemeBlockComment
            | SyntaxKind::UnrecognizedSchemeExtendedSymbol
            | SyntaxKind::Error
    )
}

/// Rebuilds the full error list after a successful splice: `old`'s errors strictly before the
/// replaced range are kept as-is; `old`'s errors strictly after it are shifted forward through
/// `offset_map`; every error inside the replaced range is discarded and replaced by the reentrant
/// sub-parse's own errors, shifted from sub-text-relative coordinates to the target's new absolute
/// position.
fn rebuild_errors(
    old: &Parse,
    sub_errors: &[SyntaxError],
    old_target_range: TextRange,
    new_target_range: TextRange,
    offset_map: &OffsetMap,
    target: &SyntaxNode,
) -> Vec<SyntaxError> {
    // Every node in `target`'s own old subtree whose range ends exactly at `target`'s own end —
    // computed once, not per error. In a *closed* construct no descendant's end can coincide with
    // the enclosing node's own end (the closing delimiter is always at least one more token past
    // the last child), so a non-empty result here is itself only possible when something inside
    // `target` — `target` itself, or a nested unclosed construct such as a `SchemeExpr` embedded
    // inside a `ChordEvent` — was genuinely unclosed. This is what lets the discard decision below
    // tell "an unclosed artifact belonging to *me or something I contain*, which my own reentrant
    // reparse re-examines and safely supersedes" apart from "an artifact belonging to an
    // *enclosing* construct that only happens to end at the same position because I am its last
    // piece of content", which my reparse never touches at all.
    let target_end = old_target_range.end();
    let has_interior_end_here = target
        .descendants()
        .any(|node| node.text_range().end() == target_end);
    let mut result: Vec<SyntaxError> = Vec::with_capacity(old.errors().len() + sub_errors.len());
    for error in old.errors() {
        // `crate::parser::recovery::Parser::unclosed` is the one recovery path whose error range
        // does not simply sit "inside" the construct that recorded it: it fires while a
        // construct's own frame is open but names the *position recovery gave up at*, which is
        // either real end-of-file (an empty range) or the sync token that desynchronised it (a
        // non-empty range covering *that token* — by construction the following construct's own
        // first token, per the "no leading trivia in a node's own range" invariant cited
        // throughout this module). Both shapes are recognised by the literal, crate-controlled
        // phrase `unclosed` always writes into its message — not derived from user content, so
        // matching it here is a stable, internal signal, not fragile string-sniffing of anything
        // externally visible. `error_wrap_one`'s errors ("unexpected token", "expected a pitch",
        // …) never contain it, so they always fall through to plain position-based
        // before/after/overlaps classification below, which is exactly where they belong: unlike
        // `unclosed`, they are never positioned outside the construct that recorded them.
        let is_unclosed_shaped = error.message.contains("to close this construct");
        if is_unclosed_shaped
            && error.range.start() == old_target_range.end()
            && has_interior_end_here
        {
            // This target's own trailing artifact, or a nested descendant's — either way, inside
            // what this splice's reentrant reparse re-examines — discarded, and regenerated fresh
            // by `sub_errors` below if still applicable. Treating it as "after the target, keep
            // it" would double it: the stale one shifted forward, plus the sub-parse's own fresh
            // one at the same (possibly reworded) boundary. Matching only on position, without the
            // interior-end check, over-discards: an *enclosing* construct's own artifact can end at
            // this exact position purely because the target is its last piece of content, and that
            // one belongs to a reparse this splice never performs.
            continue;
        }
        if is_unclosed_shaped && error.range.start() == old_target_range.start() {
            // The mirror image: the *preceding* sibling's own trailing artifact, reaching into
            // what is now considered the target's territory only because its range is the
            // target's own first token. Recorded while the *preceding* construct's frame was
            // open, not this one's — reparsing the target neither regenerates nor resolves it, so
            // it is kept untouched rather than folded into "overlaps the target, discard".
            result.push(SyntaxError {
                range: offset_map.map_range(error.range),
                message: error.message.clone(),
                expected: error.expected.clone(),
            });
            continue;
        }
        if error.range.end() <= old_target_range.start() {
            result.push(error.clone());
        } else if error.range.start() >= old_target_range.end() {
            result.push(SyntaxError {
                range: offset_map.map_range(error.range),
                message: error.message.clone(),
                expected: error.expected.clone(),
            });
        }
    }
    for error in sub_errors {
        result.push(SyntaxError {
            range: shift_range(error.range, new_target_range.start()),
            message: error.message.clone(),
            expected: error.expected.clone(),
        });
    }
    result.sort_by_key(|error| error.range.start());
    result
}

fn shift_range(range: TextRange, delta: TextSize) -> TextRange {
    let start = range.start().saturating_add(delta);
    let end = range.end().saturating_add(delta);
    TextRange::new(start, end).unwrap_or(TextRange::empty(start))
}
