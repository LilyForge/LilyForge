// SPDX-License-Identifier: MIT OR Apache-2.0

//! The expressive interpretation: the settings file that asks LilyPond to write a MIDI file which
//! plays what the score says.
//!
//! This module holds no musical rule. It embeds one `.ly` file
//! (`crates/lilyplay/performer/lilyforge-expressive.ly`, GPL-3.0-or-later, [`EXPRESSIVE_SOURCE`]),
//! exactly as [`crate::performance`] embeds the performer, so that a caller can write it beside a
//! build's output and point `-dinclude-settings` at it. Everything the interpretation knows about
//! music lives in that file, or in LilyPond's own `ly/articulate.ly`, which it includes by name
//! (ADR-0013: **LilyPond interprets, LilyForge does not**).
//!
//! # What the file does
//!
//! It replaces LilyPond's three score handlers. Every score carrying a `\midi` becomes **two**: the
//! score as written, with every output definition that is not `\midi`, and a `\midi`-only clone
//! whose music is interpreted. A `\midi`-only score is interpreted in place; a score without one is
//! untouched. Three passes run on the clone, in this order:
//!
//! 1. **Glissando** — LilyForge's own. Nothing in LilyPond performs a glissando. The run it writes
//!    is chromatic, with each step marked for the trace, and playback sounds a marked run as one
//!    continuous bend ([`crate::slide`]; ADR-0013, amended).
//! 2. **Fermata** — LilyForge's own. Nothing in LilyPond performs a fermata, and `articulate.ly`'s
//!    own header lists it as a TODO.
//! 3. **`\articulate`** — LilyPond's own, for the slur and phrasing-slur distinction, the ornaments,
//!    tremolo unfolding, grace timing and the *rall.* family.
//!
//! # The seven facts the file is written around
//!
//! Each was verified on LilyPond 2.24.4 and 2.26.0 before the file was written. They are recorded
//! here because they are the reasons it is written the way it is rather than the obvious way; an
//! implementation that ignores any of them produces something that looks right and is not.
//!
//! 1. **The score handlers are replaceable.** `toplevel-score-handler`, `book-score-handler` and
//!    `bookpart-score-handler` are parser variables (`ly/declarations-init.ly`); all three are
//!    wrapped, or a score inside `\book` or `\bookpart` escapes the split.
//! 2. **A `\midi`-only score prints nothing**, so the clone cannot reach the page, and the count of
//!    MIDI files — with it the ordinals [`crate::performance`] counts — is unchanged.
//! 3. **`Music::get_length` caches into the `length` property**, and a score's music has already
//!    been measured when a handler receives it. Rewriting durations under a stale cache **dilates
//!    the music by half**: the notes sound their written length while the skips `\articulate` adds
//!    use the new one. The cache is cleared between every pass.
//! 4. **A fermata must not be lengthened.** Lengthening the note desynchronises a voice that does
//!    not carry the mark from one that does, and invalidates every bar check after it. Slowing
//!    `tempoWholesPerMinute` for the length of the marked event does neither.
//! 5. **2.24 cannot multiply a duration by a factor.** `(* duration factor)` is a `wrong-type-arg`
//!    there; every scale is rebuilt through `ly:make-duration`.
//! 6. **`tempoWholesPerMinute` takes a moment on 2.24 and an exact rational on 2.26**, and `\tempo`
//!    on 2.24 refuses a fractional metronome count *by failing the build*. The file asks LilyPond
//!    which type the property accepts (`object-property … 'translation-type?`) rather than deducing
//!    it from a version number, and never emits a `\tempo`.
//! 7. **The trace survives the rewrite.** Notes an ornament or a slide adds are copies of the
//!    written note, so they carry its origin, and the trace's note count still equals the MIDI's
//!    note-ons.
//!
//! # Licensing
//!
//! `articulate.ly` is **GPL-3.0-only**, so the combination loaded into Guile is GPLv3 at run time.
//! It is included by name from the user's own LilyPond and never copied into this repository or
//! redistributed by LilyForge; no LilyForge binary is affected, because nothing here is linked.
//! `docs/LICENSING.md` §5 and `crates/lilyplay/performer/README.md` state this.

/// The interpretation, verbatim. A caller writes it beside a build's output and points
/// `-dinclude-settings` at it — combined with [`crate::performance::PERFORMER_SOURCE`] and
/// `groblens`'s probe into one file when those are wanted too.
pub const EXPRESSIVE_SOURCE: &str = include_str!("../performer/lilyforge-expressive.ly");

/// The file name a caller gives the interpretation copy it writes into a build's output directory.
pub const EXPRESSIVE_FILE_NAME: &str = "lilyforge-expressive.ly";

/// `path` as LilyForge hands it to LilyPond.
///
/// LilyPond on Windows accepts `/` as a separator and reports every path that contains `\` as a
/// "file name not normalized" programming error, so the separators are turned round there.
/// Elsewhere a backslash is an ordinary character in a file name and is kept.
#[must_use]
pub fn lilypond_path(path: &std::path::Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text.into_owned()
    }
}

