// SPDX-License-Identifier: MIT OR Apache-2.0

//! The expressive interpretation against a real LilyPond (ADR-0013).
//!
//! Five claims are measured here rather than asserted by reading the Scheme:
//!
//! 1. **The interpretation changes nothing LilyPond draws.** Every fixture in the shared corpus is
//!    compiled twice — once with a harness settings file that gives every score a default `\layout`
//!    and a default `\midi`, so the split is exercised even on fixtures that ask for neither, and
//!    once with that harness plus the interpretation — and the SVG must be byte-identical, page for
//!    page, on **every installed supported release**.
//! 2. **The split adds nothing of its own**: the MIDI a split score produces is byte-identical to
//!    the MIDI of the same music written by hand as `\score { \articulate … \midi { } }`.
//! 3. **Each mark is audible**, read from the MIDI bytes rather than from the log: a tremolo
//!    becomes repeated notes, a trill and a trill spanner alternating ones, a glissando's run lands
//!    on the target's onset and pitch and is absent where `docs/MIDI-PLAYBACK.md` says it must be,
//!    and a fermata emits two tempo events and changes no duration.
//! 4. **Voices stay synchronised** across a fermata carried by one staff of two.
//! 5. **The degraded path works**: with no `articulate.ly`, the build succeeds and the two passes
//!    LilyForge writes still apply.
//!
//! Gated on an installed LilyPond through `lilyfixtures`; without one each test says so and does
//! nothing.

// `docs/CONVENTIONS.md` §10.2, carve-out 1: a file under `tests/` is compiled as a crate of its own
// containing nothing but test code, so the allowance is a crate-level inner attribute here.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::cast_possible_truncation,
    // Percentages of a limit, for a human reading the test's own report.
    clippy::cast_precision_loss
)]

/// What a gated test tells the person running it. `println!` is denied outside
/// `apps/lilyforge-cli`, and this is a message to a human at a terminal rather than a diagnostic —
/// the same mechanism `lilyfixtures::gate` uses for its skip notices (`docs/CONVENTIONS.md` §10.2).
fn announce(message: &str) {
    use std::io::Write as _;
    let mut stderr = std::io::stderr().lock();
    let _ = writeln!(stderr, "{message}");
    let _ = stderr.flush();
}

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use lilyfixtures::{every_lilypond, require_lilypond, Corpus, ExpectationKind, FixtureFilter};
use lilyplay::expressive::{ARTICULATE_FILE_VARIABLE, EXPRESSIVE_FILE_NAME, EXPRESSIVE_SOURCE};
use lilyplay::mapping::{FollowState, ScoreMapping};
use lilyplay::performance::{self, PerformanceLimits, PERFORMANCE_PATH_ENV_VAR, PERFORMER_SOURCE};
use lilyplay::slide::{self, SlideReport};
use lilyplay::smf::{self, ChannelKind, Limits};
use lilyplay::timeline::MidiTimeline;

