// SPDX-License-Identifier: MIT OR Apache-2.0

//! Rhythm and durations: scaling, explicit and redundant durations, tuplets, dots.

use std::collections::{BTreeMap, BTreeSet};

use lilycore::span::{TextRange, TextSize};
use lilycore::text::TextEdit;

use super::super::draft::{Draft, State};
use super::super::durations::keep_durations;
use super::super::renotate::renotate;
use super::super::select::{self, command_name, enclosing, items};
use super::super::verify::Claim;
use super::super::{
    assumption, refusal, Location, Operation, Refusal, RefusalKind, TransformInput, TransformPlan,
    TupletForm,
};
use super::pitch::apply_all;
use super::{conclude, event_in, keep_durations_from, keep_pitches, plural, refuse_opaque, Report};
use crate::ast::{AstNode, Tuplet};
use crate::music::analysis::{
    checked_mul, DurationFact, Event, EventKind, NodeKey, SiteVisit, WrittenDuration,
};
use crate::music::duration::log_for_numeric;
use crate::music::Rational;
use crate::syntax::{SyntaxElement, SyntaxKind, SyntaxNode};

fn invalid(reason: &str, message: &str) -> Refusal {
    refusal(RefusalKind::InvalidParameter, reason, message, None)
}

/// `3/2`, `2`, `1/4` as a positive rational with small parts.
fn parse_ratio(text: &str) -> Option<Rational> {
    let (numerator, denominator) = match text.trim().split_once('/') {
        Some((numerator, denominator)) => (
            numerator.trim().parse::<i64>().ok()?,
            denominator.trim().parse::<i64>().ok()?,
        ),
        None => (text.trim().parse::<i64>().ok()?, 1),
    };
    ((1..=64).contains(&numerator) && (1..=64).contains(&denominator))
        .then(|| Rational::new(numerator, denominator))
}

/// A duration of `length` whole notes keeping `like`'s multiplier, preferring `like`'s dots.
fn representable(length: Rational, like: WrittenDuration) -> Option<WrittenDuration> {
    let mut dot_orders = vec![like.dots];
    dot_orders.extend((0..=3).filter(|dots| *dots != like.dots));
    for dots in dot_orders {
        for log in -3i8..=10 {
            let candidate = WrittenDuration {
                log,
                dots,
                multiplier: like.multiplier,
            };
            if candidate.length() == Some(length) {
                return Some(candidate);
            }
        }
    }
    None
}

/// Duration facts of the event nodes inside `region` of `doc`, one per node; refuses a node read
/// with different durations in different visits.
fn facts_in(
    state: &State,
    doc: usize,
    region: TextRange,
) -> Result<Vec<(NodeKey, DurationFact)>, Refusal> {
    let mut by_offset: BTreeMap<TextSize, (NodeKey, DurationFact)> = BTreeMap::new();
    for key in &state.analysis.lexical_events {
        if state.analysis.visits[key.visit].doc != doc {
            continue;
        }
        let Some(fact) = state.analysis.durations.get(key) else {
            continue;
        };
        if !region.contains_range(fact.range) {
            continue;
        }
        match by_offset.get(&key.offset) {
            Some((_, existing)) if existing.effective != fact.effective => {
                return Err(refusal(
                    RefusalKind::AmbiguousSemantics,
                    "several-visits",
                    "this text is read more than once with different durations",
                    Some(Location {
                        document: doc,
                        range: fact.range.into(),
                    }),
                ))
            }
            Some(_) => {}
            None => {
                by_offset.insert(key.offset, (*key, *fact));
            }
        }
    }
    Ok(by_offset.into_values().collect())
}

/// A duration-keeping target that trusts durations the edit itself wrote inside `region`.
fn keep_with_written<'a>(
    draft: &'a Draft<'a>,
    before: &'a State,
    after: &'a State,
    doc: usize,
    region: TextRange,
    transform: &'a dyn Fn(NodeKey, &DurationFact) -> Option<WrittenDuration>,
) -> impl Fn(NodeKey, &DurationFact) -> Result<Option<WrittenDuration>, Refusal> + 'a {
    let inner = keep_durations_from(draft, before, after, transform);
    move |key, fact| {
        let node_doc = after.analysis.visits[key.visit].doc;
        let inside = draft
            .origin(node_doc, fact.range.start())
            .is_none_or(|(origin_doc, offset)| origin_doc == doc && region.contains(offset));
        if inside && fact.written.is_some() {
            return Ok(None);
        }
        inner(key, fact)
    }
}

