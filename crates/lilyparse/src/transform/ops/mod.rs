// SPDX-License-Identifier: MIT OR Apache-2.0

//! The curated transformations, and what they share.

mod pitch;
mod rhythm;
mod structure;

use std::collections::{BTreeMap, BTreeSet};

use lilycore::span::{TextRange, TextSize};

use super::draft::{Draft, State};
use super::renotate::Target;
use super::verify::{verify, Claim, Side};
use super::{
    refusal, unified_diff, Assumption, Location, Operation, Refusal, RefusalKind, TransformInput,
    TransformPlan,
};
use crate::music::analysis::{
    DurationFact, Event, NodeKey, OpaqueReason, SiteVisit, WrittenDuration,
};

pub(super) fn plan(
    input: TransformInput<'_>,
    operation: &Operation,
) -> Result<TransformPlan, Refusal> {
    match operation {
        Operation::Transpose { from, to } => pitch::transpose_pitches(input, operation, from, to),
        Operation::TransposeInterval { interval } => {
            pitch::transpose_interval(input, operation, interval)
        }
        Operation::ToAbsolute => pitch::to_absolute(input, operation),
        Operation::ToRelative { reference } => {
            pitch::to_relative(input, operation, reference.as_deref())
        }
        Operation::ChangeLanguage { language } => {
            pitch::change_language(input, operation, language)
        }
        Operation::Respell { policy } => pitch::respell(input, operation, *policy),
        Operation::ScaleDurations { factor } => rhythm::scale(input, operation, factor),
        Operation::MakeDurationsExplicit => rhythm::make_explicit(input, operation),
        Operation::RemoveRedundantDurations => rhythm::remove_redundant(input, operation),
        Operation::WrapTuplet { ratio, form } => {
            rhythm::wrap_tuplet(input, operation, ratio, *form)
        }
        Operation::UnwrapTuplet => rhythm::unwrap_tuplet(input, operation),
        Operation::JoinTiedNotes => rhythm::join_tied(input, operation),
        Operation::SplitDottedNotes => rhythm::split_dotted(input, operation),
        Operation::ExtractVariable { name } => structure::extract(input, operation, name),
        Operation::InlineVariable { remove_definition } => {
            structure::inline(input, operation, *remove_definition)
        }
        Operation::MoveDefinition { include } => {
            structure::move_definition(input, operation, include)
        }
        Operation::Wrap(scaffold) => structure::wrap(input, operation, scaffold),
    }
}

/// Which original node an event's parts merge under, for [`conclude`].
pub(super) type Grouping<'a> = dyn Fn(&Event) -> Option<(usize, TextSize)> + 'a;

/// What a finished transformation reports about itself.
pub(super) struct Report<'a> {
    pub(super) title: String,
    pub(super) summary: Vec<String>,
    pub(super) assumptions: Vec<Assumption>,
    pub(super) claim: Claim<'a>,
}

/// Build the plan from a finished draft.
///
/// `inside_before` says which original events the region holds; `inside_after` is derived from
/// it through the draft's origins, and `group_*` merge split or joined notes.
pub(super) fn conclude(
    draft: &Draft<'_>,
    operation: &Operation,
    before: &State,
    report: Report<'_>,
    inside_before: &dyn Fn(&Event) -> bool,
    group_before: Option<&Grouping<'_>>,
    group_after: Option<&Grouping<'_>>,
) -> Result<TransformPlan, Refusal> {
    let changes = draft.changes()?;
    if changes.is_empty() {
        return Err(refusal(
            RefusalKind::NothingToChange,
            "nothing-to-change",
            "the selection already reads that way; there is nothing to change",
            None,
        ));
    }
    let after = draft.current_state()?;
    let originals = draft.originals();
    let mut diff = String::new();
    for (doc, rewrite) in draft.rewrites.iter().enumerate() {
        let original = originals.get(doc).copied().unwrap_or("");
        let edits = match rewrite.doc {
            Some(_) => rewrite.to_edits(&originals),
            None => vec![lilycore::text::TextEdit::insertion(
                TextSize::from(0),
                rewrite.render(&originals),
            )],
        };
        if rewrite.doc.is_some() && rewrite.render(&originals) == original {
            continue;
        }
        diff.push_str(&unified_diff(
            draft.key(doc),
            original,
            &edits,
            rewrite.doc.is_none(),
        ));
    }
    let inside_originals: BTreeSet<(usize, TextSize)> = before
        .analysis
        .roots
        .iter()
        .flat_map(|root| root.events.iter())
        .filter(|original| inside_before(original))
        .map(|original| (original.doc, original.range.start()))
        .collect();
    let inside_after = |event: &Event| -> bool {
        draft
            .origin(event.doc, event.range.start())
            .is_none_or(|origin| inside_originals.contains(&origin))
    };
    let no_group = |_: &Event| None;
    let before_side = Side {
        inside: inside_before,
        group: group_before.unwrap_or(&no_group),
    };
    let after_side = Side {
        inside: &inside_after,
        group: group_after.unwrap_or(&no_group),
    };
    let verification = verify(before, &after, &before_side, &after_side, &report.claim);
    Ok(TransformPlan {
        operation: operation.clone(),
        title: report.title,
        summary: report.summary,
        assumptions: report.assumptions,
        changes,
        diff,
        verification,
        unit_revisions: Vec::new(),
    })
}

