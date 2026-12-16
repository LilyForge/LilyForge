// SPDX-License-Identifier: MIT OR Apache-2.0

//! Source structure: extract, inline and move definitions; wrap music in scaffolds.

use lilycore::span::{TextRange, TextSize};

use super::super::draft::{Draft, State};
use super::super::renotate::parse_pitch;
use super::super::select::{self, command_name, covering, enclosing, items};
use super::super::verify::Claim;
use super::super::{
    assumption, refusal, Location, Operation, Refusal, RefusalKind, Scaffold, TransformInput,
    TransformPlan,
};
use super::rhythm::settle_durations;
use super::{conclude, event_in, language_at, plural, refuse_opaque, Report};
use crate::ast::{Assignment, AstNode};
use crate::builtins::db::is_extra_command;
use crate::music::analysis::{DurationFact, NodeKey, OctaveMode, WrittenDuration};
use crate::music::transpose::{transpose, Interval};
use crate::music::Pitch;
use crate::syntax::{SyntaxElement, SyntaxKind, SyntaxNode, SyntaxToken};

fn invalid(reason: &str, message: &str) -> Refusal {
    refusal(RefusalKind::InvalidParameter, reason, message, None)
}

fn none(_: NodeKey, _: &DurationFact) -> Option<WrittenDuration> {
    None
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

/// `range` extended over the line break (and one blank line) that follows it.
fn with_trailing_newlines(text: &str, range: TextRange) -> TextRange {
    let rest = text.get(range.end().to_usize()..).unwrap_or("");
    let spaces = rest.len() - rest.trim_start_matches([' ', '\t']).len();
    let after_spaces = &rest[spaces..];
    let newlines = after_spaces
        .chars()
        .take_while(|ch| *ch == '\n' || *ch == '\r')
        .count()
        .min(2);
    if newlines == 0 {
        return range;
    }
    TextRange::new(
        range.start(),
        range.end().saturating_add(select::size(spaces + newlines)),
    )
    .unwrap_or(range)
}

/// Whether `name` can be a new variable: letters only, and nothing LilyPond already reads
/// differently — a note name in any language, a builtin command, an existing definition.
fn check_name(state: &State, input: TransformInput<'_>, name: &str) -> Result<(), Refusal> {
    if name.is_empty() || name.len() > 64 || !name.chars().all(|ch| ch.is_ascii_alphabetic()) {
        return Err(invalid(
            "name",
            &format!("`{name}` is not a variable name: use letters only"),
        ));
    }
    let db = input.db;
    if db.pitch_languages().iter().any(|language| {
        db.pitch_names(language)
            .is_some_and(|table| table.get(name).is_some())
    }) || matches!(name, "r" | "R" | "s" | "S" | "q")
    {
        return Err(invalid(
            "name",
            &format!("`{name}` is a note name, which LilyPond would read as a note"),
        ));
    }
    if db.music_function(name).is_some()
        || db.predefined_music_event(name).is_some()
        || db.markup_command(name).is_some()
        || is_extra_command(name)
    {
        return Err(invalid(
            "name",
            &format!("`\\{name}` is already a LilyPond command"),
        ));
    }
    if state
        .analysis
        .definitions
        .iter()
        .any(|definition| definition.name == name)
    {
        return Err(invalid("name", &format!("`{name}` is already defined")));
    }
    Ok(())
}

#[allow(clippy::too_many_lines)] // Validate, move, keep durations, report: one extraction.
pub(super) fn extract(
    input: TransformInput<'_>,
    operation: &Operation,
    name: &str,
) -> Result<TransformPlan, Refusal> {
    let mut draft = Draft::new(input);
    let before = draft.original_state();
    check_name(&before, input, name)?;
    let doc = input.document;
    let root = &before.roots[doc];
    let text = &before.texts[doc];
    let selected = items(root, text, doc, input.selection)?;
    let region = selected.range;
    let item = top_level(&covering(root, region)).ok_or_else(|| {
        refusal(
            RefusalKind::UnsupportedSyntax,
            "top-level",
            "the selection is not inside a definition or a score",
            None,
        )
    })?;
    // A whole top-level music item can become `\name` on its own; a whole definition cannot.
    if item.text_range() == region && item.kind() == SyntaxKind::Assignment {
        return Err(refusal(
            RefusalKind::UnsupportedSyntax,
            "whole-item",
            "the selection is a whole definition; extract part of its music instead",
            None,
        ));
    }
    let region_text = text
        .get(region.start().to_usize()..region.end().to_usize())
        .unwrap_or("")
        .to_owned();
    let braced = selected.nodes.len() == 1
        && matches!(
            selected.nodes[0].kind(),
            SyntaxKind::SequentialMusic | SyntaxKind::SimultaneousMusic
        )
        && selected.nodes[0].text_range() == region;
    // The later edit first, so the earlier offset stays valid.
    draft.replace(doc, region, &format!("\\{name}"));
    let at = item.text_range().start();
    let suffix = if braced { "\n\n" } else { " }\n\n" };
    draft.replace(doc, TextRange::empty(at), suffix);
    draft.insert_copy(doc, at, &region_text, (doc, region.start()));
    draft.replace(
        doc,
        TextRange::empty(at),
        &if braced {
            format!("{name} = ")
        } else {
            format!("{name} = {{ ")
        },
    );
    let kept = settle_durations(
        &mut draft,
        &before,
        doc,
        TextRange::empty(TextSize::from(0)),
        &none,
    )?;
    let events = before
        .analysis
        .roots
        .iter()
        .flat_map(|root| root.events.iter())
        .filter(|event| event.doc == doc && region.contains_range(event.range))
        .count();
    let mut summary = vec![
        format!(
            "Moved {} into a new variable `{name}`",
            plural(events, "event", "events")
        ),
        format!("Replaced the selection with `\\{name}`"),
    ];
    if kept > 0 {
        summary.push(format!(
            "Wrote {} so no note's length depends on the move",
            plural(kept, "duration", "durations")
        ));
    }
    let mut assumptions = Vec::new();
    if before.analysis.sites.iter().any(|site| {
        site.doc == doc
            && region.contains_range(site.word)
            && matches!(site.mode, OctaveMode::Relative { .. })
    }) {
        assumptions.push(assumption(
            "relative-variable",
            &format!("`{name}` holds `\\relative` notes: it means the same pitches only where `\\relative` surrounds it, as it does where it is used now"),
        ));
    }
    let inside = event_in(doc, region);
    conclude(
        &draft,
        operation,
        &before,
        Report {
            title: format!("Extract variable `{name}`"),
            summary,
            assumptions,
            claim: Claim::Identity,
        },
        &inside,
        None,
        None,
    )
}

/// The command word at `offset`, if it names something.
fn command_word_at(root: &SyntaxNode, offset: TextSize) -> Option<SyntaxToken> {
    let node = covering(root, TextRange::empty(offset));
    let mut current = Some(node);
    while let Some(candidate) = current {
        for element in candidate.children_with_tokens() {
            if let SyntaxElement::Token(token) = element {
                if token.kind() == SyntaxKind::CommandWord
                    && token.text_range().start() <= offset
                    && offset <= token.text_range().end()
                {
                    return Some(token);
                }
            }
        }
        current = candidate.parent();
    }
    None
}

fn is_self_delimiting(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::SequentialMusic
            | SyntaxKind::SimultaneousMusic
            | SyntaxKind::ChordEvent
            | SyntaxKind::NoteEvent
            | SyntaxKind::MusicFunctionCall
            | SyntaxKind::NewContextExpr
            | SyntaxKind::RepeatExpr
            | SyntaxKind::TupletExpr
            | SyntaxKind::MarkupExpr
            | SyntaxKind::SchemeExpr
    )
}

