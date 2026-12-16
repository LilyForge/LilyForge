// SPDX-License-Identifier: MIT OR Apache-2.0

//! Writing pitches: given the pitch every note word should *mean*, the word and octave marks that
//! mean it where the word stands.
//!
//! The octave marks a note needs depend on its octave mode, and in `\relative` mode on the pitch of
//! the note it is read against — which a transformation may itself have changed, or which a new
//! `\relative` wrapper introduced. So marks are never adjusted by a delta: every affected word's
//! marks are computed from scratch against the desired pitch of its reference, using the same
//! reference chain [`crate::music::analysis`] recorded. A word the analysis evaluated in more than
//! one context (a variable used twice) must come out the same in all of them, or the whole
//! transformation is refused.

use std::collections::BTreeMap;

use lilycore::span::{TextRange, TextSize};
use lilycore::text::TextEdit;

use super::draft::State;
use super::{refusal, Location, Refusal, RefusalKind};
use crate::builtins::BuiltinDb;
use crate::music::analysis::{OctaveMode, Reference, SiteVisit};
use crate::music::relative::nearest_octave;
use crate::music::transpose::{spelling_for, spells};
use crate::music::{Pitch, Rational, DEFAULT_LANGUAGE};

/// What a word should mean.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Target {
    /// The pitch, before any enclosing transposition.
    pub(crate) pitch: Pitch,
    /// The word to write, or `None` to keep the current one when it still spells `pitch` and use
    /// the language's own spelling otherwise.
    pub(crate) word: Option<String>,
}

/// What a site visit should mean: `Ok(Some(target))` to change it, `Ok(None)` to keep it.
pub(crate) type DesiredPitch<'a> =
    dyn Fn(usize, &SiteVisit) -> Result<Option<Target>, Refusal> + 'a;

/// The word range, new word, marks range, new mark count, and the first site visit needing them.
type Write = (TextRange, String, TextRange, i32, usize);

/// `f` below middle C.
fn default_reference() -> Pitch {
    Pitch {
        octave: -1,
        notename: 3,
        alteration: Rational::from_integer(0),
    }
}

/// Octave marks as text.
pub(crate) fn marks_text(count: i32) -> String {
    let mark = if count > 0 { '\'' } else { ',' };
    std::iter::repeat_n(mark, count.unsigned_abs() as usize).collect()
}

/// A pitch as absolute LilyPond text in `language`, or `None` if the language cannot spell it.
pub(crate) fn absolute_text(db: &BuiltinDb, language: &str, pitch: Pitch) -> Option<String> {
    let table = db.pitch_names(language)?;
    let word = spelling_for(table, pitch)?;
    let base = table.get(word)?;
    Some(format!("{word}{}", marks_text(pitch.octave - base.octave)))
}

/// Read `text` (`es'`, `c,,`) as an absolute pitch in `language`.
pub(crate) fn parse_pitch(db: &BuiltinDb, language: &str, text: &str) -> Option<Pitch> {
    let text = text.trim();
    let word_end = text.find(['\'', ',']).unwrap_or(text.len());
    let (word, marks) = text.split_at(word_end);
    if marks.chars().any(|ch| ch != '\'' && ch != ',') {
        return None;
    }
    let table = db.pitch_names(language)?;
    let base = table.get(word)?;
    let count: i32 = marks
        .chars()
        .map(|ch| if ch == '\'' { 1 } else { -1 })
        .sum();
    Some(Pitch {
        octave: base.octave + count,
        ..*base
    })
}