/// Apply the durations that keep everything outside the edit meaning what it meant.
pub(super) fn settle_durations(
    draft: &mut Draft<'_>,
    before: &State,
    doc: usize,
    region: TextRange,
    transform: &dyn Fn(NodeKey, &DurationFact) -> Option<WrittenDuration>,
) -> Result<usize, Refusal> {
    let after = draft.current_state()?;
    let edits = {
        let desired = keep_with_written(draft, before, &after, doc, region, transform);
        keep_durations(&after, &desired)?
    };
    let count = edits.len();
    apply_all(draft, edits);
    Ok(count)
}

fn settle_pitches(draft: &mut Draft<'_>, before: &State) -> Result<(), Refusal> {
    let after = draft.current_state()?;
    let edits = {
        let keep = |_: &SiteVisit| Ok(None);
        let desired = keep_pitches(draft, before, &after, &keep);
        renotate(draft.input.db, &after, &desired)?
    };
    apply_all(draft, edits);
    Ok(())
}

fn kept_line(count: usize) -> Option<String> {
    (count > 0).then(|| {
        format!(
            "Wrote {} outside the selection so the notes there keep their length",
            plural(count, "duration", "durations")
        )
    })
}

fn timing_assumptions(
    state: &State,
    doc: usize,
    region: TextRange,
) -> Vec<super::super::Assumption> {
    let root = &state.roots[doc];
    let touches_timing = root.descendants().any(|node| {
        region.contains_range(node.text_range())
            && node.kind() == SyntaxKind::MusicFunctionCall
            && matches!(command_name(&node).as_str(), "time" | "partial" | "tempo")
    });
    if touches_timing {
        vec![assumption(
            "timing-commands",
            "time signatures, partial measures and tempo marks in the selection are not changed",
        )]
    } else {
        Vec::new()
    }
}