#[allow(clippy::too_many_lines)] // Each check is a separate way pasting a value in place changes its meaning.
pub(super) fn inline(
    input: TransformInput<'_>,
    operation: &Operation,
    remove_definition: bool,
) -> Result<TransformPlan, Refusal> {
    let mut draft = Draft::new(input);
    let before = draft.original_state();
    let doc = input.document;
    let root = &before.roots[doc];
    let cursor = select::trimmed(&before.texts[doc], input.selection).start();
    let token = command_word_at(root, cursor).ok_or_else(|| {
        refusal(
            RefusalKind::UnsupportedSyntax,
            "no-reference",
            "the cursor is not on a `\\variable` reference",
            None,
        )
    })?;
    let name = token.text().trim_start_matches('\\').to_owned();
    let location = Some(Location {
        document: doc,
        range: token.text_range().into(),
    });
    let visits: Vec<usize> = before
        .analysis
        .visits
        .iter()
        .enumerate()
        .filter(|(_, visit)| visit.doc == doc)
        .map(|(index, _)| index)
        .collect();
    let mut meanings: Vec<Option<(usize, TextRange)>> = visits
        .iter()
        .map(|visit| {
            let key = NodeKey {
                visit: *visit,
                offset: token.text_range().start(),
            };
            before
                .analysis
                .resolve(&name, key)
                .map(|definition| (definition.doc, definition.range))
        })
        .collect();
    meanings.dedup();
    if meanings.len() > 1 {
        return Err(refusal(
            RefusalKind::AmbiguousSemantics,
            "several-definitions",
            &format!("`\\{name}` means different definitions where this file is read"),
            location,
        ));
    }
    let Some(Some((definition_doc, definition_range))) = meanings.first().copied() else {
        return Err(refusal(
            RefusalKind::UnsupportedSyntax,
            "not-a-variable",
            &format!("`\\{name}` is not a variable defined in this project"),
            location,
        ));
    };
    if !input
        .documents
        .get(definition_doc)
        .is_some_and(|document| document.project_owned)
    {
        return Err(refusal(
            RefusalKind::NotProjectOwned,
            "not-project-owned",
            &format!("`{name}` is defined in a file the project does not own"),
            location,
        ));
    }
    let definition_root = &before.roots[definition_doc];
    let assignment =
        Assignment::cast(covering(definition_root, definition_range)).ok_or_else(|| {
            refusal(
                RefusalKind::UnsupportedSyntax,
                "not-a-variable",
                "the definition could not be read",
                location,
            )
        })?;
    let value = assignment.value().ok_or_else(|| {
        refusal(
            RefusalKind::UnsupportedSyntax,
            "no-value",
            &format!("`{name}` has no value"),
            location,
        )
    })?;
    let value_range = value.text_range();
    let delimited = match &value {
        SyntaxElement::Node(node) => is_self_delimiting(node.kind()),
        SyntaxElement::Token(token) => matches!(
            token.kind(),
            SyntaxKind::String | SyntaxKind::Unsigned | SyntaxKind::CommandWord
        ),
    };
    if !delimited {
        return Err(refusal(
            RefusalKind::UnsupportedSyntax,
            "not-delimited",
            &format!("the value of `{name}` is not one self-contained expression, so pasting it in place might not read the same"),
            location,
        ));
    }
    let value_text = before.texts[definition_doc]
        .get(value_range.start().to_usize()..value_range.end().to_usize())
        .unwrap_or("")
        .to_owned();
    // What the value refers to must mean the same at the reference as at the definition.
    if let SyntaxElement::Node(node) = &value {
        for inner in node.descendants() {
            for element in inner.children_with_tokens() {
                let SyntaxElement::Token(word) = element else {
                    continue;
                };
                if word.kind() != SyntaxKind::CommandWord {
                    continue;
                }
                let inner_name = word.text().trim_start_matches('\\');
                if inner_name == name {
                    return Err(refusal(
                        RefusalKind::UnsupportedSyntax,
                        "recursive",
                        &format!("`{name}` refers to itself"),
                        location,
                    ));
                }
                let definition_visit = before
                    .analysis
                    .visits
                    .iter()
                    .position(|visit| visit.doc == definition_doc)
                    .unwrap_or(0);
                let there = before
                    .analysis
                    .resolve(
                        inner_name,
                        NodeKey {
                            visit: definition_visit,
                            offset: word.text_range().start(),
                        },
                    )
                    .map(|definition| definition.range);
                let here = visits.first().and_then(|visit| {
                    before
                        .analysis
                        .resolve(
                            inner_name,
                            NodeKey {
                                visit: *visit,
                                offset: token.text_range().start(),
                            },
                        )
                        .map(|definition| definition.range)
                });
                if there.is_some() && there != here {
                    return Err(refusal(
                        RefusalKind::AmbiguousSemantics,
                        "shadowed",
                        &format!("`\\{inner_name}` inside `{name}` would mean a different definition at the reference"),
                        location,
                    ));
                }
            }
        }
    }
    if language_at(&before, definition_doc, value_range.start())
        != language_at(&before, doc, token.text_range().start())
    {
        return Err(refusal(
            RefusalKind::AmbiguousSemantics,
            "language-differs",
            &format!(
                "`{name}` is written in a different note-name language than the place it is used"
            ),
            location,
        ));
    }
    let references: usize = before
        .roots
        .iter()
        .map(|root| {
            root.descendants()
                .flat_map(|node| node.children_with_tokens().collect::<Vec<_>>())
                .filter(|element| {
                    element.as_token().is_some_and(|word| {
                        word.kind() == SyntaxKind::CommandWord
                            && word.text().trim_start_matches('\\') == name
                    })
                })
                .count()
        })
        .sum();
    if remove_definition && references != 1 {
        return Err(invalid(
            "still-used",
            &format!("`{name}` is used {references} times; its definition can only be removed with its last use"),
        ));
    }
    let removal = remove_definition.then(|| {
        let statement = assignment.syntax().text_range();
        with_trailing_newlines(&before.texts[definition_doc], statement)
    });
    let reference_range = token.text_range();
    let apply_reference = |draft: &mut Draft<'_>| {
        draft.replace(doc, reference_range, "");
        draft.insert_copy(
            doc,
            reference_range.start(),
            &value_text,
            (definition_doc, value_range.start()),
        );
    };
    match removal {
        Some(range) if definition_doc == doc && range.start() > reference_range.start() => {
            draft.replace(doc, range, "");
            apply_reference(&mut draft);
        }
        Some(range) => {
            apply_reference(&mut draft);
            draft.replace(definition_doc, range, "");
        }
        None => apply_reference(&mut draft),
    }
    let kept = settle_durations(
        &mut draft,
        &before,
        doc,
        TextRange::empty(TextSize::from(0)),
        &none,
    )?;
    let mut summary = vec![format!("Replaced `\\{name}` with its value")];
    if remove_definition {
        summary.push(format!(
            "Removed the definition of `{name}`, which nothing else used"
        ));
    }
    if kept > 0 {
        summary.push(format!(
            "Wrote {} so no note's length depends on where the value now stands",
            plural(kept, "duration", "durations")
        ));
    }
    let inside = |_: &crate::music::analysis::Event| false;
    conclude(
        &draft,
        operation,
        &before,
        Report {
            title: format!("Inline `\\{name}`"),
            summary,
            assumptions: Vec::new(),
            claim: Claim::Identity,
        },
        &inside,
        None,
        None,
    )
}

