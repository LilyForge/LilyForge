// SPDX-License-Identifier: MIT OR Apache-2.0

//! What transformations exist and what they ask for — the data a command palette, a parameter
//! dialog and `lilyforge transform list` are all built from, so none of them keeps its own copy.

use serde::Serialize;

/// The kind of value a parameter takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ParameterKind {
    /// A pitch written as LilyPond does, in the document's language: `c'`, `es,`.
    Pitch,
    /// An interval name: `M3`, `-m2`.
    Interval,
    /// A ratio: `3/2`, `2`.
    Ratio,
    /// A variable name.
    Name,
    /// An include path.
    Path,
    /// A whole number.
    Count,
    /// One of [`Parameter::choices`].
    Choice,
    /// On or off.
    Flag,
    /// Free text.
    Text,
}

/// One parameter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Parameter {
    /// The field name in [`super::Operation`]'s serialised form.
    pub name: &'static str,
    /// Its kind.
    pub kind: ParameterKind,
    /// Whether it must be given.
    pub required: bool,
    /// Allowed values for a [`ParameterKind::Choice`].
    pub choices: Vec<&'static str>,
    /// An English label.
    pub label: &'static str,
}

/// What a transformation needs from the editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Target {
    /// Selected music.
    Selection,
    /// A cursor inside a construct (`\relative`, a tuplet, a reference, a definition).
    Cursor,
    /// The whole document.
    Document,
}

/// One transformation, described.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationInfo {
    /// The `operation` tag in [`super::Operation`]'s serialised form.
    pub id: &'static str,
    /// Its family: `pitch`, `rhythm` or `structure`.
    pub family: &'static str,
    /// An English title.
    pub title: &'static str,
    /// What it needs.
    pub target: Target,
    /// Whether it claims to preserve pitches, durations and moments.
    pub preserves_meaning: bool,
    /// Its parameters.
    pub parameters: Vec<Parameter>,
}

fn parameter(
    name: &'static str,
    kind: ParameterKind,
    required: bool,
    label: &'static str,
) -> Parameter {
    Parameter {
        name,
        kind,
        required,
        choices: Vec::new(),
        label,
    }
}

fn choice(name: &'static str, choices: &[&'static str], label: &'static str) -> Parameter {
    Parameter {
        name,
        kind: ParameterKind::Choice,
        required: true,
        choices: choices.to_vec(),
        label,
    }
}

fn info(
    id: &'static str,
    family: &'static str,
    title: &'static str,
    target: Target,
    preserves_meaning: bool,
    parameters: Vec<Parameter>,
) -> OperationInfo {
    OperationInfo {
        id,
        family,
        title,
        target,
        preserves_meaning,
        parameters,
    }
}