#[allow(clippy::too_many_lines)] // Durations, then tuplet spans, then what follows: one rescaling.
pub(super) fn scale(
    input: TransformInput<'_>,
    operation: &Operation,
    factor_text: &str,
) -> Result<TransformPlan, Refusal> {
    let factor = parse_ratio(factor_text).ok_or_else(|| {
        invalid(
            "factor",
            &format!("`{factor_text}` is not a factor like `2`, `1/2` or `3/2`"),
        )
    })?;
    if factor == Rational::from_integer(1) {
        return Err(invalid("factor", "a factor of 1 changes nothing"));
    }
    let mut draft = Draft::new(input);
    let before = draft.original_state();
    let doc = input.document;
    let region = items(&before.roots[doc], &before.texts[doc], doc, input.selection)?.range;
    refuse_opaque(&before, doc, region)?;
    let facts = facts_in(&before, doc, region)?;
    if facts.is_empty() {
        return Err(refusal(
            RefusalKind::NothingToChange,
            "no-durations",
            "the selection holds no durations",
            None,
        ));
    }
    let mut scaled: BTreeMap<TextSize, WrittenDuration> = BTreeMap::new();
    let mut edits = Vec::new();
    for (key, fact) in &facts {
        let location = Some(Location {
            document: doc,
            range: fact.range.into(),
        });
        if !fact.insertable {
            return Err(refusal(
                RefusalKind::UnsupportedSyntax,
                "duration-in-mode",
                "the selection has lyric, chord or figure durations",
                location,
            ));
        }
        let target = fact
            .effective
            .length()
            .and_then(|length| checked_mul(length, factor))
            .and_then(|length| representable(length, fact.effective))
            .ok_or_else(|| {
                refusal(
                    RefusalKind::UnsupportedSyntax,
                    "unrepresentable",
                    &format!(
                        "`{}` times {factor} is not a length LilyPond writes as a note value",
                        fact.effective.render()
                    ),
                    location,
                )
            })?;
        scaled.insert(key.offset, target);
        if let Some(range) = fact.written_range {
            edits.push(TextEdit::new(range, target.render()));
        }
    }
    // A tuplet span duration inside the selection is scaled with the music it groups.
    for node in before.roots[doc].descendants().filter(|node| {
        node.kind() == SyntaxKind::TupletExpr && region.contains_range(node.text_range())
    }) {
        let spans: Vec<_> = node
            .children_with_tokens()
            .filter_map(|element| element.as_token().cloned())
            .filter(|token| token.kind() == SyntaxKind::Unsigned)
            .collect();
        if let Some(span) = spans.get(2) {
            let log = span.text().parse().ok().and_then(log_for_numeric);
            let target = log
                .and_then(|log| {
                    WrittenDuration {
                        log,
                        dots: 0,
                        multiplier: Rational::from_integer(1),
                    }
                    .length()
                })
                .and_then(|length| checked_mul(length, factor))
                .and_then(|length| representable(length, WrittenDuration::quarter()))
                .filter(|target| target.dots == 0 && target.log >= 0);
            let Some(target) = target else {
                return Err(refusal(
                    RefusalKind::UnsupportedSyntax,
                    "unrepresentable",
                    &format!(
                        "the tuplet span `{}` times {factor} is not a plain note value",
                        span.text()
                    ),
                    Some(Location {
                        document: doc,
                        range: span.text_range().into(),
                    }),
                ));
            };
            edits.push(TextEdit::new(span.text_range(), target.render()));
        }
    }
    let written = edits.len();
    draft.apply(doc, edits);
    let transform = |key: NodeKey, _: &DurationFact| -> Option<WrittenDuration> {
        (before.analysis.visits[key.visit].doc == doc)
            .then(|| scaled.get(&key.offset).copied())
            .flatten()
    };
    let kept = settle_durations(&mut draft, &before, doc, region, &transform)?;
    let mut summary = vec![format!(
        "Scaled {} by {factor} ({} rewritten)",
        plural(facts.len(), "duration", "durations"),
        plural(written, "written duration", "written durations")
    )];
    summary.extend(kept_line(kept));
    let inside = event_in(doc, region);
    conclude(
        &draft,
        operation,
        &before,
        Report {
            title: format!("Scale durations by {factor}"),
            summary,
            assumptions: timing_assumptions(&before, doc, region),
            claim: Claim::Scaled(factor),
        },
        &inside,
        None,
        None,
    )
}

pub(super) fn make_explicit(
    input: TransformInput<'_>,
    operation: &Operation,
) -> Result<TransformPlan, Refusal> {
    let mut draft = Draft::new(input);
    let before = draft.original_state();
    let doc = input.document;
    let region = items(&before.roots[doc], &before.texts[doc], doc, input.selection)?.range;
    let facts = facts_in(&before, doc, region)?;
    let edits: Vec<TextEdit> = facts
        .iter()
        .filter(|(_, fact)| fact.written.is_none() && fact.insertable)
        .map(|(_, fact)| TextEdit::insertion(fact.insertion_point, fact.effective.render()))
        .collect();
    if edits.is_empty() {
        return Err(refusal(
            RefusalKind::NothingToChange,
            "all-explicit",
            "every duration in the selection is already written",
            None,
        ));
    }
    let count = edits.len();
    draft.apply(doc, edits);
    let unchanged = |_: NodeKey, _: &DurationFact| None;
    let kept = settle_durations(&mut draft, &before, doc, region, &unchanged)?;
    let mut summary = vec![format!(
        "Wrote {}",
        plural(count, "inherited duration", "inherited durations")
    )];
    summary.extend(kept_line(kept));
    let inside = event_in(doc, region);
    conclude(
        &draft,
        operation,
        &before,
        Report {
            title: "Make durations explicit".to_owned(),
            summary,
            assumptions: Vec::new(),
            claim: Claim::Identity,
        },
        &inside,
        None,
        None,
    )
}

/// The top-level item containing `node`.
fn top_level(node: &SyntaxNode) -> Option<SyntaxNode> {
    let mut current = node.clone();
    loop {
        let parent = current.parent()?;
        if parent.kind() == SyntaxKind::SourceFile {
            return Some(current);
        }
        current = parent;
    }
}