#[allow(clippy::too_many_lines)] // A new file and an existing one are two cases of the same move.
pub(super) fn move_definition(
    input: TransformInput<'_>,
    operation: &Operation,
    include: &str,
) -> Result<TransformPlan, Refusal> {
    let include = include.trim();
    let extension_ok = std::path::Path::new(include)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            ["ly", "ily", "lyi"]
                .iter()
                .any(|allowed| extension.eq_ignore_ascii_case(allowed))
        });
    if include.is_empty() || include.contains(['"', '\\', '\n', '\r']) || !extension_ok {
        return Err(invalid(
            "include",
            &format!("`{include}` is not an include path ending in `.ly`, `.ily` or `.lyi`"),
        ));
    }
    let mut draft = Draft::new(input);
    let before = draft.original_state();
    let doc = input.document;
    let root = &before.roots[doc];
    let text = &before.texts[doc];
    let cursor = select::trimmed(text, input.selection);
    let statement = enclosing(root, cursor, |node| {
        node.kind() == SyntaxKind::Assignment
            && node
                .parent()
                .is_some_and(|parent| parent.kind() == SyntaxKind::SourceFile)
    })
    .ok_or_else(|| {
        refusal(
            RefusalKind::UnsupportedSyntax,
            "no-definition",
            "the cursor is not on a top-level definition",
            None,
        )
    })?;
    let name = Assignment::cast(statement.clone())
        .and_then(|assignment| assignment.name())
        .map(|token| token.text().to_owned())
        .unwrap_or_default();
    let key = (input.resolve_include)(&input.documents[doc].key, include).ok_or_else(|| {
        invalid(
            "include",
            &format!(
                "`{include}` cannot be resolved from `{}`",
                input.documents[doc].key
            ),
        )
    })?;
    let statement_range = statement.text_range();
    let statement_text = text
        .get(statement_range.start().to_usize()..statement_range.end().to_usize())
        .unwrap_or("")
        .to_owned();
    let existing = input
        .documents
        .iter()
        .position(|document| document.key == key);
    let mut summary = match existing {
        None => {
            let version = root
                .children()
                .find(|node| node.kind() == SyntaxKind::Version)
                .map(|node| format!("{}\n\n", node.text()))
                .unwrap_or_default();
            draft.replace(doc, statement_range, &format!("\\include \"{include}\""));
            let created = draft.create(key.clone(), String::new());
            draft.replace(created, TextRange::empty(TextSize::from(0)), "\n");
            draft.insert_copy(
                created,
                TextSize::from(0),
                &statement_text,
                (doc, statement_range.start()),
            );
            draft.replace(created, TextRange::empty(TextSize::from(0)), &version);
            vec![
                format!("Moved `{name}` into a new file `{include}`"),
                format!("Put `\\include \"{include}\"` where the definition was, so everything is read in the same order"),
            ]
        }
        Some(target) => {
            let include_statement = root
                .descendants()
                .filter(|node| node.kind() == SyntaxKind::IncludeStmt)
                .find(|node| {
                    input.documents[doc]
                        .includes
                        .get(&node.text_range().start())
                        == Some(&target)
                });
            let Some(include_statement) =
                include_statement.filter(|node| node.text_range().end() <= statement_range.start())
            else {
                return Err(refusal(
                    RefusalKind::UnsupportedSyntax,
                    "not-included-before",
                    &format!("`{include}` exists but is not included before the definition; include it there first"),
                    None,
                ));
            };
            if before
                .analysis
                .definitions
                .iter()
                .any(|definition| definition.doc == target && definition.name == name)
            {
                return Err(invalid(
                    "include",
                    &format!("`{include}` already defines `{name}`"),
                ));
            }
            if language_at(&before, doc, include_statement.text_range().start())
                != language_at(&before, doc, statement_range.start())
            {
                return Err(refusal(
                    RefusalKind::AmbiguousSemantics,
                    "language-differs",
                    "the note-name language changes between the include and the definition",
                    None,
                ));
            }
            for inner in statement.descendants() {
                for element in inner.children_with_tokens() {
                    let SyntaxElement::Token(word) = element else {
                        continue;
                    };
                    if word.kind() != SyntaxKind::CommandWord {
                        continue;
                    }
                    let inner_name = word.text().trim_start_matches('\\');
                    let between = before.analysis.definitions.iter().any(|definition| {
                        definition.name == inner_name
                            && definition.doc == doc
                            && definition.range.start() > include_statement.text_range().start()
                            && definition.range.end() <= statement_range.start()
                    });
                    if between {
                        return Err(refusal(
                            RefusalKind::AmbiguousSemantics,
                            "defined-between",
                            &format!("`{name}` uses `\\{inner_name}`, which is defined after the include"),
                            None,
                        ));
                    }
                }
            }
            let target_text = &before.texts[target];
            let end = select::size(target_text.len());
            let lead = if target_text.is_empty() || target_text.ends_with("\n\n") {
                ""
            } else if target_text.ends_with('\n') {
                "\n"
            } else {
                "\n\n"
            };
            draft.replace(doc, with_trailing_newlines(text, statement_range), "");
            draft.replace(target, TextRange::empty(end), "\n");
            draft.insert_copy(target, end, &statement_text, (doc, statement_range.start()));
            draft.replace(target, TextRange::empty(end), lead);
            vec![format!(
                "Moved `{name}` to the end of `{include}`, which is already included before it"
            )]
        }
    };
    let kept = settle_durations(
        &mut draft,
        &before,
        doc,
        TextRange::empty(TextSize::from(0)),
        &none,
    )?;
    if kept > 0 {
        summary.push(format!(
            "Wrote {} so no note's length depends on the move",
            plural(kept, "duration", "durations")
        ));
    }
    let inside = |_: &crate::music::analysis::Event| false;
    conclude(
        &draft,
        operation,
        &before,
        Report {
            title: format!("Move `{name}` to `{include}`"),
            summary,
            assumptions: Vec::new(),
            claim: Claim::Identity,
        },
        &inside,
        None,
        None,
    )
}

