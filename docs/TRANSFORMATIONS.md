# Semantic source transformations

> **Purpose**: the exact semantic contract of every transformation LilyForge applies to LilyPond
> source — what it changes, what it keeps, what it assumes, and what it refuses.
> **Audience**: a musician deciding whether to trust one, and anyone changing one.
>
> **Code**: `crates/lilyparse/src/transform/`, `crates/lilyparse/src/music/analysis/`.

---

## 1. The contract every transformation keeps

1. **It validates its region first.** A selection that cuts through a note, a cursor outside the
   construct the transformation works on, music in lyric, chord, drum or figure mode, markup or
   Scheme: each is a refusal naming what is wrong. Nothing falls back to text substitution.
2. **It states its assumptions** before anything is applied.
3. **Its edits are exact text edits** against a named revision of each document (a 64-bit FNV-1a
   fingerprint of the text). Applying them to text that has moved on is refused as `stale-base`.
4. **It changes only what it must.** Inside the region, what the operation says. Outside it, only
   the octave marks and durations the change makes necessary for untouched notes to keep their
   meaning — each counted in the plan's summary.
5. **It verifies itself.** The edited source is analysed again and every event is compared with
   what the transformation claims. The result is one of:

   | State | Meaning |
   |---|---|
   | `verified` | Every compared pitch, length and onset matched the claim. |
   | `failed` | At least one did not. The plan is never applied, by the IDE or the CLI. |
   | `inconclusive` | Nothing contradicted the claim, but part of the affected music could not be modelled statically (Scheme-generated music before it, an unknown command). The IDE applies it only through a separately labelled action. |
   | `not-claimed` | The transformation deliberately changes the music (a `\repeat`). |

   A clean parse or a successful compile is **never** reported as evidence of equivalence.

A refusal has one of six kinds: `unsupported-syntax`, `ambiguous-semantics`, `invalid-parameter`,
`nothing-to-change`, `not-project-owned` (it would edit a file outside the project), and
`stale-base`. Every refusal and assumption carries a stable code (`transform.refused.<reason>`,
`transform.assumption.<reason>`) for localisation.

## 2. What "meaning" is measured against

`lilyparse::music::analysis` interprets written music statically: absolute pitches, effective
durations and moments. Its rules were observed with `display-lily-music` against LilyPond 2.26.0,
and `crates/lilyparse/tests/music_analysis_oracle.rs` re-asserts them against the installed binary
on every gated run:

- A duration left out repeats the previous one **in source order** — across assignments, `\score`
  blocks and included text — including its multiplier. A tuplet's span duration (`\tuplet 3/2 4`)
  and a command's duration argument (`\partial 8`) do not set it.
- `\relative` without a pitch starts from `f` below middle C.
- Inside a chord each pitch is relative to the one before it; after the chord the reference is the
  chord's **first** pitch.
- Simultaneous music is chained in written order, branch after branch, and the music after `>>`
  continues from the last branch.
- `\absolute`, `\fixed` and a nested `\relative` are insulated: the outer reference after them is
  what it was before them. `\fixed` uses only its pitch's octave.
- A variable is relativised where it is used.
- `\transpose` inside `\relative` is read before the relative conversion; the analysis reports it as
  unmodelled rather than guess.
- Repeats are read as written: `volta` and `segno` bodies once, then each alternative; `unfold`,
  `percent` and `tremolo` advance time by their count.

`crates/lilyparse/tests/transform_oracle.rs` then checks the transformations themselves against
LilyPond: for the preserving ones, LilyPond's printout of the music before and after is identical;
a transposition reads as `\transpose` applied to the original; a respelling lands on the same keys.

## 3. Pitch and notation language

### `transpose` (`from`, `to`) and `transpose-interval` (`interval`)

**Region**: whole items of one sequence. **Moves** every note, chord pitch, positioned rest, `\key`
tonic, and the start pitch of any `\relative` wholly inside the region, by the interval from `from`
to `to` exactly as `\transpose from to` would: the notename moves by the diatonic step and the
alteration absorbs the rest (`c → es` makes `d` into `f`, never `eis`). Named intervals are a
direction, a quality (`P M m A d`) and a number up to 15: `M3`, `-m2`, `P8`.