pub(super) fn remove_redundant(
    input: TransformInput<'_>,
    operation: &Operation,
) -> Result<TransformPlan, Refusal> {
    let mut draft = Draft::new(input);
    let before = draft.original_state();
    let doc = input.document;
    let root = &before.roots[doc];
    let region = items(root, &before.texts[doc], doc, input.selection)?.range;
    // Removable at a node only if redundant in every visit that reads it.
    let mut removable: BTreeMap<TextSize, (TextRange, bool)> = BTreeMap::new();
    let events = &before.analysis.lexical_events;
    for (index, key) in events.iter().enumerate() {
        let fact = before.analysis.durations[key];
        if before.analysis.visits[key.visit].doc != doc || !region.contains_range(fact.range) {
            continue;
        }
        let (Some(written), Some(range)) = (fact.written, fact.written_range) else {
            continue;
        };
        let previous = index
            .checked_sub(1)
            .map(|previous| events[previous])
            .filter(|previous| previous.visit == key.visit);
        let same_item = previous.is_some_and(|previous| {
            let this_item = top_level(&select::covering(root, fact.range));
            let previous_fact = before.analysis.durations[&previous];
            let that_item = top_level(&select::covering(root, previous_fact.range));
            this_item.map(|node| node.text_range()) == that_item.map(|node| node.text_range())
        });
        let redundant = same_item
            && previous
                .is_some_and(|previous| before.analysis.durations[&previous].effective == written);
        removable
            .entry(key.offset)
            .and_modify(|entry| entry.1 &= redundant)
            .or_insert((range, redundant));
    }
    let edits: Vec<TextEdit> = removable
        .values()
        .filter(|(_, redundant)| *redundant)
        .map(|(range, _)| TextEdit::deletion(*range))
        .collect();
    if edits.is_empty() {
        return Err(refusal(
            RefusalKind::NothingToChange,
            "nothing-redundant",
            "no duration in the selection repeats the one before it (the first duration of each definition or score is always kept)",
            None,
        ));
    }
    let count = edits.len();
    draft.apply(doc, edits);
    let unchanged = |_: NodeKey, _: &DurationFact| None;
    let kept = settle_durations(
        &mut draft,
        &before,
        doc,
        TextRange::empty(TextSize::from(0)),
        &unchanged,
    )?;
    let mut summary = vec![format!(
        "Removed {}",
        plural(count, "repeated duration", "repeated durations")
    )];
    summary.extend(kept_line(kept));
    let inside = event_in(doc, region);
    conclude(
        &draft,
        operation,
        &before,
        Report {
            title: "Remove redundant durations".to_owned(),
            summary,
            assumptions: vec![assumption(
                "first-duration-kept",
                "the first duration of each definition or score stays written, so it does not depend on what precedes it in the file",
            )],
            claim: Claim::Identity,
        },
        &inside,
        None,
        None,
    )
}

