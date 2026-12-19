# Project generation

> **Purpose**: define the versioned instrumentation specification, what a generated project contains
> and why, the readability criteria its source is reviewed against, the creation guarantee, and the
> wizard and headless surfaces. **Audience**: users writing or sharing an `instrumentation.toml`,
> and contributors changing `lilyproject::instrumentation`.
>
> **Schema**: [`instrumentation-spec.schema.json`](instrumentation-spec.schema.json), generated
> from the Rust model it describes and checked against it by
> `lilyproject::instrumentation::tests::the_schema_document_is_the_model_s_own`.

---

## 1. Two ways to start a project

The six embedded templates (`lilyforge project new --template`, the wizard's **Template** tab) stay
what they were: fixed files with literal `{{title}}` substitution, never a template language.

**Generation** is the other way. A person describes an ensemble — instruments, how their players
share staves, how staves are grouped, which scores and parts to build, how files are laid out — and
LilyForge writes a readable multi-file project from that description. The description is a small
TOML file, not a score format: it names LilyPond concepts (a `\transposition` pitch, a clef, a
`StaffGroup`, a paper size) and nothing a LilyPond user would have to translate.

```text
EnsembleSpec ─validate::resolve─> Resolved ─generate─> GeneratedProject ─create_project─> disk
  TOML / JSON     problems with                          files + targets,       staging, then
                  stable codes                           nothing written        one rename
```

Everything before `create_project` is pure. The wizard regenerates after every edit and shows the
exact files; `lilyforge project generate --dry-run` prints the same thing.

## 2. The specification, version 1

Every key is kebab-case. Every table rejects keys it does not know, so a typo is an error naming
the key rather than a setting silently ignored. A file declaring a newer `spec-version` than this
build reads is refused by name (`update LilyForge, or rewrite the file for version 1`).

```toml
spec-version = 1
layout = "per-instrument"          # or "shared-music", "single-file"
order = ["woodwinds", "violin-1"]  # optional: the top level of the score

[project]
title = "Serenade"
subtitle = "for winds and strings"
composer = "A. Composer"
name = ""                          # empty: the destination folder's name

[music]
lilypond-version = "2.24.0"        # every \version, and the manifest's >= requirement
language = "nederlands"            # every \language, and how every pitch is spelled
pitch-entry = "relative"           # or "fixed", "absolute"
key-tonic = "ees"
key-mode = "major"
time = "3/4"

[house-style]                      # optional
kind = "generate"                  # or: kind = "include", path = "../shared/house.ily"

[targets.full-score]
enabled = true
pitch = "transposed"               # or "concert"
midi = true
paper = { size = "a3", orientation = "portrait" }

[targets.study-score]
enabled = true
pitch = "concert"
staff-size = 14

[targets.parts]
enabled = true
compress-rests = true
paper = { size = "a4" }

[[instruments]]
id = "clarinet"
name = "Clarinet in B♭"
short-name = "Cl."
count = 2
combine = "part-combine"           # or "separate"
transposition = "bes"
midi-instrument = "clarinet"

[[instruments]]
id = "violin-1"
name = "Violin I"
role = "section"
divisi = 2
staff = { type = "single", clef = "treble" }

[[groups]]
id = "woodwinds"
kind = "bracket"                   # "brace", "choir", "square", "none"
members = ["clarinet"]
```

### 2.1 Pitches

Every pitch in a specification — `key-tonic`, `transposition`, `reference` — is written the way
LilyPond writes an absolute pitch by default: **nederlands** note names with `'` and `,` octave
marks (`bes`, `f`, `c''`, `ees,`). That spelling is independent of `music.language`: the generator
respells every pitch through the embedded builtin database of the chosen release, so a
specification means the same thing whatever language its output uses.

`transposition` is the **sounding pitch of a written `c'`**, exactly `\transposition`'s argument: `bes`
for a B♭ clarinet, `f` for a horn in F, `c''` for a piccolo, `c` for a contrabass.

### 2.2 Instruments

| Key | Meaning |
|---|---|
| `id` | Lowercase letters, digits and single hyphens, starting with a letter, at most 40 characters. Names files (`music/<id>.ily`, `parts/<id>.ly`), staves and — in camel case with digits spelled as words — variables: `violin-1` → `violinOneMusic`. |
| `kind` | The catalogue entry it came from. Informational: the generator reads nothing else from it. |
| `name`, `short-name` | `instrumentName`, `shortInstrumentName`, and the part's `instrument` header. |
| `count` | Numbered players, 1–8. Each has its own variable and part: `Flute 1`, `Flute 2`. |
| `combine` | `separate` (a staff each) or `part-combine`: exactly two players on one staff through `\partCombine`, which prints *a2* and *Solo* itself. |
| `role`, `divisi` | A `section` may be divided into 2–4 divisi staves, each its own variable, grouped under a square bracket and hidden by `\RemoveAllEmptyStaves` until it holds music. |
| `doubles` | Other instruments a player takes up, named in the part header. |
| `staff` | `single` (clef), `grand` (2 clefs in a `PianoStaff`, or 3 with a pedal staff beside it), `percussion` (5 lines, or 1 with `percussion-style`), `tablature` (clef, predefined tuning, optional notation staff), `vocal` (clef, optional `\lyricmode` variable and `Lyrics`). |
| `reference` | Where `\relative`/`\fixed` starts. Default: from the clef (`treble` → `c''`, `alto` → `c'`, `bass` → `c`, `treble_8` → `c'`). |
| `midi-instrument` | A General MIDI name from LilyPond's `instrument-names-alist`. Not written on a percussion staff, which plays on the drum channel. |
| `part` | Whether each player gets an extracted part. |

### 2.3 Score order and groups

`groups` name their members — instruments or other groups, up to four levels deep. `order` names
the top level. An empty `order` means declaration order: an instrument outside every group appears
where it is declared, and each outermost group appears where its first instrument is declared. Every
instrument and group appears exactly once in the resolved tree; a member listed twice, an unknown
id, a cycle, or an `order` that omits or nests something is refused.

### 2.4 Layout

| `layout` | Files |
|---|---|
| `per-instrument` | `music/global.ily`, one `music/<id>.ily` per instrument, `score.ly`, `study-score.ly`, `parts/<player>.ly` |
| `shared-music` | `music.ily` holding `global` and every variable, the same entry files |
| `single-file` | `score.ly` only. Refused with parts or a study score, which need a second entry file reading the same music. |

`house-style = { kind = "generate" }` adds `style/house-style.ily` with empty `\paper` and `\layout`
blocks every entry file includes; `kind = "include"` includes a file the user already has, its path
rewritten relative to each entry file.

### 2.5 Problems

Each problem has a `severity`, a stable `code`, the `path` of the field (`instruments[2].combine`)
and a message a person can act on. Errors refuse generation; warnings accompany a project.

| Code | Severity | When |
|---|---|---|
| `spec.version.unsupported` | error | `spec-version` is not 1 |
| `spec.lilypond.invalid`, `spec.lilypond.too-old` | error | not a release, or older than 2.24.0 |
| `spec.language.unknown` | error | the release has no such note-name language (the message lists its languages) |
| `spec.pitch.invalid` | error | not a nederlands absolute pitch |
| `spec.time.invalid` | error | not `n/d` with `d` a power of two ≤ 64 |
| `spec.text.empty`, `.too-long`, `.control`, `.path-separator` | error | a name that cannot be written into a LilyPond string or a folder name |
| `spec.instruments.empty`, `.too-many` | error | no instrument, or more than 64 |
| `spec.id.invalid`, `spec.id.duplicate` | error | an id outside the alphabet, or used twice |
| `spec.names.collision` | error | two instruments would define the same variable or part file |
| `spec.count.range` | error | players outside 1–8 |
| `spec.combine.count`, `spec.combine.staff` | error | `part-combine` without exactly two players on a single staff |
| `spec.divisi.range`, `.solo`, `.staff` | error | divisi outside 2–4, on a soloist, or not on one player's single staff |
| `spec.staff.grand-count`, `.percussion-lines`, `.tuning` | error | a grand staff of other than 2–3 staves, a percussion staff of other than 1 or 5 lines, an unknown tuning |
| `spec.clef.unknown` | error | a clef the generator does not write |
| `spec.midi.unknown` | error | a MIDI instrument name LilyPond does not know |
| `spec.midi.percussion`, `spec.pitch.percussion` | warning | settings a percussion staff ignores |
| `spec.midi.channels` | warning | more distinct MIDI instruments than the 15 melodic channels |
| `spec.group.empty`, `.member-unknown`, `.member-repeated`, `.cycle`, `.depth` | error | see §2.3 |
| `spec.group.brace-nested` | warning | a brace around groups |
| `spec.order.unknown`, `.nested`, `.repeated`, `.incomplete` | error | see §2.3 |
| `spec.targets.none` | error | nothing to build |
| `spec.layout.single-file` | error | see §2.4 |
| `spec.parts.none-selected` | warning | parts enabled, but no instrument has `part = true` |
| `spec.paper.unknown`, `spec.staff-size.range` | error | a paper size LilyPond does not define, a staff size outside 8–40 pt |
| `spec.house-style.path` | error | an include path that is empty or contains a quote |
| `spec.house-style.absolute` | warning | an absolute include path only works on one machine |

## 3. The catalogue and presets

`lilyforge project instruments` and `project/instrumentation-catalog` list 45 instruments in seven
families and five presets (`orchestra`, `string-quartet`, `wind-quintet`, `satb-piano`,
`jazz-combo`). A catalogue entry is only a pre-filled instrument; a specification may describe an
instrument the catalogue has never heard of. Its facts are LilyPond's own: clef names `\clef`
accepts, `\transposition` pitches, General MIDI names from `scm/lily/midi.scm`, tunings from
`ly/string-tunings-init.ly`, paper sizes from `scm/lily/paper.scm`. The gated test
`every_name_the_validator_accepts_is_one_lilypond_knows` asks the installed LilyPond to confirm
each.

## 4. What the generated source looks like, and the review criteria

The golden fixtures under `crates/lilyproject/tests/instrumentation/` are held to these criteria.
A change to a generated line shows up as a diff against a fixture a person has read; regenerate
with `LILYFORGE_BLESS=1` and review the diff before committing it.

1. **One variable per player, named for it.** `clarinetOneMusic`, `pianoUpperMusic`,
   `violinOneDivisiAMusic`, `sopranoLyrics`. No numbered or hashed names.
2. **Written pitch in variables; key and time said once.** Every music variable starts with its
   `\clef` and `\global`, or `\transpose <t> c' \global` for a transposing instrument, so its
   written key is correct without being repeated per instrument. A comment above it states the
   transposition in the output language: `% Written pitch: a written do' sounds la (\transposition la).`
3. **`\transposition` on the staff, never in the variable.** `\transpose` does not change
   `\transposition`: a concert-pitch score reading a variable that carried one would sound
   transposed twice. Staves showing written pitch say `{ \transposition bes \clarinetMusic }`; a
   concert score says `\transpose c' bes \clarinetMusic`, and keeps octave transpositions written.
4. **Every entry file includes only what it reads, relative to itself.** A part includes
   `../music/global.ily` and its own instrument's file, so it compiles with a bare `lilypond`, not
   only through LilyForge.
5. **Nothing that says nothing.** No empty `\with`, no empty header field, no bar check the
   formatter would move to a line of its own. Every placeholder is one empty bar of the time
   signature (`R2.`, `R1*5/4`).
6. **Already formatted.** Every generated `.ly`/`.ily` file parses with no syntax error and is a
   fixed point of `lilyforge fmt` and of the language server's formatting
   (`every_generated_source_parses_cleanly_and_is_already_formatted`).
7. **Names fit the page.** LilyPond does not widen `indent` for a long instrument name; each score
   sets `indent`/`short-indent` from its longest names (1.9 mm per character at staff size 20,
   scaled, plus 3 mm).
8. **A score with MIDI maps channels per instrument** (`midiChannelMapping = #'instrument`), since
   an orchestra has more staves than MIDI has channels.

## 5. What was verified against LilyPond, and how

Every construct the generator writes was compiled, not recalled:

| Observation | Where it is kept |
|---|---|
| Every entry file of every fixture — scores, study scores and parts of an orchestra, a trio in Italian note names with a concert-pitch score and house style, a single-file motet with a pedal organ and one-line percussion, a jazz combo with tablature — compiles with **no warning** on LilyPond 2.26.0 (the gated test) and 2.24.4 (39 entry files, recorded when the fixtures were blessed). | `instrumentation_golden.rs::every_entry_file_of_every_fixture_compiles_without_a_warning` |
| A concert-pitch score and a transposed score of the same music produce **identical MIDI tracks**; with `\transposition` inside the variable the concert score's clarinet sounded a whole tone low. | `a_concert_pitch_score_sounds_exactly_like_a_transposed_one` |
| `\paper { paper-size = "a3landscape" }` is silently ignored by 2.24.4 (the PDF stays A4 portrait); `#(set-paper-size "a3landscape")` applies, and `'landscape` as a second argument rotates the printed page instead. | this document; the generator writes `"<size>landscape"` |
| A `TabStaff` under a notation staff doubles every note in MIDI; `\remove Staff_performer` in its `\with` removes the duplicate track with no warning in a layout-only part. | this document |
| More than 16 staves in one `\midi` score warn *MIDI channel wrapped around*; `midiChannelMapping = #'instrument` does not. | this document |
| Every clef, tuning, paper size and MIDI name the validator accepts is known to the installed LilyPond. | `every_name_the_validator_accepts_is_one_lilypond_knows` |

Generating these projects also found three defects in LilyForge's own parser, each fixed in
`lilyparse` and pinned by a test against the LilyPond behaviour observed: embedded Scheme in a
`\paper`/`\header`/`\layout`/`\midi` body was a syntax error; `\lyricsto "voice" \words` and
`\addlyrics \words` were refused although LilyPond accepts them (and refuses `\lyricmode \words`);
and `\consists`/`\remove` lost their argument to a separate formatter line
(`docs/LILYPOND-GRAMMAR.md` §9.1).

## 6. Creating a project: all of it, or none of it

`create_project` writes every file into a hidden staging directory beside the destination, named
with `ATOMIC_WRITE_TMP_PREFIX` so a workspace index watching the parent ignores it, and then renames
it into place. The destination must not exist, or must be an empty folder; its parent must exist.

- A destination that holds anything is refused **before** a byte is written, and again at the
  rename: a folder that filled up during staging is never replaced, and a rename never replaces
  anything that appeared at the destination.
- A failure while staging removes the staging directory: the destination does not exist, or is the
  empty folder it was.
- **Not** protected: a stop of the process *during staging* leaves the hidden staging directory
  behind; the destination is untouched.

Refusals carry stable codes: `project.create.not-empty`, `.not-a-directory`, `.parent-missing`,
`.invalid-destination`, `.unsafe-path`, `.io`. The tests inject a staging failure and race a writer
into the destination between staging and the rename.

## 7. Surfaces

### 7.1 The wizard

**Project: New From Instrumentation…** in the Command Palette (or **Project: New From Template…**,
starting point **Custom instrumentation**):

1. **Ensemble** — start from a preset or from nothing; add catalogue instruments by name; reorder rows
   among their siblings; tick rows at the same level and **Group selected** (groups nest); edit an
   instrument's players, combination, role and divisi, transposition, staff type and its clefs,
   tuning, lines or lyrics, MIDI instrument and part; edit a group's name and delimiter, or ungroup
   it.
2. **Targets and layout** — title, composer, LilyPond version, note names, pitch entry, key and
   time; full score, study score and parts with paper, orientation, pitch and staff size; file
   layout; house style; whether to save the specification into the project.
3. **Review and create** — the destination (checked as it is typed), every problem with its field,
   the file tree and the exact source of any file, the targets, **Validate with LilyPond** and
   **Create project**.

Every edit asks `project/generate-preview` again; an answer for an older edit is dropped. The answer
is well inside the 200 ms budget: about 2 ms for the orchestra preset, and about 8 ms for the
largest specification validation admits — 64 instruments of eight players each, every one with a
part (release build, macOS development machine, 2026-09-16;
`lilybridge::domain::generate::tests::regeneration_feedback_is_inside_the_prompts_budget_for_the_largest_specification`).
**Validate with LilyPond** builds the default score and the first part of the project, staged in a
private folder under the cache, with the `check` profile through the IDE's build scheduler; any edit
cancels it, and the cancellation reaches the running LilyPond. **Create project** writes the project
(§6) and opens it: its manifest already declares every target with its name and role, the default
target and the `>=` LilyPond requirement, so the build target selector and toolchain resolution need
nothing more.

### 7.2 Headless

```text
lilyforge project instruments
lilyforge project generate --preset orchestra --emit-spec > instrumentation.toml
lilyforge project generate ~/scores/serenade --spec instrumentation.toml --dry-run --print
lilyforge project generate ~/scores/serenade --spec instrumentation.toml --save-spec
lilyforge build ~/scores/serenade
lilyforge build ~/scores/serenade --entry parts/clarinet-1.ly
```

`docs/CLI.md` §4.5 documents the flags, JSON and exit codes. The bridge methods are
`project/instrumentation-catalog`, `project/generate-preview`, `project/generate` and
`project/generate-validate` (`docs/BRIDGE-PROTOCOL.md`).

## 8. Scope kept out

No MusicXML, no note content beyond one empty bar, no orchestration advice (ranges, balance,
doublings beyond naming them), no instrument changes inside a part (`\instrumentSwitch`), no
cue notes, no divisi on a shared staff, no transposition of tablature. Each is either a non-goal
(`docs/NON-GOALS.md`) or something a person writes into the generated source, which is the point
of it being readable.