**Writes** each moved pitch in the language active where it stands, keeping an existing spelling
that already names the new pitch; recomputes octave marks for every note of an affected `\relative`
scope, so notes after the selection keep their pitch.

**Claims** every pitch inside is transposed, everything else unchanged. **Refuses**: opaque
constructs in the region; a `q` after the region repeating a chord inside it; a pitch the language
cannot spell; a variable used in several `\relative` contexts that would need different octave
marks in each.

```lilypond
\relative c' { c4 «d e» f g }      % transpose-interval P5
\relative c' { c4 a' b f g }
```

### `to-absolute`

**Cursor** inside `\relative` or `\fixed`. Removes the command and its pitch and writes the
absolute octave marks every note needs. **Claims** identity. **Refuses** when the block uses a
variable holding music (its notes would be read differently without the wrapper).

### `to-relative` (`reference`, optional)

**Cursor** inside `{ … }`, or selected items (wrapped in braces). Inserts `\relative <reference>`
and reduces octave marks; without a reference, the first note's own pitch is used, so it needs no
marks. **Claims** identity. **Refuses**: music already inside `\relative` or `\fixed`; `\transpose`
inside the block; a variable holding music inside it.

### `change-language` (`language`)

**Document**. Rewrites every note name in the target language and sets every `\language`
directive to it, or adds one after `\version`. **Claims** identity. **Assumes**, when the file is
included by another, that the language it now sets also applies to what the including file reads
after the include. **Refuses**: chord-mode music; a word read in a language an included file
switched to; a pitch the target language cannot spell.

### `respell` (`policy`: `sharps`, `flats`, `simplest`)

**Region** as for `transpose`. `sharps` and `flats` choose a natural where one exists, otherwise
one accidental of that kind; `simplest` removes only double accidentals and accidentals on
naturals (`eis`, `fes`, `bis`, `ces`). Quarter tones are left alone. **Claims** every pitch
respelled exactly as the policy says, sounding the same.

## 4. Rhythm and durations

### `scale-durations` (`factor`)

**Region** of whole items. Multiplies every duration inside — written or inherited — by the
factor, keeping each duration's multiplier and preferring its dot count; a tuplet span duration
inside is scaled too. **Writes** a duration after the region where a later note would otherwise
inherit the new value. **Claims**: lengths inside multiplied, onsets inside scaled from the
region's start, onsets after it either unchanged (another voice) or moved by exactly the region's
change in length. **Refuses** a result that is not a note value LilyPond writes without a
multiplier (`c4 × 1/3`). **Assumes** time signatures, partial measures and tempo marks in the
selection are left as they are.

### `make-durations-explicit` and `remove-redundant-durations`

The first writes every inherited duration in the region. The second removes every written duration
equal to the previous event's in source order — except the first duration of each definition or
score, so that a definition does not come to depend on what precedes it in the file. Both
**claim** identity.

### `wrap-tuplet` (`ratio`, `form`) and `unwrap-tuplet`

`wrap-tuplet` puts `\tuplet n/d { … }` (or `\times n/d`) around items of a `{ … }` sequence;
`unwrap-tuplet` removes the tuplet at the cursor, and its braces when it stands in a sequence.
Both **claim** exactly scaled lengths (`d/n` for `\tuplet`, `n/d` for `\times`, and the inverse to
unwrap), with the onset rule of `scale-durations`.

### `split-dotted-notes` and `join-tied-notes`

`split-dotted-notes` rewrites each dotted note, chord, rest or skip as undotted parts: `c4.` becomes
`c4~ c8`, `r4..` becomes `r4 r8 r16`. `join-tied-notes` does the reverse for tied runs of one
pitch whose total is one dotted value. Both **claim** identity once tied parts are counted as one
sounding event. **Refuse**: a dotted note with articulations, slurs or dynamics (which part they
belong to is a musical decision); a multiplier.

## 5. Source structure

### `extract-variable` (`name`)