pub(super) fn wrap_tuplet(
    input: TransformInput<'_>,
    operation: &Operation,
    ratio_text: &str,
    form: TupletForm,
) -> Result<TransformPlan, Refusal> {
    let (numerator, denominator) = ratio_text
        .trim()
        .split_once('/')
        .and_then(|(n, d)| Some((n.trim().parse::<i64>().ok()?, d.trim().parse::<i64>().ok()?)))
        .filter(|(n, d)| (1..=64).contains(n) && (1..=64).contains(d) && n != d)
        .ok_or_else(|| {
            invalid(
                "ratio",
                &format!("`{ratio_text}` is not a tuplet ratio like `3/2`"),
            )
        })?;
    let (command, factor) = match form {
        TupletForm::Tuplet => ("tuplet", Rational::new(denominator, numerator)),
        TupletForm::Times => ("times", Rational::new(numerator, denominator)),
    };
    let mut draft = Draft::new(input);
    let before = draft.original_state();
    let doc = input.document;
    let selected = items(&before.roots[doc], &before.texts[doc], doc, input.selection)?;
    if selected
        .parent
        .as_ref()
        .is_some_and(|parent| parent.kind() != SyntaxKind::SequentialMusic)
    {
        return Err(refusal(
            RefusalKind::UnsupportedSyntax,
            "not-sequential",
            "a tuplet wraps music inside `{ … }`; inside `<< … >>` each item is its own voice",
            None,
        ));
    }
    let region = selected.range;
    refuse_opaque(&before, doc, region)?;
    if facts_in(&before, doc, region)?.is_empty() {
        return Err(refusal(
            RefusalKind::NothingToChange,
            "no-durations",
            "the selection holds no notes",
            None,
        ));
    }
    let single_block = selected.nodes.len() == 1
        && selected.nodes[0].kind() == SyntaxKind::SequentialMusic
        && selected.nodes[0].text_range() == region;
    if single_block {
        draft.replace(
            doc,
            TextRange::empty(region.start()),
            &format!("\\{command} {numerator}/{denominator} "),
        );
    } else {
        draft.replace(doc, TextRange::empty(region.end()), " }");
        draft.replace(
            doc,
            TextRange::empty(region.start()),
            &format!("\\{command} {numerator}/{denominator} {{ "),
        );
    }
    let unchanged = |_: NodeKey, _: &DurationFact| None;
    let kept = settle_durations(&mut draft, &before, doc, region, &unchanged)?;
    let mut summary = vec![format!("Wrapped the selection in `\\{command} {numerator}/{denominator}`: every length scaled by {factor}")];
    summary.extend(kept_line(kept));
    let inside = event_in(doc, region);
    conclude(
        &draft,
        operation,
        &before,
        Report {
            title: format!("Wrap in `\\{command}`"),
            summary,
            assumptions: Vec::new(),
            claim: Claim::Scaled(factor),
        },
        &inside,
        None,
        None,
    )
}

#[allow(clippy::too_many_lines)] // The brace-removal cases are the length; each is one decision.
pub(super) fn unwrap_tuplet(
    input: TransformInput<'_>,
    operation: &Operation,
) -> Result<TransformPlan, Refusal> {
    let mut draft = Draft::new(input);
    let before = draft.original_state();
    let doc = input.document;
    let text = &before.texts[doc];
    let range = select::trimmed(text, input.selection);
    let node = enclosing(&before.roots[doc], range, |node| {
        node.kind() == SyntaxKind::TupletExpr
    })
    .ok_or_else(|| {
        refusal(
            RefusalKind::UnsupportedSyntax,
            "no-tuplet",
            "the cursor is not inside `\\tuplet` or `\\times`",
            None,
        )
    })?;
    let tuplet = Tuplet::cast(node.clone()).ok_or_else(|| {
        refusal(
            RefusalKind::UnsupportedSyntax,
            "no-tuplet",
            "not a tuplet",
            None,
        )
    })?;
    refuse_opaque(&before, doc, node.text_range())?;
    let parts = (
        tuplet
            .numerator()
            .and_then(|token| token.text().parse::<i64>().ok()),
        tuplet
            .denominator()
            .and_then(|token| token.text().parse::<i64>().ok()),
        tuplet.music(),
    );
    let (Some(numerator), Some(denominator), Some(body)) = parts else {
        return Err(refusal(
            RefusalKind::UnsupportedSyntax,
            "incomplete-tuplet",
            "the tuplet has no ratio or no music",
            None,
        ));
    };
    if numerator == 0 || denominator == 0 {
        return Err(refusal(
            RefusalKind::UnsupportedSyntax,
            "incomplete-tuplet",
            "the tuplet ratio is zero",
            None,
        ));
    }
    let scaled = if command_name(&node) == "times" {
        Rational::new(numerator, denominator)
    } else {
        Rational::new(denominator, numerator)
    };
    let inverse = Rational::from_integer(1) / scaled;
    let in_sequence = node
        .parent()
        .is_some_and(|parent| parent.kind() == SyntaxKind::SequentialMusic);
    let mut edits = Vec::new();
    if body.kind() == SyntaxKind::SequentialMusic && in_sequence {
        let open = body.first_token().map(|token| token.text_range().end());
        let close = body.last_token().map(|token| token.text_range().start());
        if let (Some(open), Some(close)) = (open, close) {
            let inner = text.get(open.to_usize()..close.to_usize()).unwrap_or("");
            let lead = inner.len() - inner.trim_start().len();
            let trail = inner.len() - inner.trim_end().len();
            let content_start = open.saturating_add(select::size(lead));
            let content_end = close.saturating_sub(select::size(trail));
            if content_start <= content_end {
                if let (Ok(prefix), Ok(suffix)) = (
                    TextRange::new(node.text_range().start(), content_start),
                    TextRange::new(content_end, node.text_range().end()),
                ) {
                    edits.push(TextEdit::deletion(prefix));
                    edits.push(TextEdit::deletion(suffix));
                }
            }
        }
    }
    if edits.is_empty() {
        if let Ok(prefix) = TextRange::new(node.text_range().start(), body.text_range().start()) {
            edits.push(TextEdit::deletion(prefix));
        }
    }
    draft.apply(doc, edits);
    let unchanged = |_: NodeKey, _: &DurationFact| None;
    let kept = settle_durations(&mut draft, &before, doc, node.text_range(), &unchanged)?;
    let mut summary = vec![format!(
        "Removed `\\{} {numerator}/{denominator}`: every length inside scaled by {inverse}",
        command_name(&node)
    )];
    summary.extend(kept_line(kept));
    let inside = event_in(doc, node.text_range());
    conclude(
        &draft,
        operation,
        &before,
        Report {
            title: format!("Remove `\\{}`", command_name(&node)),
            summary,
            assumptions: Vec::new(),
            claim: Claim::Scaled(inverse),
        },
        &inside,
        None,
        None,
    )
}

