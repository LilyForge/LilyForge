// SPDX-License-Identifier: MIT OR Apache-2.0

//! The performance trace: what LilyPond performed, note by note, with where each note was written.
//!
//! The trace is written by LilyForge's performer (`crates/lilyplay/performer/lilyforge-performance.ly`,
//! GPL-3.0-or-later, embedded here as [`PERFORMER_SOURCE`]) when a build loads it through
//! `-dinclude-settings`. It lands beside the build's MIDI file as `<stem>.performance` — LilyPond has
//! changed into the `-o` directory by the time a note is performed — unless
//! [`PERFORMANCE_PATH_ENV_VAR`] names another file. This module only reads it; [`crate::mapping`]
//! turns it into score following.
//!
//! # Facts the format rests on
//!
//! Each was observed on LilyPond 2.24.4 and 2.26.0 while the format was designed
//! (`docs/MIDI-PLAYBACK.md` §6):
//!
//! - the performer receives every performed `note-event`, chord members separately, each with the
//!   origin of its own pitch;
//! - the moment is exact, grace part included, and the key is the sounding one once
//!   `instrumentTransposition` is applied — the MIDI note number LilyPond writes;
//! - a note written by Scheme (`#(make-music …)`) carries the Scheme expression's origin, and a note
//!   inside `\unfoldRepeats` carries the same origin at each of its moments;
//! - a tied continuation is a note-event with no note-on of its own in the MIDI file;
//! - a score without `\midi` performs nothing, so ordinals count exactly the scores that write a
//!   MIDI file, in the order LilyPond names them `stem.midi`, `stem-1.midi`, ….
//! - a music property set on a note-event reaches the performer, through `\articulate` as well, so
//!   the step of a glissando's run the interpretation marks `lilyforge-slide` is recorded as such
//!   (format 2's `slide` record; [`PerformedNote::slide`]).

use std::collections::HashMap;

/// The performer, verbatim. A caller writes it beside a build's output and points
/// `-dinclude-settings` at it.
pub const PERFORMER_SOURCE: &str = include_str!("../performer/lilyforge-performance.ly");

/// The extension of the trace a build writes beside `<stem>.midi`.
pub const PERFORMANCE_EXTENSION: &str = "performance";

/// The environment variable that, when set, overrides where the performer writes.
pub const PERFORMANCE_PATH_ENV_VAR: &str = "LILYFORGE_PERFORMANCE_PATH";

/// The file name a caller gives the performer copy it writes into a build's output directory.
pub const PERFORMER_FILE_NAME: &str = "lilyforge-performance.ly";

/// The trace format the performer writes. This reader also reads format 1, which is format 2
/// without the `slide` record.
pub const FORMAT_VERSION: u32 = 2;

/// Upper bounds applied while reading a trace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PerformanceLimits {
    /// The largest trace accepted, in bytes.
    pub max_bytes: usize,
    /// The most notes accepted.
    pub max_notes: usize,
}

impl PerformanceLimits {
    /// 64 MiB and four million notes: a trace line is under 100 bytes, and a MIDI file is limited
    /// to two million events, half of them note-ons at most.
    pub const DEFAULT: Self = Self {
        max_bytes: 64 * 1024 * 1024,
        max_notes: 4_000_000,
    };
}

/// Why a trace could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PerformanceError {
    /// The first line is not the header.
    #[error("not a LilyForge performance trace")]
    NotATrace,
    /// A newer or unknown format.
    #[error(
        "performance trace format {0} is not supported (this build reads formats 1 to {FORMAT_VERSION})"
    )]
    UnsupportedVersion(String),
    /// A line that does not parse.
    #[error("malformed performance trace at line {line}: {reason}")]
    Malformed {
        /// The 1-based line.
        line: usize,
        /// What was wrong.
        reason: &'static str,
    },
    /// The trace exceeds a limit.
    #[error("the performance trace exceeds the {limit} limit of {max}")]
    TooLarge {
        /// `bytes` or `notes`.
        limit: &'static str,
        /// The limit's value.
        max: usize,
    },
}

/// An exact rational musical moment, in whole notes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Moment {
    /// Numerator; may be negative for a grace offset.
    pub numerator: i64,
    /// Denominator; always positive.
    pub denominator: i64,
}

impl Moment {
    /// Zero.
    pub const ZERO: Self = Self {
        numerator: 0,
        denominator: 1,
    };