Moves the selected items into `name = { … }` placed immediately before the top-level item they
came from, and replaces them with `\name`. The name must be letters only and must not be a note name
in any language, a LilyPond command or an existing definition. **Writes** the durations the move
would otherwise change (the extracted music now follows different text). **Claims** identity.
**Assumes**, for music inside `\relative`, that `\name` means the same pitches only where
`\relative` surrounds it.

### `inline-variable` (`remove-definition`)

Replaces the `\name` at the cursor with the value of the definition it means there, and removes the
definition when asked and when this was its only use. **Refuses**: a value that is not one
self-contained expression; a value referring to itself; a reference inside it that would mean a
different definition at the use site; a value written in a different note-name language.

### `move-definition` (`include`)

Moves the top-level definition at the cursor into an included file. For a **new** file, the
definition's place is taken by `\include "path"` and the new file starts with the source's
`\version` — so everything is read in exactly the same order. For an **existing** file, it must
already be included before the definition; the definition is appended to it. **Refuses**: an
existing file not included before the definition; a file that already defines the name; a
language change between the include and the definition; a reference inside the definition to a
name defined between them.

### `wrap` (`scaffold`)

| Scaffold | Writes | Claim |
|---|---|---|
| `relative` (`reference`) | `\relative <ref> { … }` | as `to-relative` |
| `transpose` (`from`, `to`) | `\transpose from to { … }` | transposed pitches; refused inside `\relative` |
| `repeat` (`kind`, `count`) | `\repeat kind count { … }` | not claimed |
| `tag` (`name`) | `\tag #'name { … }` | identity |
| `voice` (`name`) | `\new Voice = "name" { … }` | identity; refused when a tie crosses the edge |
| `context` (`context`, `name`) | `\new Context = "name" { … }` | identity; refused when a tie crosses the edge |

A `voice` or `context` wrap **assumes** that settings made before the selection in the enclosing
voice do not carry into the new context.

## 6. Where they are offered

| Surface | What it offers |
|---|---|
| IDE dialog (`Transform:` palette commands, editor context menu *Transform…*) | Every transformation, with live parameter validation, automatic preview, the exact diff, the verification state, the LilyPond release it was read with, an optional syntax check (`transform/check`) and one-press apply (§7.4). Open files are edited as one undo step each. |
| Code actions (`lilyls`) | The parameterless ones where they apply: *Convert to absolute pitches*, *Convert to `\relative`*, *Extract variable*, *Inline variable*, *Make durations explicit*, *Remove redundant durations*, *Join tied notes*, *Split dotted notes*, *Remove tuplet*. A plan re-analysis could not confirm is offered disabled with the reason. |
| CLI | `lilyforge transform <operation>` — a dry run printing the diff and verification; `--write` applies. See [CLI.md](CLI.md) §4.19. |
| Bridge | `transform/catalog`, `/plan`, `/check`, `/write`, `/rollback`, `/finalize`. See [BRIDGE-PROTOCOL.md](BRIDGE-PROTOCOL.md). |

## 7. Unit, release, check and apply

The same rules hold on every surface — the CLI, the bridge (and so the IDE) and the language
server — because each calls the same functions in `lilyparse::transform::unit`.

### 7.1 Which files, and which LilyPond release