/// Every transformation, in the order `docs/TRANSFORMATIONS.md` lists them.
#[must_use]
#[allow(clippy::too_many_lines)] // A table: one entry per operation.
pub fn operations() -> Vec<OperationInfo> {
    use ParameterKind as K;
    use Target::{Cursor, Document, Selection};
    vec![
        info(
            "transpose",
            "pitch",
            "Transpose from one pitch to another",
            Selection,
            false,
            vec![
                parameter("from", K::Pitch, true, "From"),
                parameter("to", K::Pitch, true, "To"),
            ],
        ),
        info(
            "transpose-interval",
            "pitch",
            "Transpose by an interval",
            Selection,
            false,
            vec![parameter("interval", K::Interval, true, "Interval")],
        ),
        info(
            "to-absolute",
            "pitch",
            "Convert to absolute pitches",
            Cursor,
            true,
            Vec::new(),
        ),
        info(
            "to-relative",
            "pitch",
            "Convert to \\relative",
            Cursor,
            true,
            vec![parameter("reference", K::Pitch, false, "Reference pitch")],
        ),
        info(
            "change-language",
            "pitch",
            "Change note-name language",
            Document,
            true,
            vec![parameter("language", K::Text, true, "Language")],
        ),
        info(
            "respell",
            "pitch",
            "Respell pitches",
            Selection,
            true,
            vec![choice(
                "policy",
                &["sharps", "flats", "simplest"],
                "Spelling",
            )],
        ),
        info(
            "scale-durations",
            "rhythm",
            "Scale durations",
            Selection,
            false,
            vec![parameter("factor", K::Ratio, true, "Factor")],
        ),
        info(
            "make-durations-explicit",
            "rhythm",
            "Make durations explicit",
            Selection,
            true,
            Vec::new(),
        ),
        info(
            "remove-redundant-durations",
            "rhythm",
            "Remove redundant durations",
            Selection,
            true,
            Vec::new(),
        ),
        info(
            "wrap-tuplet",
            "rhythm",
            "Wrap in a tuplet",
            Selection,
            false,
            vec![
                parameter("ratio", K::Ratio, true, "Ratio"),
                choice("form", &["tuplet", "times"], "Command"),
            ],
        ),
        info(
            "unwrap-tuplet",
            "rhythm",
            "Remove a tuplet",
            Cursor,
            false,
            Vec::new(),
        ),
        info(
            "join-tied-notes",
            "rhythm",
            "Join tied notes into dotted notes",
            Selection,
            true,
            Vec::new(),
        ),
        info(
            "split-dotted-notes",
            "rhythm",
            "Split dotted notes into tied notes",
            Selection,
            true,
            Vec::new(),
        ),
        info(
            "extract-variable",
            "structure",
            "Extract variable",
            Selection,
            true,
            vec![parameter("name", K::Name, true, "Name")],
        ),
        info(
            "inline-variable",
            "structure",
            "Inline variable",
            Cursor,
            true,
            vec![parameter(
                "removeDefinition",
                K::Flag,
                false,
                "Remove the definition",
            )],
        ),
        info(
            "move-definition",
            "structure",
            "Move definition to an included file",
            Cursor,
            true,
            vec![parameter("include", K::Path, true, "Include path")],
        ),
        info(
            "wrap",
            "structure",
            "Wrap in a scaffold",
            Selection,
            true,
            vec![
                choice(
                    "scaffold",
                    &["relative", "transpose", "repeat", "tag", "voice", "context"],
                    "Scaffold",
                ),
                parameter("reference", K::Pitch, false, "Reference pitch"),
                parameter("from", K::Pitch, false, "From"),
                parameter("to", K::Pitch, false, "To"),
                parameter("kind", K::Text, false, "Repeat kind"),
                parameter("count", K::Count, false, "Repeat count"),
                parameter("name", K::Text, false, "Name"),
                parameter("context", K::Text, false, "Context"),
            ],
        ),
    ]
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::super::{Operation, Scaffold, TupletForm};
    use super::*;
    use crate::music::transpose::SpellingPolicy;

    /// One of every operation, so a new variant without a catalogue entry fails here.
    fn one_of_each() -> Vec<Operation> {
        let text = String::new;
        vec![
            Operation::Transpose {
                from: text(),
                to: text(),
            },
            Operation::TransposeInterval { interval: text() },
            Operation::ToAbsolute,
            Operation::ToRelative { reference: None },
            Operation::ChangeLanguage { language: text() },
            Operation::Respell {
                policy: SpellingPolicy::Sharps,
            },
            Operation::ScaleDurations { factor: text() },
            Operation::MakeDurationsExplicit,
            Operation::RemoveRedundantDurations,
            Operation::WrapTuplet {
                ratio: text(),
                form: TupletForm::Tuplet,
            },
            Operation::UnwrapTuplet,
            Operation::JoinTiedNotes,
            Operation::SplitDottedNotes,
            Operation::ExtractVariable { name: text() },
            Operation::InlineVariable {
                remove_definition: false,
            },
            Operation::MoveDefinition { include: text() },
            Operation::Wrap(Scaffold::Tag { name: text() }),
        ]
    }

    #[test]
    fn the_catalogue_and_the_operations_are_the_same_list() {
        let catalogue: Vec<&str> = operations().iter().map(|entry| entry.id).collect();
        let operations: Vec<&str> = one_of_each().iter().map(Operation::id).collect();
        assert_eq!(catalogue, operations);
    }
}