    /// Whether the moment is zero.
    #[must_use]
    pub fn is_zero(&self) -> bool {
        self.numerator == 0
    }

    /// The MIDI tick LilyPond writes for this moment at `ppq`: `⌊moment · 4 · ppq⌋`, observed for
    /// quintuplet sixteenths (76.8 ticks at 384 PPQ is written as 76). `None` for a negative moment.
    #[must_use]
    pub fn midi_tick(&self, ppq: u16) -> Option<u64> {
        let scaled = i128::from(self.numerator) * 4 * i128::from(ppq);
        let tick = scaled.div_euclid(i128::from(self.denominator.max(1)));
        u64::try_from(tick).ok()
    }

    /// Whether [`Moment::midi_tick`] had to round.
    #[must_use]
    pub fn is_whole_tick(&self, ppq: u16) -> bool {
        (i128::from(self.numerator) * 4 * i128::from(ppq)) % i128::from(self.denominator.max(1))
            == 0
    }
}

/// Where a note was written, as LilyPond reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Origin {
    /// Index into [`Performance::files`].
    pub file: u32,
    /// 1-based line.
    pub line: u32,
    /// 0-based character offset in the line (not a byte offset, not a tab-expanded column).
    pub character: u32,
}

/// One performed note-event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PerformedNote {
    /// The ordinal of the MIDI-producing score it belongs to.
    pub score: u32,
    /// Its main moment.
    pub moment: Moment,
    /// Its grace offset; zero for an ordinary note.
    pub grace: Moment,
    /// The sounding MIDI key.
    pub key: u8,
    /// The enclosing staff's context id, when it has one.
    pub staff: Option<String>,
    /// The voice's context id, when it has one.
    pub voice: Option<String>,
    /// Where it was written, when LilyPond knows.
    pub origin: Option<Origin>,
    /// Whether it is a step of a glissando's run, which the expressive interpretation adds as a
    /// chromatic copy of the written note and playback may sound as a continuous bend instead
    /// ([`crate::slide`]).
    pub slide: bool,
}

/// A decoded trace.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Performance {
    /// How many MIDI-producing scores performed at least one note.
    pub scores: u32,
    /// Every file an origin names, in first-seen order, as LilyPond spells it.
    pub files: Vec<String>,
    /// Every note, in performance order.
    pub notes: Vec<PerformedNote>,
}

/// Read a trace.
///
/// # Errors
///
/// [`PerformanceError::NotATrace`] without the header, [`PerformanceError::UnsupportedVersion`] for
/// another format, [`PerformanceError::Malformed`] for a damaged line, and
/// [`PerformanceError::TooLarge`] past `limits`. A trace cut off mid-line — LilyPond killed while
/// writing — keeps every complete line and drops the partial one.
pub fn read(text: &str, limits: PerformanceLimits) -> Result<Performance, PerformanceError> {
    if text.len() > limits.max_bytes {
        return Err(PerformanceError::TooLarge {
            limit: "bytes",
            max: limits.max_bytes,
        });
    }
    let mut lines = text.split_inclusive('\n').enumerate();
    let header = lines.next().map_or("", |(_, line)| {
        line.strip_suffix('\n')
            .map_or(line, |line| line.strip_suffix('\r').unwrap_or(line))
    });
    let version = header
        .strip_prefix("lilyforge-performance\t")
        .ok_or(PerformanceError::NotATrace)?;
    if version != "1" && version != FORMAT_VERSION.to_string() {
        return Err(PerformanceError::UnsupportedVersion(version.to_owned()));
    }

    let mut performance = Performance::default();
    let mut file_ids: HashMap<String, u32> = HashMap::new();
    for (index, raw) in lines {
        let Some(line) = raw.strip_suffix('\n') else {
            // The last line of a trace whose writer was interrupted.
            break;
        };
        // Guile opens the trace as a text port, which on Windows ends every line with CRLF.
        let line = line.strip_suffix('\r').unwrap_or(line);
        let number = index + 1;
        let malformed = |reason| PerformanceError::Malformed {
            line: number,
            reason,
        };
        let mut fields = line.splitn(12, '\t');
        match fields.next() {
            Some("score") => {
                let ordinal: u32 = parse(fields.next(), malformed("score ordinal"))?;
                performance.scores = performance.scores.max(ordinal + 1);
            }
            Some("note") => {
                if performance.notes.len() >= limits.max_notes {
                    return Err(PerformanceError::TooLarge {
                        limit: "notes",
                        max: limits.max_notes,
                    });
                }
                let score = parse(fields.next(), malformed("score ordinal"))?;
                let moment = moment(&mut fields, malformed("moment"))?;
                let grace = moment_or_zero(&mut fields, malformed("grace moment"))?;
                let key: u8 = parse(fields.next(), malformed("key"))?;
                if key > 127 {
                    return Err(malformed("key out of range"));
                }
                let staff = id(fields.next().ok_or(malformed("staff id"))?);
                let voice = id(fields.next().ok_or(malformed("voice id"))?);
                let line_field = fields.next().ok_or(malformed("origin line"))?;
                let character_field = fields.next().ok_or(malformed("origin character"))?;
                let file_field = fields.next().ok_or(malformed("origin file"))?;
                let origin = if line_field == "-" {
                    None
                } else {
                    let file = if let Some(id) = file_ids.get(file_field) {
                        *id
                    } else {
                        let id = u32::try_from(performance.files.len()).unwrap_or(u32::MAX);
                        performance.files.push(file_field.to_owned());
                        file_ids.insert(file_field.to_owned(), id);
                        id
                    };
                    Some(Origin {
                        file,
                        line: parse(Some(line_field), malformed("origin line"))?,
                        character: parse(Some(character_field), malformed("origin character"))?,
                    })
                };
                performance.notes.push(PerformedNote {
                    score,
                    moment,
                    grace,
                    key,
                    staff,
                    voice,
                    origin,
                    slide: false,
                });
            }
            Some("slide") => match performance.notes.last_mut() {
                Some(note) if !note.slide => note.slide = true,
                _ => return Err(malformed("a slide record marks no note")),
            },
            _ => return Err(malformed("unknown record")),
        }
    }
    Ok(performance)
}