1. **The compilation unit.** A transformation of a file is planned in the unit of the first
   candidate entry point whose includes reach that file (`collect_unit`); when none does, the file
   is its own unit. The candidates are, in order: the entry named explicitly (`--entry`, the
   request's `entry`), then the project's entry points. The bridge uses the open project. The CLI
   finds the project as the IDE would have it open — `--project`, else the nearest directory
   holding a `lilyforge.toml` at or above `--entry` or the file, else, for a folder without a
   manifest, the nearest of the file's directory and a few ancestors with a `.ly` score that
   includes the file (CLI.md §4.19 states the bounds). The language server uses the compilation
   root its navigation already computes. An `.ily` included by `main.ly` — even from `parts/` — is
   therefore read — durations inherited, note-name language, release — as part of `main.ly`.
2. **Includes** (`resolve_include_path`): beside the including file when a file is there, else
   beside the unit's entry (the directory LilyPond is run from), else beside the including file —
   where a new include is created. Unsaved editor buffers count as existing files.
3. **The release** (`select_database`), whose builtin database defines the note-name languages,
   contexts and commands the transformation reads with:
   1. the entry document's own `\version`, when it declares one;
   2. otherwise the active LilyPond installation's version (asked only in this case; the language
      server has no toolchain and skips this step);
   3. otherwise the newest release LilyForge embeds.

   A release is mapped to the embedded database through `BuiltinDb::for_version`; when that is not
   the exact release wanted, the answer says so (`exact: false`, with the release `requested`). The
   included file's own `\version`, if any, is not consulted: LilyPond reads the unit with the
   entry's. `transform/catalog` (given the file), `/plan`, `/check` and the CLI report the release
   they used, its source (`entry-directive`, `toolchain`, `newest-embedded`) and the entry.

### 7.2 What a plan depends on

A plan names two kinds of revision (a 64-bit FNV-1a fingerprint of a text):

- **`base-revision`**, per change: the text that change's edits apply to.
- **Unit revisions** (`unit_revisions`, `unit-revisions` on the wire), for the whole plan: every
  document of the compilation unit it was derived from — the edited ones and the ones only read —
  with the revision of the exact text read (an editor's unsaved buffer included), followed by every
  path an `\include` of the unit named, or would name were a file there (a closer candidate that
  shadows the one resolved), that did not exist, with an empty revision.

A transformation's meaning depends on text it does not edit: the `\language` of an included file,
the `\relative` reference and the duration a note inherits from before the selection, a variable's
definition, the include order. A plan whose edited file is unchanged can therefore still be wrong
if any unit document changed, or an absent include appeared. **Applying** a plan requires every
unit revision to hold — refused otherwise as `stale-base` with code
`transform.refused.stale-dependency` naming the document, before any file is written or any editor
buffer edited. A previewed diff is a contract: it is never re-planned during apply; the user
previews again. A file outside the unit changes nothing. (`transform/check`, below, has its own
staleness test — whether re-planning reproduces the previewed changes — and does not replace this.)

### 7.3 `transform/check`

The syntax check is the plan request sent again, with the base revision of every document the
preview showed. The bridge re-plans from the same sources — open buffers as overlays, every other
file as it is on disk — and if the documents or their bases differ from the preview's, answers
`stale` rather than describe a different edit. Otherwise it parses each document's **actual base
text** and its planned text with the unit's release and reports the errors present after that were
not present before: an open buffer, dirty or clean, is compared with its buffer; an unopened file
with its content on disk; a created file with the empty text. An error already in an unopened file
is therefore not reported as introduced. The frontend never reads a project file for this. A check
is about syntax only and is never evidence of equivalence (§1).

### 7.4 Applying a plan: what is atomic and what is not

A plan's changes to files are written as one **file set** (`lilycore::fileset::commit_file_set`,
used by the CLI's `--write` and the bridge's `transform/write`), guarded by the plan's other unit
documents (§7.2) that are not open in an editor:

1. **Verify.** An existing file to change must still have its base revision; a file the plan
   creates must still be absent; every guard must still have its unit revision (or, if empty, still
   be absent); no path may appear twice. Any mismatch refuses the whole set (`stale-base` or
   `stale-dependency`; CLI exit `10`) before anything is touched.
2. **Stage.** Missing directories are created, and each new content is written and flushed to a
   temporary sibling of its target (prefix `lilyproject::ATOMIC_WRITE_TMP_PREFIX`, which the
   project watcher ignores), with the original file's permissions. A failure removes every
   temporary and every directory created; nothing else was changed.
3. **Verify again, immediately before committing.** Staging takes time, so every target and guard
   is verified a second time once all are staged. A mismatch — another writer raced this one —
   removes every temporary and every directory created for staging and refuses the set, reporting
   that the file changed while being written; nothing was changed.