/// The edits that make every site mean its target.
///
/// `desired` answers for a site visit: `Ok(Some(target))` to change it, `Ok(None)` to keep what it
/// means now.
///
/// # Errors
///
/// When a language cannot spell a target, a changed word or reference is not known, or one word
/// would need different text in different contexts.
#[allow(clippy::too_many_lines)] // One pass over the site visits; splitting it would hide the reference chain.
pub(crate) fn renotate(
    db: &BuiltinDb,
    state: &State,
    desired: &DesiredPitch<'_>,
) -> Result<Vec<(usize, TextEdit)>, Refusal> {
    let sites = &state.analysis.sites;
    let mut targets: Vec<Option<Target>> = Vec::with_capacity(sites.len());
    for (index, site) in sites.iter().enumerate() {
        targets.push(desired(index, site)?);
    }
    let pitch_of = |index: usize| -> Option<Pitch> {
        targets[index]
            .as_ref()
            .map(|target| target.pitch)
            .or(sites[index].resolved)
    };
    let changed = |index: usize| {
        targets[index].as_ref().is_some_and(|target| {
            Some(target.pitch) != sites[index].resolved || target.word.is_some()
        })
    };

    let mut writes: BTreeMap<(usize, TextSize), Write> = BTreeMap::new();
    let mut unchanged = Vec::new();
    for (index, site) in sites.iter().enumerate() {
        let reference_changed = match (site.mode, site.reference) {
            (OctaveMode::Relative { scope }, Reference::ScopeStart) => {
                state.analysis.scopes[scope].start_site.is_some_and(changed)
            }
            (OctaveMode::Relative { .. }, Reference::Site(reference)) => changed(reference),
            _ => false,
        };
        if !changed(index) && !reference_changed {
            // Nothing this word depends on moved, so here its text must stay as it is. Recorded,
            // so that another context of the same word that *does* need a change conflicts.
            unchanged.push(index);
            continue;
        }
        let location = Some(Location {
            document: site.doc,
            range: site.word.into(),
        });
        let Some(pitch) = pitch_of(index) else {
            return Err(refusal(
                RefusalKind::AmbiguousSemantics,
                "unknown-pitch",
                &format!(
                    "the pitch of `{}` cannot be established here",
                    site.word_text
                ),
                location,
            ));
        };
        let table = db
            .pitch_names(&site.language)
            .or_else(|| db.pitch_names(DEFAULT_LANGUAGE))
            .ok_or_else(|| {
                refusal(
                    RefusalKind::UnsupportedSyntax,
                    "no-language",
                    "no note-name table is available",
                    location,
                )
            })?;
        let word = match targets[index]
            .as_ref()
            .and_then(|target| target.word.clone())
        {
            Some(word) => word,
            None if spells(table, &site.word_text, pitch) => site.word_text.clone(),
            None => spelling_for(table, pitch)
                .map(str::to_owned)
                .ok_or_else(|| {
                    refusal(
                        RefusalKind::UnsupportedSyntax,
                        "unspellable",
                        &format!(
                            "`{}` has no spelling for the pitch `{}` would become",
                            site.language, site.word_text
                        ),
                        location,
                    )
                })?,
        };
        let Some(base) = table.get(&word).copied() else {
            return Err(refusal(
                RefusalKind::UnsupportedSyntax,
                "unspellable",
                &format!("`{word}` is not a note name in `{}`", site.language),
                location,
            ));
        };
        let marks = match site.mode {
            OctaveMode::Absolute => pitch.octave - base.octave,
            OctaveMode::Fixed { octave } => pitch.octave - base.octave - (octave + 1),
            OctaveMode::Relative { scope } => {
                let reference = match site.reference {
                    Reference::ScopeStart => match state.analysis.scopes[scope].start_site {
                        Some(start) => pitch_of(start),
                        None => Some(default_reference()),
                    },
                    Reference::Site(reference) => pitch_of(reference),
                    Reference::Unknown => None,
                };
                let Some(reference) = reference else {
                    return Err(refusal(
                        RefusalKind::AmbiguousSemantics,
                        "unknown-reference",
                        &format!(
                            "`{}` is in `\\relative` after something whose pitch cannot be established, so its octave marks cannot be computed",
                            site.word_text
                        ),
                        location,
                    ));
                };
                pitch.octave - nearest_octave(reference, base.notename)
            }
        };
        let key = (site.doc, site.word.start());
        match writes.get(&key) {
            Some(existing) if existing.1 != word || existing.3 != marks => {
                return Err(conflict(site))
            }
            Some(_) => {}
            None => {
                writes.insert(key, (site.word, word, site.marks, marks, index));
            }
        }
    }

    for index in unchanged {
        let site = &sites[index];
        if let Some(write) = writes.get(&(site.doc, site.word.start())) {
            if write.1 != site.word_text || write.3 != site.mark_count {
                return Err(conflict(site));
            }
        }
    }

    let mut edits = Vec::new();
    for ((doc, _), (word_range, word, marks_range, marks, index)) in writes {
        let site = &sites[index];
        if word != site.word_text {
            edits.push((doc, TextEdit::new(word_range, word)));
        }
        if marks != site.mark_count {
            edits.push((doc, TextEdit::new(marks_range, marks_text(marks))));
        }
    }
    Ok(edits)
}

fn conflict(site: &SiteVisit) -> Refusal {
    refusal(
        RefusalKind::AmbiguousSemantics,
        "several-contexts",
        &format!(
            "`{}` is read in more than one context (a variable used in several places), and would need different text in each",
            site.word_text
        ),
        Some(Location {
            document: site.doc,
            range: site.word.into(),
        }),
    )
}