/// One LilyPond settings file that `\include`s each of `paths` in turn.
///
/// `-dinclude-settings` takes **one** file, so a build that wants more than one of LilyForge's
/// Scheme files — the interpretation, the performer, `groblens`'s probe — loads them through a file
/// like this. Paths are quoted as LilyPond quotes a string, which matters on Windows, where every
/// path carries backslashes.
///
/// # Examples
///
/// ```
/// let text = lilyplay::expressive::settings_including(&["/build/a.ly", "/build/b.ly"]);
/// assert!(text.contains("\\include \"/build/a.ly\"\n\\include \"/build/b.ly\"\n"));
/// ```
#[must_use]
pub fn settings_including(paths: &[&str]) -> String {
    let mut text = String::from(
        "% Written by LilyForge: loads the Scheme files this build's instrumentation asked for.\n",
    );
    for path in paths {
        let quoted = path.replace('\\', "\\\\").replace('"', "\\\"");
        text.push_str("\\include \"");
        text.push_str(&quoted);
        text.push_str("\"\n");
    }
    text
}

/// The start of the warning the interpretation writes when `articulate.ly` is not installed.
///
/// The degraded path — a LilyPond without `articulate.ly` — is visible rather than silent: the
/// build succeeds, the two passes LilyForge writes still apply, and the interface says what was not
/// available. A caller recognises the warning among a build's diagnostics by this prefix.
pub const MISSING_ARTICULATE_WARNING: &str = "LilyForge: articulate.ly is not installed";

/// The start of the warning the interpretation writes when a pass raises on one score.
///
/// That score is performed exactly as written and the build is otherwise untouched; a caller
/// recognises it among a build's diagnostics by this prefix and says so.
pub const INTERPRETATION_FAILED_WARNING: &str =
    "LilyForge: the expressive interpretation of the score at";

/// The parser variable the interpretation reads to learn which file to look for `\articulate` in.
///
/// It exists so that the degraded path — a LilyPond without `articulate.ly` — can be tested on an
/// installation that has one: a settings file loaded **before** the interpretation defines this
/// variable as a name no LilyPond ships, and the interpretation keeps that definition. Nothing in
/// LilyForge sets it outside `crates/lilyplay/tests/expressive.rs`.
pub const ARTICULATE_FILE_VARIABLE: &str = "lf:articulate-file";

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    /// The embedded file is the GPL-3.0-or-later one, not a stray copy under another licence, and
    /// it still carries the three things the Rust side and the tests depend on by name.
    #[test]
    fn the_embedded_interpretation_is_the_licensed_file() {
        assert!(EXPRESSIVE_SOURCE.starts_with("% SPDX-License-Identifier: GPL-3.0-or-later\n"));
        assert!(EXPRESSIVE_SOURCE.contains("toplevel-score-handler"));
        assert!(EXPRESSIVE_SOURCE.contains("book-score-handler"));
        assert!(EXPRESSIVE_SOURCE.contains("bookpart-score-handler"));
        assert!(EXPRESSIVE_SOURCE.contains(ARTICULATE_FILE_VARIABLE));
    }

    /// `-dinclude-settings` takes one file, so several are loaded through one that includes each.
    #[test]
    fn a_settings_file_quotes_every_path_as_lilypond_quotes_a_string() {
        let text = settings_including(&[r"C:\build\probe.ly", "/build/expressive.ly"]);
        assert!(text.contains(r#"\include "C:\\build\\probe.ly""#), "{text}");
        assert!(
            text.contains("\\include \"/build/expressive.ly\""),
            "{text}"
        );
        assert_eq!(text.lines().count(), 3);
    }

    /// The two warnings a caller recognises by prefix are really the ones the file writes. A
    /// reworded `ly:warning` that nothing matches any more would leave the interface silent about a
    /// degraded build, which is the one thing the warning exists to prevent.
    #[test]
    fn the_warnings_a_caller_matches_on_are_the_ones_the_file_writes() {
        assert!(EXPRESSIVE_SOURCE.contains(MISSING_ARTICULATE_WARNING));
        assert!(EXPRESSIVE_SOURCE.contains(INTERPRETATION_FAILED_WARNING));
    }

    /// `articulate.ly` is GPL-3.0-**only**: it is included by name and never vendored. Nothing that
    /// would only be there if it had been copied in may appear in the embedded text.
    #[test]
    fn articulate_is_included_by_name_and_never_copied() {
        assert!(EXPRESSIVE_SOURCE.contains("ly:find-file"));
        assert!(!EXPRESSIVE_SOURCE.contains("ac:articulate-chord"));
        assert!(!EXPRESSIVE_SOURCE.contains("Peter Chubb"));
    }
}