/// Refuse when any construct inside `range` of `doc` could not be modelled.
pub(super) fn refuse_opaque(state: &State, doc: usize, range: TextRange) -> Result<(), Refusal> {
    if let Some(item) = state.analysis.opaque_within(doc, range).next() {
        let what = match &item.reason {
            OpaqueReason::SchemeMusic => "music produced by embedded Scheme".to_owned(),
            OpaqueReason::UnmodelledCommand(name) => format!("`\\{name}`, whose effect on the music is not modelled"),
            OpaqueReason::UnresolvedReference(name) => format!("`\\{name}`, which no definition resolves"),
            OpaqueReason::UnmodelledMode => "lyric, chord, drum or figure mode".to_owned(),
            OpaqueReason::TransposeInsideRelative => "`\\transpose` inside `\\relative`, which LilyPond reads before the relative conversion".to_owned(),
            OpaqueReason::UnknownPitch(word) => format!("`{word}`, which is not a note name here"),
            OpaqueReason::RepetitionWithoutChord => "`q` with no chord before it".to_owned(),
            OpaqueReason::SyntaxError => "text that does not parse".to_owned(),
            OpaqueReason::Limit => "nesting or arithmetic beyond what is modelled".to_owned(),
            OpaqueReason::IncludeCycle => "an include cycle".to_owned(),
        };
        return Err(refusal(
            RefusalKind::AmbiguousSemantics,
            "opaque",
            &format!("the selection contains {what}, so its meaning cannot be established"),
            Some(Location {
                document: item.doc,
                range: item.range.into(),
            }),
        ));
    }
    Ok(())
}

/// Site visit indices by the document and start of the word they read.
type WordIndex = BTreeMap<(usize, TextSize), Vec<usize>>;

/// Site visits grouped by the word they read, in analysis order — built once per state, so that
/// matching thousands of words is not thousands of scans.
fn sites_by_word(state: &State) -> BTreeMap<(usize, TextSize), Vec<usize>> {
    let mut map: BTreeMap<(usize, TextSize), Vec<usize>> = BTreeMap::new();
    for (index, site) in state.analysis.sites.iter().enumerate() {
        map.entry((site.doc, site.word.start()))
            .or_default()
            .push(index);
    }
    map
}

/// Duration facts grouped by the node they describe, in visit order.
fn facts_by_node(state: &State) -> BTreeMap<(usize, TextSize), Vec<NodeKey>> {
    let mut map: BTreeMap<(usize, TextSize), Vec<NodeKey>> = BTreeMap::new();
    for key in state.analysis.durations.keys() {
        map.entry((state.analysis.visits[key.visit].doc, key.offset))
            .or_default()
            .push(*key);
    }
    map
}

/// Every original site visit a draft site visit came from, matched by visit rank.
fn matching_original<'s>(
    draft: &Draft<'_>,
    before: &'s State,
    indexes: &(WordIndex, WordIndex),
    index: usize,
    site: &SiteVisit,
) -> Result<Option<&'s SiteVisit>, Refusal> {
    let Some((doc, offset)) = draft.origin(site.doc, site.word.start()) else {
        return Ok(None);
    };
    let originals: Vec<&SiteVisit> = indexes
        .0
        .get(&(doc, offset))
        .map(|indices| {
            indices
                .iter()
                .map(|index| &before.analysis.sites[*index])
                .collect()
        })
        .unwrap_or_default();
    if originals.is_empty() {
        return Ok(None);
    }
    let peers = indexes
        .1
        .get(&(site.doc, site.word.start()))
        .map_or(&[][..], Vec::as_slice);
    let rank = peers
        .iter()
        .position(|candidate| *candidate == index)
        .unwrap_or(0);
    if peers.len() == originals.len() {
        return Ok(originals.get(rank).copied());
    }
    if originals
        .iter()
        .all(|original| original.resolved == originals[0].resolved)
    {
        return Ok(Some(originals[0]));
    }
    Err(refusal(
        RefusalKind::AmbiguousSemantics,
        "several-contexts",
        &format!(
            "`{}` is read in several contexts that this change would not keep apart",
            site.word_text
        ),
        Some(Location {
            document: site.doc,
            range: site.word.into(),
        }),
    ))
}