fn plain(value: &str) -> bool {
    !value.is_empty() && !value.contains(['"', '\\', '\n', '\r', '#', '{', '}'])
}

#[allow(clippy::too_many_lines)] // One validation per scaffold, then one shared edit.
pub(super) fn wrap(
    input: TransformInput<'_>,
    operation: &Operation,
    scaffold: &Scaffold,
) -> Result<TransformPlan, Refusal> {
    if let Scaffold::Relative { reference } = scaffold {
        return super::pitch::to_relative(input, operation, reference.as_deref());
    }
    let mut draft = Draft::new(input);
    let before = draft.original_state();
    let doc = input.document;
    let root = &before.roots[doc];
    let selected = items(root, &before.texts[doc], doc, input.selection)?;
    let region = selected.range;
    let language = language_at(&before, doc, region.start());
    let mut interval = None;
    let (prefix, title, claim_kind) = match scaffold {
        Scaffold::Relative { .. } => unreachable_relative(),
        Scaffold::Transpose { from, to } => {
            let from_pitch = parse_pitch(input.db, &language, from).ok_or_else(|| {
                invalid("pitch", &format!("`{from}` is not a pitch in `{language}`"))
            })?;
            let to_pitch = parse_pitch(input.db, &language, to).ok_or_else(|| {
                invalid("pitch", &format!("`{to}` is not a pitch in `{language}`"))
            })?;
            if before.analysis.sites.iter().any(|site| {
                site.doc == doc
                    && region.contains_range(site.word)
                    && matches!(site.mode, OctaveMode::Relative { .. })
            }) {
                return Err(refusal(
                    RefusalKind::AmbiguousSemantics,
                    "transpose-inside-relative",
                    "the music is inside `\\relative`, which LilyPond would apply after the transposition; transpose the notes instead",
                    None,
                ));
            }
            refuse_opaque(&before, doc, region)?;
            interval = Some(Interval::between(from_pitch, to_pitch));
            (
                format!("\\transpose {} {}", from.trim(), to.trim()),
                "Wrap in `\\transpose`".to_owned(),
                "transpose",
            )
        }
        Scaffold::Repeat { kind, count } => {
            if !matches!(
                kind.as_str(),
                "volta" | "unfold" | "percent" | "tremolo" | "segno"
            ) || !(1..=64).contains(count)
            {
                return Err(invalid(
                    "repeat",
                    &format!(
                        "`\\repeat {kind} {count}` is not a repeat this transformation writes"
                    ),
                ));
            }
            (
                format!("\\repeat {kind} {count}"),
                "Wrap in `\\repeat`".to_owned(),
                "repeat",
            )
        }
        Scaffold::Tag { name } => {
            let valid = name
                .chars()
                .next()
                .is_some_and(|ch| ch.is_ascii_alphabetic())
                && name
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_');
            if !valid {
                return Err(invalid("tag", &format!("`{name}` is not a tag name")));
            }
            (
                format!("\\tag #'{name}"),
                "Wrap in `\\tag`".to_owned(),
                "identity",
            )
        }
        Scaffold::Voice { name } => {
            let named = match name.as_deref().map(str::trim) {
                Some(name) if !name.is_empty() => {
                    if !plain(name) {
                        return Err(invalid("name", &format!("`{name}` is not a context name")));
                    }
                    format!(" = \"{name}\"")
                }
                _ => String::new(),
            };
            (
                format!("\\new Voice{named}"),
                "Wrap in a new voice".to_owned(),
                "context",
            )
        }
        Scaffold::Context { context, name } => {
            if input.db.context(context).is_none() {
                return Err(invalid(
                    "context",
                    &format!("`{context}` is not a context this LilyPond release defines"),
                ));
            }
            let named = match name.as_deref().map(str::trim) {
                Some(name) if !name.is_empty() => {
                    if !plain(name) {
                        return Err(invalid("name", &format!("`{name}` is not a context name")));
                    }
                    format!(" = \"{name}\"")
                }
                _ => String::new(),
            };
            (
                format!("\\new {context}{named}"),
                format!("Wrap in a new `{context}`"),
                "context",
            )
        }
    };
    if claim_kind == "context" {
        refuse_crossing_ties(&before, doc, region)?;
    }
    let single_block = selected.nodes.len() == 1
        && selected.nodes[0].kind() == SyntaxKind::SequentialMusic
        && selected.nodes[0].text_range() == region;
    if single_block {
        draft.replace(doc, TextRange::empty(region.start()), &format!("{prefix} "));
    } else {
        draft.replace(doc, TextRange::empty(region.end()), " }");
        draft.replace(
            doc,
            TextRange::empty(region.start()),
            &format!("{prefix} {{ "),
        );
    }
    let kept = settle_durations(&mut draft, &before, doc, region, &none)?;
    let mut summary = vec![format!("Wrapped the selection in `{prefix}`")];
    if kept > 0 {
        summary.push(format!("Wrote {}", plural(kept, "duration", "durations")));
    }
    let map = move |pitch: Pitch| interval.map_or(pitch, |interval| transpose(pitch, interval));
    let claim = match claim_kind {
        "transpose" => Claim::Pitches(&map),
        "repeat" => Claim::NotClaimed(
            "a repeat plays the selection more than once; it deliberately changes the music"
                .to_owned(),
        ),
        _ => Claim::Identity,
    };
    let mut assumptions = Vec::new();
    if claim_kind == "context" {
        assumptions.push(assumption(
            "new-context",
            "settings made before the selection in the enclosing voice (stem direction, `\\voiceOne`) do not carry into the new context",
        ));
    }
    let inside = event_in(doc, region);
    conclude(
        &draft,
        operation,
        &before,
        Report {
            title,
            summary,
            assumptions,
            claim,
        },
        &inside,
        None,
        None,
    )
}

fn unreachable_relative() -> (String, String, &'static str) {
    (String::new(), String::new(), "identity")
}

/// A tie or its end across the edge of a new context would not connect.
fn refuse_crossing_ties(state: &State, doc: usize, region: TextRange) -> Result<(), Refusal> {
    for root in &state.analysis.roots {
        let mut previous_inside: Option<bool> = None;
        let mut previous_tied = false;
        for event in root.events.iter().filter(|event| event.doc == doc) {
            let inside = region.contains_range(event.range);
            if previous_tied && previous_inside.is_some_and(|was| was != inside) {
                return Err(refusal(
                    RefusalKind::UnsupportedSyntax,
                    "tie-across-context",
                    "a tie crosses the edge of the selection, and would not connect across a new context",
                    Some(Location {
                        document: doc,
                        range: event.range.into(),
                    }),
                ));
            }
            previous_inside = Some(inside);
            previous_tied = event.tied;
        }
    }
    let _ = command_name;
    Ok(())
}