/// The harness: every score gets a default `\layout` and a default `\midi`, so that the split is
/// exercised on fixtures that ask for neither — which is most of the corpus.
///
/// It wraps the same three handlers the interpretation wraps, and it is included **after** it, so
/// that a score reaches the harness first and the interpretation sees one already carrying both
/// definitions.
const HARNESS_SOURCE: &str = r"% Written by crates/lilyplay/tests/expressive.rs. Test support, not shipped.
#(define lfh:previous-toplevel-score-handler toplevel-score-handler)
#(define lfh:previous-book-score-handler book-score-handler)
#(define lfh:previous-bookpart-score-handler bookpart-score-handler)
#(define (lfh:complete score)
   (if (ly:score? score)
       (let ((kinds (map (lambda (definition)
                           (ly:output-def-lookup definition 'output-def-kind))
                         (ly:score-output-defs score))))
         (if (not (memq 'layout kinds))
             (ly:score-add-output-def! score (ly:parser-lookup '$defaultlayout)))
         (if (not (memq 'midi kinds))
             (ly:score-add-output-def! score (ly:parser-lookup '$defaultmidi)))))
   score)
#(set! toplevel-score-handler
       (lambda (score) (lfh:previous-toplevel-score-handler (lfh:complete score))))
#(set! book-score-handler
       (lambda (book score) (lfh:previous-book-score-handler book (lfh:complete score))))
#(set! bookpart-score-handler
       (lambda (part score) (lfh:previous-bookpart-score-handler part (lfh:complete score))))
";

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// Write the interpretation and the harness into `directory`, and return the two settings files:
/// the harness alone (the baseline) and the interpretation followed by the harness.
fn settings(directory: &Path) -> (PathBuf, PathBuf) {
    let interpretation = directory.join(EXPRESSIVE_FILE_NAME);
    std::fs::write(&interpretation, EXPRESSIVE_SOURCE).unwrap();
    let harness = directory.join("lilyforge-harness.ly");
    std::fs::write(&harness, HARNESS_SOURCE).unwrap();
    let combined = directory.join("lilyforge-combined.ly");
    std::fs::write(
        &combined,
        format!(
            "\\include \"{}\"\n\\include \"{}\"\n",
            interpretation.display(),
            harness.display()
        ),
    )
    .unwrap();
    (harness, combined)
}

/// One `lilypond` invocation, as `lilyfixtures::verify` runs it: `--svg` (never `-dbackend=svg`,
/// which leaves the format at PDF and warns on every compilation), `C.UTF-8`, and the working
/// directory the source sits in.
struct Run<'a> {
    binary: &'a Path,
    directory: &'a Path,
    source: &'a str,
    output: &'a str,
    settings: Option<&'a Path>,
    svg: bool,
    include_paths: &'a [PathBuf],
    trace: Option<PathBuf>,
}

impl Run<'_> {
    fn go(&self) -> std::process::Output {
        let mut command = Command::new(self.binary);
        command.current_dir(self.directory).arg("-dlog-level=ERROR");
        if self.svg {
            command.arg("--svg");
        }
        if let Some(settings) = self.settings {
            command.arg(format!("-dinclude-settings={}", settings.display()));
        }
        if let Some(trace) = &self.trace {
            command.env(PERFORMANCE_PATH_ENV_VAR, trace);
        }
        for directory in self.include_paths {
            command.arg("-I").arg(directory);
        }
        command
            .args(["-o", self.output, self.source])
            .env("LC_ALL", "C.UTF-8")
            .env("LANG", "C.UTF-8")
            .env("LANGUAGE", "");
        lilyfixtures::run_lilypond(&mut command).unwrap()
    }
}

/// LilyPond's `midi-extension` defaults to `mid` on Windows and `midi` elsewhere; `lilybuild`
/// discovers either, and so does this.
fn read_midi(directory: &Path, stem: &str) -> Option<Vec<u8>> {
    ["midi", "mid"]
        .iter()
        .find_map(|extension| std::fs::read(directory.join(format!("{stem}.{extension}"))).ok())
}

/// Every SVG page a run with `-o <stem>` wrote, by page name, so two runs can be compared page for
/// page rather than by a count that happens to match.
fn svg_pages(directory: &Path, stem: &str) -> BTreeMap<String, Vec<u8>> {
    let mut pages = BTreeMap::new();
    let Ok(entries) = std::fs::read_dir(directory) else {
        return pages;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(rest) = name.strip_prefix(stem) else {
            continue;
        };
        let Some(page) = rest.strip_suffix(".svg") else {
            continue;
        };
        // `<stem>.svg` for a single page, `<stem>-1.svg`, `<stem>-2.svg`, … for several. Anything
        // else merely starts with the stem and is not this run's output.
        if !(page.is_empty()
            || page
                .strip_prefix('-')
                .is_some_and(|n| n.parse::<u32>().is_ok()))
        {
            continue;
        }
        if let Ok(bytes) = std::fs::read(entry.path()) {
            pages.insert(page.to_owned(), bytes);
        }
    }
    pages
}

/// Compile a fixture of this crate's own `tests/fixtures/` with the interpretation, and return its
/// MIDI. `settings_prelude` is written before the interpretation is included, which is how the
/// degraded path names a file no LilyPond ships.
fn interpret(name: &str, settings_prelude: &str) -> Option<(MidiTimeline, Vec<u8>)> {
    interpret_with(name, settings_prelude, "")
}

/// As [`interpret`], with `settings_postlude` written **after** the interpretation is included —
/// which is how a test overrides a knob the interpretation defines for itself.
fn interpret_with(
    name: &str,
    settings_prelude: &str,
    settings_postlude: &str,
) -> Option<(MidiTimeline, Vec<u8>)> {
    let toolchain = require_lilypond()?;
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join(name);
    std::fs::copy(fixture(name), &source).unwrap();
    let interpretation = directory.path().join(EXPRESSIVE_FILE_NAME);
    std::fs::write(&interpretation, EXPRESSIVE_SOURCE).unwrap();
    let combined = directory.path().join("lilyforge-combined.ly");
    std::fs::write(
        &combined,
        format!(
            "{settings_prelude}\\include \"{}\"\n{settings_postlude}",
            interpretation.display()
        ),
    )
    .unwrap();

    let stem = name.trim_end_matches(".ly");
    let output = Run {
        binary: toolchain.binary().as_std_path(),
        directory: directory.path(),
        source: name,
        output: stem,
        settings: Some(&combined),
        svg: false,
        include_paths: &[],
        trace: None,
    }
    .go();
    assert!(
        output.status.success(),
        "{name} did not compile with the interpretation on LilyPond {}: {}",
        toolchain.version(),
        String::from_utf8_lossy(&output.stderr)
    );
    let bytes = read_midi(directory.path(), stem)
        .unwrap_or_else(|| panic!("{name} wrote no MIDI file with the interpretation"));
    let timeline = MidiTimeline::from_bytes(&bytes, Limits::DEFAULT).unwrap();
    Some(((*timeline).clone(), bytes))
}

/// A bend that lasts its written note's whole length: it starts within the note's first 1/32,
/// stays inside the note, moves one way, is half-way at the note's middle, and ends within 1/64 of
/// the wheel of `full`, the target's pitch.
fn assert_whole_note_slide(ramp: &[(u64, u16)], onset: u64, target: u64, full: u16) {
    let span = target - onset;
    assert!(
        ramp.len() > 16,
        "a continuous slide, not a few steps: {ramp:?}"
    );
    assert!(
        ramp[0].0 - onset <= span / 32,
        "it starts at the note's onset: {ramp:?}"
    );
    assert!(ramp.iter().all(|(tick, _)| (onset..target).contains(tick)));
    assert!(ramp.windows(2).all(|pair| pair[0].1 < pair[1].1));
    let middle = ramp
        .iter()
        .min_by_key(|(tick, _)| tick.abs_diff(onset + span / 2))
        .unwrap()
        .1;
    let half = 8192 + (full - 8192) / 2;
    assert!(
        middle.abs_diff(half) <= (full - 8192) / 32,
        "half-way at the middle of the note: {middle} against {half}"
    );
    assert!(full - ramp[ramp.len() - 1].1 <= 8192 / 64 + 1);
}

/// Every note-on of `track`, as `(tick, key)`, in order.
fn note_ons(timeline: &MidiTimeline, track: u16) -> Vec<(u64, u8)> {
    timeline
        .events()
        .iter()
        .filter(|event| event.track == track)
        .filter_map(|event| match event.message.kind {
            ChannelKind::NoteOn { key, velocity } if velocity > 0 => Some((event.tick, key)),
            _ => None,
        })
        .collect()
}

/// Every note of `track` as `(onset, key, ticks it sounds)`, in order. First-in first-out per key,
/// which is how LilyPond writes them.
fn sounded(timeline: &MidiTimeline, track: u16) -> Vec<(u64, u8, u64)> {
    let mut notes: Vec<(u64, u8, u64)> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    for event in timeline.events().iter().filter(|e| e.track == track) {
        match event.message.kind {
            ChannelKind::NoteOn { key, velocity } if velocity > 0 => {
                open.push(notes.len());
                notes.push((event.tick, key, 0));
            }
            ChannelKind::NoteOff { key, .. }
            | ChannelKind::NoteOn {
                key, velocity: 0, ..
            } => {
                if let Some(position) = open.iter().position(|index| notes[*index].1 == key) {
                    let index = open.remove(position);
                    notes[index].2 = event.tick - notes[index].0;
                }
            }
            _ => {}
        }
    }
    notes
}

/// Every note-on of every track, in order.
fn all_note_ons(timeline: &MidiTimeline) -> Vec<(u64, u8)> {
    (0..timeline.tracks().len() as u16)
        .flat_map(|track| note_ons(timeline, track))
        .collect()
}

fn track_named(timeline: &MidiTimeline, name: &str) -> u16 {
    timeline
        .tracks()
        .iter()
        .position(|track| track.name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("no track named `{name}`")) as u16
}

// ---- the engraving differential -------------------------------------------------------------

/// **The engraving claim is tested, not asserted.** Every fixture of the shared corpus, with and
/// without the interpretation, byte-identical SVG, on every installed supported release.
///
/// `includes/cycle-a` is left out for the reason `crates/lilyfixtures/tests/corpus.rs`'s own sweep
/// leaves it out: real LilyPond does not detect its include cycle and grows resident memory at about
/// a gigabyte a second. It is excluded here by its expectation — a fixture whose baseline does not
/// compile proves nothing about engraving — and no further timeout of this test's own is needed.
#[test]
// One sweep of the corpus, with the skip and the size report inline; splitting it would separate
// the measurement from the loop that takes it.
#[allow(clippy::too_many_lines)]
fn the_interpretation_changes_nothing_lilypond_draws() {
    let toolchains = every_lilypond();
    if toolchains.is_empty() {
        return;
    }
    let corpus = Corpus::load().expect("the corpus loads from a checkout");

    let mut ran = Vec::new();
    for toolchain in &toolchains {
        let applicable: Vec<&lilyfixtures::Fixture> = corpus
            .select(&FixtureFilter::new().applicable_to(toolchain.version()))
            .into_iter()
            .filter(|fixture| {
                fixture.metadata().expectation.kind() != ExpectationKind::FailsToCompile
            })
            .collect();
        assert!(!applicable.is_empty());

        let mut compared = 0usize;
        let mut skipped = Vec::new();
        let mut differing = Vec::new();
        // *Performance targets* 3: the largest interpreted artifact the fixtures produce must stay
        // inside `smf::Limits::DEFAULT` — a trill at speed multiplies events — and this records how
        // close it came.
        let mut largest: Option<(String, usize, usize)> = None;
        for fixture in applicable {
            let tree = lilyfixtures::materialise(&[fixture]).expect("the fixture materialises");
            let root = tree.root().as_std_path().to_path_buf();
            // `materialise` lays a fixture out under its own category, exactly as the corpus does,
            // so the source is named relative to the tree root and the output stem beside it.
            let name = fixture.metadata().path.to_string();
            let include_paths: Vec<PathBuf> = fixture
                .metadata()
                .include_path
                .iter()
                .map(|relative| root.join(relative.as_std_path()))
                .collect();
            let (harness, combined) = settings(&root);

            let run = |output: &str, settings: &Path| {
                Run {
                    binary: toolchain.binary().as_std_path(),
                    directory: &root,
                    source: &name,
                    output,
                    settings: Some(settings),
                    svg: true,
                    include_paths: &include_paths,
                    trace: None,
                }
                .go()
            };

            let baseline = run("base", &harness);
            let pages = svg_pages(&root, "base");
            if !baseline.status.success() || pages.is_empty() {
                // The repository keeps deliberately broken fixtures, and a fixture that does
                // not engrave at all cannot say anything about whether engraving changed.
                skipped.push(format!("{}: the baseline build wrote no SVG", fixture.id()));
                continue;
            }
            let interpreted = run("exp", &combined);
            assert!(
                interpreted.status.success(),
                "{} compiled without the interpretation and failed with it on LilyPond {}: {}",
                fixture.id(),
                toolchain.version(),
                String::from_utf8_lossy(&interpreted.stderr)
            );
            let interpreted_pages = svg_pages(&root, "exp");
            if interpreted_pages.keys().ne(pages.keys()) {
                differing.push(format!(
                    "{}: {} page(s) without the interpretation, {} with it",
                    fixture.id(),
                    pages.len(),
                    interpreted_pages.len()
                ));
                continue;
            }
            for (page, bytes) in &pages {
                if interpreted_pages.get(page) != Some(bytes) {
                    differing.push(format!("{}: page `{page}` differs", fixture.id()));
                }
            }
            // The harness gave every score a `\midi`, so an interpreted artifact is there to
            // measure. It must be readable within the limits playback itself applies.
            if let Some(midi) = read_midi(&root, "exp") {
                let size = midi.len();
                let timeline =
                    MidiTimeline::from_bytes(&midi, Limits::DEFAULT).unwrap_or_else(|error| {
                        panic!(
                            "{}'s interpreted MIDI is outside the limits playback reads within: \
                             {error}",
                            fixture.id()
                        )
                    });
                let events = timeline.events().len();
                if largest.as_ref().is_none_or(|(_, most, _)| events > *most) {
                    largest = Some((fixture.id().to_owned(), events, size));
                }
            }
            compared += 1;
        }

        assert!(
            differing.is_empty(),
            "the interpretation changed the engraving of {} fixture(s) on LilyPond {}:\n  {}",
            differing.len(),
            toolchain.version(),
            differing.join("\n  ")
        );
        assert!(
            compared > 0,
            "no fixture was compared on LilyPond {}; every one was skipped:\n  {}",
            toolchain.version(),
            skipped.join("\n  ")
        );
        if let Some((id, events, bytes)) = &largest {
            ran.push(format!(
                "LilyPond {}: the largest interpreted artifact is {id}'s, {events} event(s) and \
                 {bytes} byte(s) — {:.1}% of the {} event limit and {:.1}% of the {} byte limit",
                toolchain.version(),
                100.0 * *events as f64 / Limits::DEFAULT.max_events as f64,
                Limits::DEFAULT.max_events,
                100.0 * *bytes as f64 / Limits::DEFAULT.max_bytes as f64,
                Limits::DEFAULT.max_bytes,
            ));
        }
        ran.push(format!(
            "LilyPond {}: {compared} fixture(s) byte-identical, {} skipped ({})",
            toolchain.version(),
            skipped.len(),
            if skipped.is_empty() {
                "none".to_owned()
            } else {
                skipped.join("; ")
            }
        ));
    }

    // Say which releases ran. A machine with one installation must not be mistaken for a
    // machine with two.
    announce(&format!(
        "engraving differential ran on:\n  {}",
        ran.join("\n  ")
    ));
}

// ---- The split adds nothing -----------------------------------------------------------------------

/// Testing 2: the MIDI a split score produces is byte-identical to the MIDI of the same music
/// written by hand as `\score { \articulate … \midi { } }`.
#[test]
fn the_split_produces_exactly_what_hand_written_articulate_produces() {
    let Some(toolchain) = require_lilypond() else {
        return;
    };
    let directory = tempfile::tempdir().unwrap();
    for name in [
        "expressive-equivalence.ly",
        "expressive-equivalence-articulated.ly",
    ] {
        std::fs::copy(fixture(name), directory.path().join(name)).unwrap();
    }
    let interpretation = directory.path().join(EXPRESSIVE_FILE_NAME);
    std::fs::write(&interpretation, EXPRESSIVE_SOURCE).unwrap();

    let split = Run {
        binary: toolchain.binary().as_std_path(),
        directory: directory.path(),
        source: "expressive-equivalence.ly",
        output: "split",
        settings: Some(&interpretation),
        svg: false,
        include_paths: &[],
        trace: None,
    }
    .go();
    assert!(
        split.status.success(),
        "{}",
        String::from_utf8_lossy(&split.stderr)
    );

    let by_hand = Run {
        binary: toolchain.binary().as_std_path(),
        directory: directory.path(),
        source: "expressive-equivalence-articulated.ly",
        output: "hand",
        settings: None,
        svg: false,
        include_paths: &[],
        trace: None,
    }
    .go();
    assert!(
        by_hand.status.success(),
        "{}",
        String::from_utf8_lossy(&by_hand.stderr)
    );

    let split_midi = read_midi(directory.path(), "split").expect("the split score wrote MIDI");
    let hand_midi = read_midi(directory.path(), "hand").expect("the hand-written score wrote MIDI");
    assert!(
        split_midi == hand_midi,
        "the split added something of its own on LilyPond {}: {} bytes against {}",
        toolchain.version(),
        split_midi.len(),
        hand_midi.len()
    );
}

// ---- Each mark, read from the bytes ---------------------------------------------------------------

/// Each mark is audible, read from the MIDI bytes rather than from the log.
#[test]
fn every_mark_is_audible_in_the_interpreted_midi() {
    let Some((timeline, _)) = interpret("expressive.ly", "") else {
        return;
    };
    let ppq = u64::from(timeline.ppq());
    let solo = track_named(&timeline, "solo:");
    let notes = note_ons(&timeline, solo);

    // A `c4-.` sounds half its length unaided — LilyPond's own `midi-length` — so the interpretation
    // must not have moved the notes around it.
    assert_eq!(notes[0], (0, 60));

    // The slur `d4( e4 f4)`: `\articulate` shortens an unslurred note to 7/8 and leaves a note under
    // a slur at its full length, so the slur is audible as the gap that is *not* there. LilyPond
    // performs nothing at all for a slur unaided.
    let lengths = sounded(&timeline, solo);
    let slurred: Vec<(u8, u64)> = lengths
        .iter()
        .filter(|(tick, _, _)| (ppq..3 * ppq).contains(tick))
        .map(|(_, key, ticks)| (*key, *ticks))
        .collect();
    assert_eq!(
        slurred,
        vec![(62, ppq), (64, ppq)],
        "a note under a slur sounds its whole written length"
    );
    // The note that ends the slur is not: `articulate.ly`'s own rule, inherited whole.
    let ending = lengths
        .iter()
        .find(|(tick, _, _)| *tick == 3 * ppq)
        .expect("the f that ends the slur");
    assert!(ending.2 < ppq, "the note ending the slur is detached");

    // The trill on `g4`, the fifth quarter: alternating 67 and 69, more than two onsets inside one
    // written quarter.
    let trill: Vec<u8> = notes
        .iter()
        .filter(|(tick, _)| (4 * ppq..5 * ppq).contains(tick))
        .map(|(_, key)| *key)
        .collect();
    assert!(
        trill.len() > 2 && trill.windows(2).all(|pair| pair[0] != pair[1]),
        "a trill sounds as alternating notes: {trill:?}"
    );
    assert_eq!(trill.iter().copied().min(), Some(67));
    assert_eq!(trill.iter().copied().max(), Some(69));

    // The trill spanner on `a4`, the quarter after it: the same shape, a tone higher.
    let spanner: Vec<u8> = notes
        .iter()
        .filter(|(tick, _)| (5 * ppq..6 * ppq).contains(tick))
        .map(|(_, key)| *key)
        .collect();
    assert!(
        spanner.len() > 2 && spanner.windows(2).all(|pair| pair[0] != pair[1]),
        "a trill spanner sounds as alternating notes: {spanner:?}"
    );
    assert_eq!(spanner.iter().copied().min(), Some(69));
    assert_eq!(spanner.iter().copied().max(), Some(71));

    // The tremolo `c4:16`, the eighth quarter: one written note, four repeated onsets of one key.
    let tremolo: Vec<(u64, u8)> = notes
        .iter()
        .copied()
        .filter(|(tick, _)| (7 * ppq..8 * ppq).contains(tick))
        .collect();
    assert_eq!(tremolo.len(), 4, "a tremolo sounds as repeated notes");
    assert!(tremolo.iter().all(|(_, key)| *key == 72));

    // The glissando `c4\glissando aes'4`, the ninth quarter: the written note keeps half its length,
    // a run of seven notes climbs the remaining half, and the target sounds **exactly** on its own
    // onset and pitch.
    let head = 8 * ppq;
    let target = 9 * ppq;
    let slide: Vec<(u64, u8)> = notes
        .iter()
        .copied()
        .filter(|(tick, _)| (head..=target).contains(tick))
        .collect();
    assert_eq!(slide.first(), Some(&(head, 72)));
    assert_eq!(
        slide.last(),
        Some(&(target, 80)),
        "the run lands exactly on the target's onset and pitch"
    );
    assert_eq!(slide.len(), 9, "the written note, seven steps, the target");
    assert!(
        slide.windows(2).all(|pair| pair[1].1 == pair[0].1 + 1),
        "the run is chromatic: {slide:?}"
    );
    // The design, as amended: the glissando lasts the written note's whole length — the note and its
    // seven steps share the quarter in eighths of it, the written pitch first.
    assert!(
        slide
            .windows(2)
            .all(|pair| pair[1].0 - pair[0].0 == ppq / 8),
        "the run is spread evenly over the written note: {slide:?}"
    );

    // The fermata on `g1`: two tempo events and no duration change. The default beat is quarter = 60
    // and `\tempo 4 = 60` restates it, so the score's own tempo events carry 1 000 000 µs per
    // quarter and the fermata's pair is that, halved, and that again.
    let changes: Vec<(u64, u32)> = timeline.tempo().changes().collect();
    let fermata_start = 12 * ppq;
    let fermata_end = fermata_start + 4 * ppq;
    assert_eq!(
        changes
            .iter()
            .copied()
            .filter(|(tick, _)| *tick >= fermata_start)
            .collect::<Vec<_>>(),
        vec![(fermata_start, 2_000_000), (fermata_end, 1_000_000)],
        "a fermata slows the beat for exactly the length of the marked event, and restores it"
    );
    // No duration change: the marked note ends where it was written to end, and the music ends
    // there too.
    assert_eq!(timeline.end_tick(), fermata_end);
}

/// The four shapes a glissando is left exactly as written in, in the MIDI file. Each written note
/// sounds once, and nothing is inserted between it and what follows — a semitone included, whose
/// run is a copy tied to the written note (see
/// `a_semitone_glissando_is_held_in_the_midi_and_slides_in_playback`).
#[test]
fn a_glissando_into_a_rest_a_skip_a_chord_or_a_semitone_is_left_as_written() {
    let Some((timeline, _)) = interpret("expressive-gaps.ly", "") else {
        return;
    };
    let ppq = u64::from(timeline.ppq());
    let notes = all_note_ons(&timeline);
    // Four bars of 4/4: `c1` at the top of each, and the three targets that sound — the chord's two
    // notes and the `cis1`.
    let onsets: Vec<u64> = notes.iter().map(|(tick, _)| *tick).collect();
    assert!(
        onsets.iter().all(|tick| tick % (4 * ppq) == 0),
        "nothing was inserted inside a written whole note: {onsets:?}"
    );
    // Four bars of 4/4: `c1` at the top of each, and the three targets that sound.

    // Each line is two bars of 4/4 — the written note and its target — so the four written notes
    // fall two whole notes apart, and each target sounds a whole note after its own note.
    assert_eq!(
        notes,
        vec![
            (0, 60),
            (8 * ppq, 60),
            (16 * ppq, 60),
            (20 * ppq, 64),
            (20 * ppq, 67),
            (24 * ppq, 60),
            (28 * ppq, 61),
        ],
        "a rest, a skip, a chord and a semitone each leave the glissando as written"
    );
}

/// ADR-0013, amended: a semitone has no pitch between its two notes, so its run is one copy of the
/// written note tied to it. The MIDI file holds the note exactly as written — one note-on, no
/// attack at the copy — the trace records the copy, marked, at the moment the slide begins, and
/// playback bends from there into the target. Heard in use: `a1\glissando bes1` sounded as two
/// notes with nothing between them.
#[test]
fn a_semitone_glissando_is_held_in_the_midi_and_slides_in_playback() {
    let Some(toolchain) = require_lilypond() else {
        return;
    };
    let directory = tempfile::tempdir().unwrap();
    let name = "expressive-gaps.ly";
    std::fs::copy(fixture(name), directory.path().join(name)).unwrap();
    let interpretation = directory.path().join(EXPRESSIVE_FILE_NAME);
    std::fs::write(&interpretation, EXPRESSIVE_SOURCE).unwrap();
    let performer = directory.path().join(performance::PERFORMER_FILE_NAME);
    std::fs::write(&performer, PERFORMER_SOURCE).unwrap();
    let combined = directory.path().join("lilyforge-combined.ly");
    std::fs::write(
        &combined,
        format!(
            "\\include \"{}\"\n\\include \"{}\"\n",
            interpretation.display(),
            performer.display()
        ),
    )
    .unwrap();
    let trace_path = directory.path().join("trace.txt");
    let output = Run {
        binary: toolchain.binary().as_std_path(),
        directory: directory.path(),
        source: name,
        output: "traced",
        settings: Some(&combined),
        svg: false,
        include_paths: &[],
        trace: Some(trace_path.clone()),
    }
    .go();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let bytes = read_midi(directory.path(), "traced").expect("MIDI");
    let trace = performance::read(
        &std::fs::read_to_string(&trace_path).unwrap(),
        PerformanceLimits::DEFAULT,
    )
    .unwrap();

    // `c1\glissando cis1`, the fourth line: the written C at whole note 6, its tied copy marked at
    // 6½, and nothing else in the score marked.
    let marked: Vec<(i64, i64, u8)> = trace
        .notes
        .iter()
        .filter(|note| note.slide)
        .map(|note| (note.moment.numerator, note.moment.denominator, note.key))
        .collect();
    assert_eq!(marked, vec![(13, 2, 60)]);

    let (rendered, report) = slide::render(&smf::read(&bytes, Limits::DEFAULT).unwrap(), &trace, 0);
    assert_eq!(
        report,
        SlideReport {
            rendered: 1,
            stepped: 0
        }
    );
    let rendered = MidiTimeline::from_file(&rendered);
    let ppq = u64::from(rendered.ppq());
    let (onset, target) = (24 * ppq, 28 * ppq);
    // The same note-ons as the MIDI file — the C held, the C-sharp struck at its own onset …
    assert_eq!(
        all_note_ons(&rendered),
        all_note_ons(&MidiTimeline::from_bytes(&bytes, Limits::DEFAULT).unwrap())
    );
    // … and a bend over the whole written C, from its onset to the C-sharp's, not from the copy's
    // moment: the glissando lasts its written note's whole length.
    let bends: Vec<(u64, u16)> = rendered
        .events()
        .iter()
        .filter_map(|event| match event.message.kind {
            ChannelKind::PitchBend { value } => Some((event.tick, value)),
            _ => None,
        })
        .collect();
    let (ramp, reset) = bends.split_at(bends.len() - 1);
    assert_whole_note_slide(ramp, onset, target, 8192 + 4096);
    assert_eq!(reset, [(target, 8192)]);
}

/// A fermata carried by one staff of two changes no written duration, so the two tracks' onsets
/// stay equal tick for tick.
#[test]
fn a_fermata_in_one_staff_keeps_both_staves_in_step() {
    let Some((timeline, _)) = interpret("expressive-fermata-two-staves.ly", "") else {
        return;
    };
    let up = note_ons(&timeline, track_named(&timeline, "up:"));
    let down = note_ons(&timeline, track_named(&timeline, "down:"));
    assert_eq!(up.len(), down.len());
    let up_ticks: Vec<u64> = up.iter().map(|(tick, _)| *tick).collect();
    let down_ticks: Vec<u64> = down.iter().map(|(tick, _)| *tick).collect();
    assert_eq!(
        up_ticks, down_ticks,
        "the staff without the fermata stays in step with the staff that has it"
    );

    // And the beat really did slow for the marked whole note only.
    let ppq = u64::from(timeline.ppq());
    let changes: Vec<(u64, u32)> = timeline.tempo().changes().collect();
    assert_eq!(
        changes
            .iter()
            .copied()
            .filter(|(tick, _)| *tick > 0)
            .collect::<Vec<_>>(),
        vec![(4 * ppq, 2_000_000), (8 * ppq, 1_000_000)]
    );
}

// ---- The trace, and the degraded path -------------------------------------------------------------

/// Testing 5: the trace survives the rewrite. Its note count equals the MIDI's note-ons, every note
/// a slide or an ornament added carries the written note's origin, and the score ordinals are
/// unchanged.
#[test]
fn the_performance_trace_survives_the_interpretation() {
    let Some(toolchain) = require_lilypond() else {
        return;
    };
    let directory = tempfile::tempdir().unwrap();
    let name = "expressive.ly";
    std::fs::copy(fixture(name), directory.path().join(name)).unwrap();
    let interpretation = directory.path().join(EXPRESSIVE_FILE_NAME);
    std::fs::write(&interpretation, EXPRESSIVE_SOURCE).unwrap();
    let performer = directory.path().join(performance::PERFORMER_FILE_NAME);
    std::fs::write(&performer, PERFORMER_SOURCE).unwrap();
    let combined = directory.path().join("lilyforge-combined.ly");
    std::fs::write(
        &combined,
        format!(
            "\\include \"{}\"\n\\include \"{}\"\n",
            interpretation.display(),
            performer.display()
        ),
    )
    .unwrap();
    let trace_path = directory.path().join("trace.txt");

    let output = Run {
        binary: toolchain.binary().as_std_path(),
        directory: directory.path(),
        source: name,
        output: "traced",
        settings: Some(&combined),
        svg: false,
        include_paths: &[],
        trace: Some(trace_path.clone()),
    }
    .go();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let bytes = read_midi(directory.path(), "traced").expect("MIDI");
    let timeline = MidiTimeline::from_bytes(&bytes, Limits::DEFAULT).unwrap();
    let text = std::fs::read_to_string(&trace_path).unwrap();
    let trace = performance::read(&text, PerformanceLimits::DEFAULT).unwrap();

    // The score writes one MIDI file, exactly as it does without the interpretation: the `\midi`-only
    // clone prints nothing and takes no extra ordinal.
    assert_eq!(trace.scores, 1);
    assert_eq!(
        trace.notes.len(),
        all_note_ons(&timeline).len(),
        "the trace's note count equals the MIDI's note-ons"
    );
    // Every note carries an origin — an ornament's and a slide's notes are copies of the written
    // note, so they name the source the proofreader is reading.
    assert!(trace.notes.iter().all(|note| note.origin.is_some()));
    // And they name only lines of this fixture, never a line of the interpretation.
    assert_eq!(trace.files, vec![name.to_owned()]);

    // The glissando's run: nine note-ons — the written note, seven steps and the target — that all
    // name the line the glissando is written on, and one origin for the written note among them.
    let glissando_line = std::fs::read_to_string(fixture(name))
        .unwrap()
        .lines()
        .position(|line| line.contains("\\glissando"))
        .unwrap() as u32
        + 1;
    let run: Vec<&performance::PerformedNote> = trace
        .notes
        .iter()
        .filter(|note| {
            note.origin
                .is_some_and(|origin| origin.line == glissando_line)
        })
        .collect();
    let written = run[0].origin.unwrap();
    assert!(
        run.iter().take(8).all(|note| note.origin == Some(written)),
        "every note the slide added carries the written note's origin"
    );

    // End to end: following an interpreted performance. A trill, a tremolo
    // and a glissando each sound many times from one written note, and each locates to **one**
    // place in the source — `Exact`, not `Ambiguous`.
    let mapping = ScoreMapping::build(&timeline, &trace, 0);
    assert_eq!(mapping.coverage().0, mapping.coverage().1);
    let text = std::fs::read_to_string(fixture(name)).unwrap();
    // The music, not the header comments that name the same marks.
    let at = |needle: &str| -> (u32, u32) {
        let line = text
            .lines()
            .position(|line| !line.trim_start().starts_with('%') && line.contains(needle))
            .unwrap_or_else(|| panic!("`{needle}` is not in {name}'s music"));
        let character = text.lines().nth(line).unwrap().find(needle).unwrap();
        (line as u32 + 1, character as u32)
    };
    for (mark, needle) in [
        ("the trill", r"g4\trill"),
        ("the trill spanner", r"a4\startTrillSpan"),
        ("the tremolo", "c4:16"),
        ("the glissando", r"c4\glissando"),
    ] {
        let (line, character) = at(needle);
        let located = mapping.locate(name, line, character);
        assert_eq!(
            (located.state, located.times.len()),
            (FollowState::Exact, 1),
            "{mark} sounds many times but is one place in the source"
        );
    }

    let (line, character) = at(r"c4\glissando");
    the_marked_run_slides(&bytes, &trace, name, line, character);
}

/// ADR-0013, amended: playback sounds the marked run of `expressive.ly`'s `c4\glissando aes'4` as
/// the written note bending into the target — the C held from its onset to the A-flat's, no
/// chromatic note between them, and a bend that rises from the run's first onset to the target's
/// pitch. `bytes` and `trace` are one interpreted build's; `line` and `character` locate the
/// glissando in `name`.
fn the_marked_run_slides(
    bytes: &[u8],
    trace: &performance::Performance,
    name: &str,
    line: u32,
    character: u32,
) {
    // The seven steps, and nothing else in the score, are marked as a slide's.
    let marked: Vec<u8> = trace
        .notes
        .iter()
        .filter(|note| note.slide)
        .map(|note| note.key)
        .collect();
    assert_eq!(marked, (73..80).collect::<Vec<u8>>());

    let (rendered, report) = slide::render(&smf::read(bytes, Limits::DEFAULT).unwrap(), trace, 0);
    assert_eq!(
        report,
        SlideReport {
            rendered: 1,
            stepped: 0
        }
    );
    let rendered = MidiTimeline::from_file(&rendered);
    let solo = track_named(&rendered, "solo:");
    let ppq = u64::from(rendered.ppq());
    let (head, target) = (8 * ppq, 9 * ppq);
    assert_eq!(
        note_ons(&rendered, solo)
            .into_iter()
            .filter(|(tick, _)| (head..=target).contains(tick))
            .collect::<Vec<_>>(),
        vec![(head, 72), (target, 80)]
    );
    let bends: Vec<(u64, u16)> = rendered
        .events()
        .iter()
        .filter(|event| event.track == solo)
        .filter_map(|event| match event.message.kind {
            ChannelKind::PitchBend { value } => Some((event.tick, value)),
            _ => None,
        })
        .collect();
    let (ramp, reset) = bends.split_at(bends.len() - 1);
    // The bend leaves the written note at its onset: the glissando lasts the whole quarter.
    assert!(ramp
        .first()
        .is_some_and(|(tick, _)| (head..head + ppq / 8).contains(tick)));
    assert!(ramp.iter().all(|(tick, _)| (head..target).contains(tick)));
    assert_whole_note_slide(ramp, head, target, 16383);
    assert_eq!(reset, [(target, 8192)]);
    // Following is unchanged by it: the glissando is still one place in the source.
    let located = ScoreMapping::build(&rendered, trace, 0).locate(name, line, character);
    assert_eq!(
        (located.state, located.times.len()),
        (FollowState::Exact, 1)
    );
}

/// With `articulate.ly` unavailable the build succeeds, says so, and still performs glissandi and
/// fermatas.
#[test]
fn the_build_succeeds_and_still_slides_without_articulate() {
    let prelude =
        format!("#(define {ARTICULATE_FILE_VARIABLE} \"lilyforge-no-such-articulate.ly\")\n");
    let Some((timeline, _)) = interpret("expressive.ly", &prelude) else {
        return;
    };
    let ppq = u64::from(timeline.ppq());
    let notes = note_ons(&timeline, track_named(&timeline, "solo:"));

    // No `articulate.ly`, so no ornaments: the trill is one note.
    assert_eq!(
        notes
            .iter()
            .filter(|(tick, _)| (4 * ppq..5 * ppq).contains(tick))
            .count(),
        1,
        "without articulate.ly a trill is one note again"
    );
    // The design still applies: the slide is there, and it lands on the target.
    let slide: Vec<(u64, u8)> = notes
        .iter()
        .copied()
        .filter(|(tick, _)| (8 * ppq..=9 * ppq).contains(tick))
        .collect();
    assert_eq!(slide.len(), 9);
    assert_eq!(slide.last(), Some(&(9 * ppq, 80)));
    // And so does the design.
    assert!(timeline
        .tempo()
        .changes()
        .any(|(tick, micros)| tick == 12 * ppq && micros == 2_000_000));
}

/// The beat slows by a factor per kind of fermata, for exactly the length of the marked event, and
/// is restored after it. A multi-measure rest counts: it carries its marks as
/// `MultiMeasureArticulationEvent`s rather than `ArticulationEvent`s, and a fermata over a held
/// silence is as real as one over a held note.
#[test]
fn every_kind_of_fermata_slows_the_beat_by_its_own_factor() {
    let Some((timeline, _)) = interpret("expressive-fermatas.ly", "") else {
        return;
    };
    let bar = u64::from(timeline.ppq()) * 4;
    // `\tempo 4 = 60` is one microsecond per quarter; a fermata divides the beat, which multiplies
    // the microseconds. The fixture puts an unmarked bar between every marked one, in the order of
    // this table.
    let beat = 1_000_000u64;
    let factors = [
        ("fermata, over a multi-measure rest", 2, 1),
        ("fermata, over a rest", 2, 1),
        ("shortfermata", 3, 2),
        ("longfermata", 3, 1),
        ("verylongfermata", 4, 1),
        ("henzeshortfermata", 3, 2),
        ("henzelongfermata", 3, 1),
        ("veryshortfermata", 3, 2),
    ];
    let mut expected = vec![(0, beat as u32)];
    for (index, (_, numerator, denominator)) in factors.iter().enumerate() {
        let marked = (index as u64 * 2 + 1) * bar;
        expected.push((marked, (beat * numerator / denominator) as u32));
        expected.push((marked + bar, beat as u32));
    }
    assert_eq!(
        timeline.tempo().changes().collect::<Vec<_>>(),
        expected,
        "each of {} kinds slows the beat by its own factor, for its own bar only",
        factors.len()
    );
    // And no written duration moved: seventeen bars in, seventeen bars out.
    assert_eq!(timeline.end_tick(), 17 * bar);
}

/// The error-handling contract: a pass that raises warns once, naming the score, and **that score
/// is performed exactly as written**. No failure of the interpretation may fail a build that would
/// otherwise have succeeded.
///
/// `lf:glissando-maximum` is a parser variable, so a settings file loaded *after* the
/// interpretation can give the glissando pass arithmetic it cannot do — which is the only honest way to exercise a
/// `catch` that exists for bugs nobody has written yet.
#[test]
fn a_pass_that_raises_performs_that_score_exactly_as_written() {
    let Some(toolchain) = require_lilypond() else {
        return;
    };
    let name = "expressive.ly";
    let Some((_, broken)) =
        interpret_with(name, "", "#(set! lf:glissando-maximum 'not-a-number)\n")
    else {
        return;
    };

    // The same source with nothing loaded at all.
    let directory = tempfile::tempdir().unwrap();
    std::fs::copy(fixture(name), directory.path().join(name)).unwrap();
    let output = Run {
        binary: toolchain.binary().as_std_path(),
        directory: directory.path(),
        source: name,
        output: "plain",
        settings: None,
        svg: false,
        include_paths: &[],
        trace: None,
    }
    .go();
    assert!(output.status.success());
    let plain = read_midi(directory.path(), "plain").expect("MIDI");

    assert!(
        broken == plain,
        "a raising pass left the score changed: {} bytes against {}",
        broken.len(),
        plain.len()
    );
}

// ---- Both releases --------------------------------------------------------------------------------

/// Determinism: the same source and the same mode produce the same MIDI — twice on one release, and
/// across every installed supported release. On a machine with one installation this says so rather
/// than passing quietly.
#[test]
fn every_installed_release_produces_the_same_interpreted_midi() {
    let toolchains = every_lilypond();
    if toolchains.is_empty() {
        return;
    }
    let mut produced: Vec<(String, Vec<u8>)> = Vec::new();
    for toolchain in &toolchains {
        let directory = tempfile::tempdir().unwrap();
        let name = "expressive.ly";
        std::fs::copy(fixture(name), directory.path().join(name)).unwrap();
        let interpretation = directory.path().join(EXPRESSIVE_FILE_NAME);
        std::fs::write(&interpretation, EXPRESSIVE_SOURCE).unwrap();
        let output = Run {
            binary: toolchain.binary().as_std_path(),
            directory: directory.path(),
            source: name,
            output: "same",
            settings: Some(&interpretation),
            svg: false,
            include_paths: &[],
            trace: None,
        }
        .go();
        assert!(
            output.status.success(),
            "{name} did not compile on LilyPond {}: {}",
            toolchain.version(),
            String::from_utf8_lossy(&output.stderr)
        );
        let once = read_midi(directory.path(), "same").expect("MIDI");

        // The design, determinism: the same source and the same mode, compiled again, byte for byte.
        // Worth asserting here rather than in a test of its own, because a machine with one
        // installation would otherwise learn nothing from this test at all.
        let again = Run {
            binary: toolchain.binary().as_std_path(),
            directory: directory.path(),
            source: name,
            output: "twice",
            settings: Some(&interpretation),
            svg: false,
            include_paths: &[],
            trace: None,
        }
        .go();
        assert!(again.status.success());
        assert!(
            read_midi(directory.path(), "twice").expect("MIDI") == once,
            "two builds of one source in one mode disagreed on LilyPond {}",
            toolchain.version()
        );

        produced.push((toolchain.version().to_string(), once));
    }

    let (first_version, first) = &produced[0];
    for (version, bytes) in &produced[1..] {
        assert!(
            bytes == first,
            "LilyPond {version} and {first_version} disagree about the interpreted MIDI \
             ({} bytes against {})",
            bytes.len(),
            first.len()
        );
    }
    announce(&format!(
        "interpreted MIDI is identical on: {}",
        produced
            .iter()
            .map(|(version, _)| version.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    ));
}