fn parse<T: std::str::FromStr>(
    field: Option<&str>,
    error: PerformanceError,
) -> Result<T, PerformanceError> {
    field.and_then(|field| field.parse().ok()).ok_or(error)
}

fn moment<'a>(
    fields: &mut impl Iterator<Item = &'a str>,
    error: PerformanceError,
) -> Result<Moment, PerformanceError> {
    let numerator: i64 = parse(fields.next(), error.clone())?;
    let denominator: i64 = parse(fields.next(), error.clone())?;
    if denominator <= 0 || numerator < 0 {
        return Err(error);
    }
    Ok(Moment {
        numerator,
        denominator,
    })
}

fn moment_or_zero<'a>(
    fields: &mut impl Iterator<Item = &'a str>,
    error: PerformanceError,
) -> Result<Moment, PerformanceError> {
    let numerator: i64 = parse(fields.next(), error.clone())?;
    let denominator: i64 = parse(fields.next(), error.clone())?;
    if denominator <= 0 {
        return Err(error);
    }
    Ok(Moment {
        numerator,
        denominator,
    })
}

fn id(field: &str) -> Option<String> {
    (field != "-").then(|| field.to_owned())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    const TRACE: &str = "lilyforge-performance\t2\nscore\t0\n\
        note\t0\t0\t1\t0\t1\t70\tcl\t-\t3\t72\tscore.ly\n\
        note\t0\t1\t4\t-1\t8\t74\tcl\t-\t3\t97\tparts/music.ily\n\
        note\t0\t1\t2\t0\t1\t60\t-\tupper\t-\t-\t-\n";

    #[test]
    fn reads_every_record_kind() {
        let performance = read(TRACE, PerformanceLimits::DEFAULT).unwrap();
        assert_eq!(performance.scores, 1);
        assert_eq!(performance.files, vec!["score.ly", "parts/music.ily"]);
        assert_eq!(performance.notes.len(), 3);
        let grace = &performance.notes[1];
        assert_eq!(
            grace.grace,
            Moment {
                numerator: -1,
                denominator: 8
            }
        );
        assert_eq!(
            grace.origin,
            Some(Origin {
                file: 1,
                line: 3,
                character: 97
            })
        );
        let bare = &performance.notes[2];
        assert_eq!(
            (bare.staff.as_deref(), bare.voice.as_deref(), bare.origin),
            (None, Some("upper"), None)
        );
    }

    #[test]
    fn a_file_name_may_contain_spaces() {
        let text =
            "lilyforge-performance\t1\nnote\t0\t0\t1\t0\t1\t60\t-\t-\t1\t0\tMy Scores/a b.ly\n";
        assert_eq!(
            read(text, PerformanceLimits::DEFAULT).unwrap().files,
            vec!["My Scores/a b.ly"]
        );
    }

    /// LilyPond on Windows writes the trace through a text port: every line ends with CRLF, and
    /// neither the version nor the last field, the file name, may keep the carriage return.
    #[test]
    fn a_trace_written_with_crlf_line_endings_reads_as_with_lf() {
        let crlf = TRACE.replace('\n', "\r\n");
        assert_eq!(
            read(&crlf, PerformanceLimits::DEFAULT).unwrap(),
            read(TRACE, PerformanceLimits::DEFAULT).unwrap()
        );
    }

    #[test]
    fn an_interrupted_last_line_is_dropped() {
        let text = format!("{TRACE}note\t0\t1\t");
        assert_eq!(
            read(&text, PerformanceLimits::DEFAULT).unwrap().notes.len(),
            3
        );
    }

    #[test]
    fn refusals_are_distinct() {
        assert_eq!(
            read("", PerformanceLimits::DEFAULT),
            Err(PerformanceError::NotATrace)
        );
        assert_eq!(
            read("lilyforge-performance\t9\n", PerformanceLimits::DEFAULT),
            Err(PerformanceError::UnsupportedVersion("9".to_owned()))
        );
        assert!(matches!(
            read(
                "lilyforge-performance\t1\nnote\t0\tx\n",
                PerformanceLimits::DEFAULT
            ),
            Err(PerformanceError::Malformed { line: 2, .. })
        ));
        assert!(matches!(
            read(
                "lilyforge-performance\t1\nnote\t0\t0\t1\t0\t1\t200\t-\t-\t-\t-\t-\n",
                PerformanceLimits::DEFAULT
            ),
            Err(PerformanceError::Malformed {
                reason: "key out of range",
                ..
            })
        ));
        let tight = PerformanceLimits {
            max_notes: 2,
            ..PerformanceLimits::DEFAULT
        };
        assert_eq!(
            read(TRACE, tight),
            Err(PerformanceError::TooLarge {
                limit: "notes",
                max: 2
            })
        );
    }

    /// A `slide` record marks the note just before it, and a trace of format 1 — written before
    /// the record existed, and still in a build cache — reads with no slides at all.
    #[test]
    fn a_slide_record_marks_the_note_before_it_and_format_1_still_reads() {
        let text = "lilyforge-performance\t2\n\
            note\t0\t0\t1\t0\t1\t67\ts\t-\t2\t4\tg.ly\n\
            note\t0\t1\t4\t0\t1\t68\ts\t-\t2\t4\tg.ly\nslide\n\
            note\t0\t1\t2\t0\t1\t69\ts\t-\t2\t17\tg.ly\n";
        let slides: Vec<(u8, bool)> = read(text, PerformanceLimits::DEFAULT)
            .unwrap()
            .notes
            .iter()
            .map(|note| (note.key, note.slide))
            .collect();
        assert_eq!(slides, vec![(67, false), (68, true), (69, false)]);

        let old = TRACE.replacen("\t2\n", "\t1\n", 1);
        let performance = read(&old, PerformanceLimits::DEFAULT).unwrap();
        assert_eq!(performance.notes.len(), 3);
        assert!(performance.notes.iter().all(|note| !note.slide));
    }

    /// A `slide` record with no note before it, or a second one for the same note, is damage.
    #[test]
    fn a_slide_record_that_marks_nothing_is_malformed() {
        for text in [
            "lilyforge-performance\t2\nslide\n",
            "lilyforge-performance\t2\nnote\t0\t0\t1\t0\t1\t60\t-\t-\t-\t-\t-\nslide\nslide\n",
        ] {
            assert!(
                matches!(
                    read(text, PerformanceLimits::DEFAULT),
                    Err(PerformanceError::Malformed {
                        reason: "a slide record marks no note",
                        ..
                    })
                ),
                "{text:?}"
            );
        }
    }

    #[test]
    fn midi_ticks_floor_as_lilypond_writes_them() {
        let quintuplet = Moment {
            numerator: 1,
            denominator: 20,
        };
        assert_eq!(quintuplet.midi_tick(384), Some(76));
        assert!(!quintuplet.is_whole_tick(384));
        let triplet = Moment {
            numerator: 1,
            denominator: 6,
        };
        assert_eq!(triplet.midi_tick(384), Some(256));
        assert!(triplet.is_whole_tick(384));
    }
}