/// A renotation target that keeps every draft site meaning what its original meant, with
/// `transform` applied to the originals it selects.
pub(super) fn keep_pitches<'a>(
    draft: &'a Draft<'a>,
    before: &'a State,
    after: &'a State,
    transform: &'a dyn Fn(&SiteVisit) -> Result<Option<Target>, Refusal>,
) -> impl Fn(usize, &SiteVisit) -> Result<Option<Target>, Refusal> + 'a {
    let indexes = (sites_by_word(before), sites_by_word(after));
    move |index, site| {
        let Some(original) = matching_original(draft, before, &indexes, index, site)? else {
            return Ok(None);
        };
        if let Some(target) = transform(original)? {
            return Ok(Some(target));
        }
        Ok(original.resolved.map(|pitch| Target { pitch, word: None }))
    }
}

/// The duration a draft event node should mean: what its original meant, or `transform`'s answer.
pub(super) fn keep_durations_from<'a>(
    draft: &'a Draft<'a>,
    before: &'a State,
    after: &'a State,
    transform: &'a dyn Fn(NodeKey, &DurationFact) -> Option<WrittenDuration>,
) -> impl Fn(NodeKey, &DurationFact) -> Result<Option<WrittenDuration>, Refusal> + 'a {
    let original_nodes = facts_by_node(before);
    let draft_nodes = facts_by_node(after);
    move |key, fact| {
        let doc = after.analysis.visits[key.visit].doc;
        let Some((origin_doc, origin_offset)) = draft.origin(doc, fact.range.start()) else {
            return Ok(None);
        };
        let originals: Vec<(NodeKey, &DurationFact)> = original_nodes
            .get(&(origin_doc, origin_offset))
            .map(|keys| {
                keys.iter()
                    .filter_map(|key| Some((*key, before.analysis.durations.get(key)?)))
                    .collect()
            })
            .unwrap_or_default();
        if originals.is_empty() {
            return Ok(None);
        }
        let peers: &[NodeKey] = draft_nodes
            .get(&(doc, key.offset))
            .map_or(&[], Vec::as_slice);
        let rank = peers
            .iter()
            .position(|candidate| *candidate == key)
            .unwrap_or(0);
        let (original_key, original) = if peers.len() == originals.len() {
            originals[rank]
        } else if originals
            .iter()
            .all(|(_, fact)| fact.effective == originals[0].1.effective)
        {
            originals[0]
        } else {
            return Err(refusal(
                RefusalKind::AmbiguousSemantics,
                "several-visits",
                "this text is read more than once, with different durations each time",
                Some(Location {
                    document: doc,
                    range: fact.range.into(),
                }),
            ));
        };
        Ok(Some(
            transform(original_key, original).unwrap_or(original.effective),
        ))
    }
}

/// Whether `event` is in `doc` and starts inside `range`.
pub(super) fn event_in(doc: usize, range: TextRange) -> impl Fn(&Event) -> bool {
    move |event| event.doc == doc && range.contains_range(event.range)
}

#[cfg(test)]
pub(super) fn event_in_for_tests(doc: usize, range: TextRange) -> impl Fn(&Event) -> bool {
    event_in(doc, range)
}

/// The language in force where `offset` of `doc` is read, from the lexical pass.
pub(super) fn language_at(state: &State, doc: usize, offset: TextSize) -> String {
    let mut language = crate::music::DEFAULT_LANGUAGE.to_owned();
    let mut best: Option<TextSize> = None;
    for site in &state.analysis.sites {
        if site.doc == doc
            && site.word.start() <= offset
            && best.is_none_or(|best| site.word.start() >= best)
        {
            best = Some(site.word.start());
            language.clone_from(&site.language);
        }
    }
    if best.is_none() {
        // No word before it: the language of the document's first word, or the directive text.
        if let Some(root) = state.roots.get(doc) {
            for directive in root
                .descendants()
                .filter_map(<crate::ast::LanguageDirective as crate::ast::AstNode>::cast)
            {
                if <crate::ast::LanguageDirective as crate::ast::AstNode>::syntax(&directive)
                    .text_range()
                    .start()
                    <= offset
                {
                    if let Some(value) = directive.language() {
                        language = value.value();
                    }
                }
            }
        }
    }
    language
}

pub(super) fn plural(count: usize, one: &str, many: &str) -> String {
    if count == 1 {
        format!("1 {one}")
    } else {
        format!("{count} {many}")
    }
}