/// The elements written after `node` up to the next music item: its postfix events.
fn trailing(node: &SyntaxNode) -> Vec<SyntaxElement> {
    let Some(parent) = node.parent() else {
        return Vec::new();
    };
    let mut seen = false;
    let mut out = Vec::new();
    for element in parent.children_with_tokens() {
        if !seen {
            seen = element.text_range() == node.text_range() && element.kind() == node.kind();
            continue;
        }
        match element.kind() {
            SyntaxKind::Whitespace | SyntaxKind::LineComment | SyntaxKind::BlockComment => {}
            SyntaxKind::NoteEvent
            | SyntaxKind::ChordEvent
            | SyntaxKind::SequentialMusic
            | SyntaxKind::SimultaneousMusic
            | SyntaxKind::TupletExpr
            | SyntaxKind::RepeatExpr
            | SyntaxKind::NewContextExpr => break,
            SyntaxKind::MusicFunctionCall
                if element.text_range().start() > node.text_range().end() =>
            {
                break
            }
            _ => out.push(element),
        }
    }
    out
}

fn is_tie(element: &SyntaxElement) -> bool {
    element
        .as_token()
        .is_some_and(|token| token.kind() == SyntaxKind::Punct && token.text() == "~")
}

#[allow(clippy::too_many_lines)] // Validate, then write the parts of one note: one edit per note.
pub(super) fn split_dotted(
    input: TransformInput<'_>,
    operation: &Operation,
) -> Result<TransformPlan, Refusal> {
    let mut draft = Draft::new(input);
    let before = draft.original_state();
    let doc = input.document;
    let root = &before.roots[doc];
    let text = &before.texts[doc];
    let region = items(root, text, doc, input.selection)?.range;
    refuse_opaque(&before, doc, region)?;
    let candidates: Vec<(NodeKey, DurationFact)> = facts_in(&before, doc, region)?
        .into_iter()
        .filter(|(_, fact)| fact.effective.dots > 0 && fact.insertable)
        .collect();
    if candidates.is_empty() {
        return Err(refusal(
            RefusalKind::NothingToChange,
            "no-dots",
            "the selection has no dotted notes",
            None,
        ));
    }
    let mut split: BTreeSet<TextSize> = BTreeSet::new();
    // Last first, so earlier offsets stay valid while inserting.
    for (_, fact) in candidates.iter().rev() {
        let node = select::covering(root, fact.range);
        let location = Some(Location {
            document: doc,
            range: fact.range.into(),
        });
        let word = node
            .first_token()
            .map(|token| token.text().to_owned())
            .unwrap_or_default();
        if word == "R" {
            continue;
        }
        if fact.effective.multiplier != Rational::from_integer(1) {
            return Err(refusal(
                RefusalKind::UnsupportedSyntax,
                "multiplier",
                "a dotted duration with a multiplier is not split",
                location,
            ));
        }
        if trailing(&node).iter().any(|element| !is_tie(element)) {
            return Err(refusal(
                RefusalKind::UnsupportedSyntax,
                "postfix-on-dotted",
                "a dotted note with articulations, slurs or dynamics is not split: which part they belong to is a musical decision",
                location,
            ));
        }
        let rest_like = matches!(word.as_str(), "r" | "s");
        let pitch_end = fact
            .written_range
            .map_or(fact.range.end(), TextRange::start);
        let pitch_text = text
            .get(fact.range.start().to_usize()..pitch_end.to_usize())
            .unwrap_or("")
            .to_owned();
        let log = fact.effective.log;
        // The first part keeps the node; its duration becomes the undotted base.
        let first = WrittenDuration {
            log,
            dots: 0,
            multiplier: Rational::from_integer(1),
        }
        .render();
        let mut cursor = if let Some(range) = fact.written_range {
            draft.replace(doc, range, &first);
            range.start().saturating_add(select::size(first.len()))
        } else {
            draft.replace(doc, TextRange::empty(fact.insertion_point), &first);
            fact.insertion_point
                .saturating_add(select::size(first.len()))
        };
        for part in 1..=fact.effective.dots {
            let joiner = if rest_like { " " } else { "~ " };
            draft.replace(doc, TextRange::empty(cursor), joiner);
            cursor = cursor.saturating_add(select::size(joiner.len()));
            draft.insert_copy(doc, cursor, &pitch_text, (doc, fact.range.start()));
            cursor = cursor.saturating_add(select::size(pitch_text.len()));
            let duration = WrittenDuration {
                log: log.saturating_add(i8::try_from(part).unwrap_or(i8::MAX)),
                dots: 0,
                multiplier: Rational::from_integer(1),
            }
            .render();
            draft.replace(doc, TextRange::empty(cursor), &duration);
            cursor = cursor.saturating_add(select::size(duration.len()));
        }
        split.insert(fact.range.start());
    }
    settle_pitches(&mut draft, &before)?;
    let unchanged = |_: NodeKey, _: &DurationFact| None;
    let kept = settle_durations(&mut draft, &before, doc, region, &unchanged)?;
    let mut summary = vec![format!(
        "Split {} into tied notes of the same length",
        plural(split.len(), "dotted note", "dotted notes")
    )];
    summary.extend(kept_line(kept));
    let inside = event_in(doc, region);
    let group_after = |event: &Event| -> Option<(usize, TextSize)> {
        draft
            .origin(event.doc, event.range.start())
            .filter(|(origin_doc, offset)| *origin_doc == doc && split.contains(offset))
    };
    conclude(
        &draft,
        operation,
        &before,
        Report {
            title: "Split dotted notes".to_owned(),
            summary,
            assumptions: Vec::new(),
            claim: Claim::Identity,
        },
        &inside,
        None,
        Some(&group_after),
    )
}