4. **Commit.** Each temporary is renamed over its target — for a created file, with a rename that
   fails rather than overwrite a file that appeared meanwhile. If a rename fails, every file
   already replaced is restored from its original content (as read by step 3), every created file
   and directory is removed, and the failure says whether that rollback was complete, naming any
   file it could not restore (a file changed again by someone else after the write is never
   overwritten by the rollback).
5. The containing directories are synced.

**Guaranteed:** a refused set changes nothing, whether refused at step 1 or step 3; a failure
while staging changes nothing; a failure while committing is rolled back, and a rollback that
cannot complete is reported with the paths. Every individual file is, at every moment, either its
old or its new content — never a partial write.

**Not guaranteed**, because portable filesystems offer no multi-file transaction and no
compare-and-swap rename:

- **A stop during step 4.** If the process or the machine stops between renames, the files
  committed so far stay new and the rest stay old; the set is not journalled, so there is no
  recovery on the next start.
- **A concurrent writer after step 3.** Another process may still change an existing target
  between the final verification and that target's own rename (for a later target, while the
  earlier ones are renamed); its change is then replaced. A guard changed in that window is not
  noticed. The window is the duration of the renames, no longer the duration of staging. A file
  planned as new is the exception: its no-clobber rename fails, and the set is rolled back.

Renames are atomic only within a filesystem, which a temporary sibling always is.

**In the IDE**, a plan also edits files open in the editor, whose change is a Monaco model edit
the user then saves like any other, and some unit documents may be open buffers. `applyPlan` orders
the steps so that the whole plan is applied or none of it, short of the limits above:

1. every open model among the plan's changed documents and unit documents must hold the text the
   plan read, or nothing happens (`stale`, or `stale-dependency` for a document only read);
2. the files the editor does not hold go to `transform/write` as one file set, with every unit
   document that is not open as a guard — the call is made even with no file to write when a
   closed document must be verified; a refusal or failure edits no model and is shown with whether
   every file was restored;
3. because the write was awaited, the open models are checked again — including a document opened
   meanwhile, and one closed meanwhile, which the bridge did not verify; if one moved on, the
   written set is undone with `transform/rollback` (which restores only files still holding what
   was written) and nothing is edited;
4. otherwise every model is edited synchronously — each between two undo stops, one undo per file —
   and `transform/finalize` releases the set. An unreleased set expires after ten minutes.

A closed unit document changed on disk after step 2's final verification and before step 4 is not
noticed, as for any guard (above).

The CLI has no open buffers: `--write` is exactly the file set, guarded by every unit document it
does not change.

## 8. Performance

A plan — analysis, edits, re-analysis and verification — over a 1,200-bar part of 4,800 notes in
`\relative`, used by a score, with four bars selected: 22–27 ms in a release build for a
transposition, a rescaling and an extraction, against a 150 ms budget. Asserted by
`transform::tests::a_plan_over_a_long_part_is_inside_the_prompts_budget`.

Applying a plan in the editor is one undoable edit per model. A transposition of every note of that
part — 4,800 edits, both revision checks included — applies to a real Monaco model in about 11 ms
under Vitest, against a 100 ms budget, and one undo restores the part
(`apps/lilyforge/src/transform/applyPlan.budget.test.ts`, macOS development machine, 2026-09-16).

## 9. Limits, stated

- Lyric, chord, drum and figure mode music is never rewritten.
- Scheme-generated music, music functions whose arguments the parser does not attach, and
  `\transpose` inside `\relative` are opaque: inside a region they are refused, elsewhere they make
  verification inconclusive.
- A duration written apart from its note (`c 4`) and a pitchless duration are opaque.
- `\afterGrace` with an explicit fraction, or with `afterGraceFraction` redefined, is opaque.
- Includes are resolved beside the including file, then beside the unit's entry (§7.1); LilyPond's
  `-I` include directories and `\include` paths built by Scheme are not followed.
- A unit is found through the project's entry points; a file included only by a file that is not
  an entry point is planned in its own unit, with its own `\version` if it declares one.
- Applying a plan is not crash-atomic across files, and a concurrent writer can still slip between
  the final verification and a rename (§7.4).
- A language-server code action carries no unit revisions: the editor applies it at once, and
  nothing re-verifies the unit in between.