#[allow(clippy::too_many_lines)] // Find the runs, choose the longest representable prefix, edit: one decision.
pub(super) fn join_tied(
    input: TransformInput<'_>,
    operation: &Operation,
) -> Result<TransformPlan, Refusal> {
    let mut draft = Draft::new(input);
    let before = draft.original_state();
    let doc = input.document;
    let root = &before.roots[doc];
    let region = items(root, &before.texts[doc], doc, input.selection)?.range;
    refuse_opaque(&before, doc, region)?;
    // Events in the region, by node start, with their sounding kind and tie.
    let mut events: BTreeMap<TextSize, Event> = BTreeMap::new();
    for event in before
        .analysis
        .roots
        .iter()
        .flat_map(|root| root.events.iter())
    {
        if event.doc == doc && region.contains_range(event.range) {
            events
                .entry(event.range.start())
                .or_insert_with(|| event.clone());
        }
    }
    let facts: BTreeMap<TextSize, DurationFact> = facts_in(&before, doc, region)?
        .into_iter()
        .map(|(key, fact)| (key.offset, fact))
        .collect();
    let mut groups: Vec<Vec<TextSize>> = Vec::new();
    let offsets: Vec<TextSize> = events.keys().copied().collect();
    let mut index = 0;
    while index < offsets.len() {
        let mut run = vec![offsets[index]];
        while let Some(&next) = offsets.get(index + run.len()) {
            let last = &events[run.last().unwrap_or(&next)];
            let candidate = &events[&next];
            let node = select::covering(root, last.range);
            let trailing_ok = trailing(&node).iter().all(is_tie) && !trailing(&node).is_empty();
            let same = last.tied
                && trailing_ok
                && candidate.kind == last.kind
                && matches!(last.kind, EventKind::Note { .. } | EventKind::Chord { .. })
                && node.parent().map(|parent| parent.text_range())
                    == select::covering(root, candidate.range)
                        .parent()
                        .map(|parent| parent.text_range());
            if same {
                run.push(next);
            } else {
                break;
            }
        }
        index += run.len();
        if run.len() < 2 {
            continue;
        }
        // The longest prefix whose total length is one dotted note value.
        let mut length = run.len();
        while length >= 2 {
            let total = run[..length]
                .iter()
                .try_fold(Rational::from_integer(0), |sum, offset| {
                    let fact = facts.get(offset)?;
                    (fact.effective.multiplier == Rational::from_integer(1))
                        .then(|| fact.effective.length())
                        .flatten()
                        .and_then(|length| {
                            super::super::super::music::analysis::checked_add(sum, length)
                        })
                });
            let joined = total.and_then(|total| representable(total, WrittenDuration::quarter()));
            if joined.is_some() {
                break;
            }
            length -= 1;
        }
        if length >= 2 {
            groups.push(run[..length].to_vec());
        }
    }
    if groups.is_empty() {
        return Err(refusal(
            RefusalKind::NothingToChange,
            "nothing-to-join",
            "the selection has no notes tied to a note of the same pitch whose total is one dotted note value, without articulations between them",
            None,
        ));
    }
    let mut joined_count = 0;
    let mut merged: BTreeMap<TextSize, TextSize> = BTreeMap::new();
    for group in groups.iter().rev() {
        let total = group
            .iter()
            .filter_map(|offset| facts.get(offset).and_then(|fact| fact.effective.length()))
            .fold(Rational::from_integer(0), |sum, length| sum + length);
        let Some(joined) = representable(total, WrittenDuration::quarter()) else {
            continue;
        };
        let first = facts[&group[0]];
        let last = facts[group.last().unwrap_or(&group[0])];
        if let Ok(tail) = TextRange::new(first.range.end(), last.range.end()) {
            draft.replace(doc, tail, "");
        }
        match first.written_range {
            Some(range) => draft.replace(doc, range, &joined.render()),
            None => draft.replace(
                doc,
                TextRange::empty(first.insertion_point),
                &joined.render(),
            ),
        }
        for offset in group {
            merged.insert(*offset, group[0]);
        }
        joined_count += 1;
    }
    settle_pitches(&mut draft, &before)?;
    let unchanged = |_: NodeKey, _: &DurationFact| None;
    let kept = settle_durations(&mut draft, &before, doc, region, &unchanged)?;
    let mut summary = vec![format!(
        "Joined {} into dotted notes",
        plural(joined_count, "tied group", "tied groups")
    )];
    summary.extend(kept_line(kept));
    let inside = event_in(doc, region);
    let group_before = |event: &Event| -> Option<(usize, TextSize)> {
        (event.doc == doc)
            .then(|| merged.get(&event.range.start()).map(|first| (doc, *first)))
            .flatten()
    };
    conclude(
        &draft,
        operation,
        &before,
        Report {
            title: "Join tied notes".to_owned(),
            summary,
            assumptions: Vec::new(),
            claim: Claim::Identity,
        },
        &inside,
        Some(&group_before),
        None,
    )
}
