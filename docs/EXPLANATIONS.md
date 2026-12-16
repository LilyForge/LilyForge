# `grobtrace::explain` — the rule catalogue

> **Purpose**: the normative list of every rule the explanation engine can fire, what triggers it,
> what it claims, what evidence it requires, and what remedy (if any) it produces. This is the
> document `docs/ARCHITECTURE.md` §3.9's hard rule points to when a reviewer asks "where is this
> claim coming from?"
> **Audience**: anyone adding, reviewing, or auditing a rule in `crates/grobtrace/src/explain/rules.rs`.
> **The standing rule**: a rule id is never renumbered or reused once shipped, and every new rule
> is added to this table in the same change that adds it to `rules.rs`.

---

## 1. The hard rule this catalogue exists to keep honest

`docs/ARCHITECTURE.md` §3.9: **the explanation engine states no cause that is not supported by
collected data.** Mechanically:

- [`grobtrace::explain::Claim::new`](../crates/grobtrace/src/explain/claim.rs) takes the first
  [`EvidenceRef`](../crates/grobtrace/src/provenance/chain.rs) as a required positional argument —
  there is no route through the public API to a `Claim` with empty evidence.
- A **causal** claim (a predicate stating one thing caused, collides with, or is responsible for
  another) requires the underlying typed result to be [`AnalysisCompleteness::Complete`]
  (`crates/grobtrace/src/analysis.rs`). A result that is `Partial`/`Unsupported`/`Unavailable`
  produces an **unknown-cause** claim instead — same subject, same evidence, a different predicate
  (`"unresolved"`), and critically, **no remedy**.
- A **non-causal observation** (two facts that co-occur, with no claim that one caused the other)
  uses a distinct predicate (`"observed-alongside"`) so a reader — human or machine — can never
  mistake correlation for the causation this catalogue otherwise guarantees.

[`AnalysisCompleteness::Complete`]: ../crates/grobtrace/src/analysis.rs

---

## 2. Rule catalogue

| Rule id | Trigger | Claim | Evidence | Remedy | False-positive control | Tests |
|---|---|---|---|---|---|---|
| `collision.penetration` | A [`Collision`](../crates/grobtrace/src/collision/mod.rs) with `contact == Collision` and `completeness.is_complete()` | `Pair(A, B) collides-with Number(penetration)` | Every contributing piece's `Geometry{grob, field: "extent"}`/`"absolute-position"` | Conditional on [`CollisionKind`](../crates/grobtrace/src/collision/classify.rs) — see §3 | Skyline penetration, never a bounding-box test (`crate::collision::skyline`'s own module documentation); a proximity finding (`contact != Collision`) never reaches this rule at all | `explain::rules::tests::a_complete_collision_produces_a_causal_claim_and_a_remedy`, `…a_proximity_finding_produces_no_claim_at_all` |
| `collision.insufficient-evidence` | A `Collision` with `contact == Collision` and `!completeness.is_complete()` (today: always, against a real manifest — see §4) | `Pair(A, B) unresolved Tag(completeness)` | The same geometry evidence as `collision.penetration` — real, just insufficient to trust | **None.** Never emits a remedy for a finding it cannot vouch for. | Fires exactly when `collision.penetration` would not | `explain::rules::tests::an_incomplete_collision_produces_no_remedy` |
| `collision.responsible-property` | A collision where exactly one participant's caller-supplied [`ProvenanceChain`](../crates/grobtrace/src/provenance/chain.rs) has a winning `Override`/`Once`/`Tweak` contribution on a padding-shaped property (`padding`/`offset`/`spacing` substring in the property path) | `Grob(X) responsible-for Text(property.path)` | The winning contribution's own `EvidenceRef`s (a real `ProvenanceChain`, never invented here) | None emitted by this rule — `collision.penetration`'s own remedy already covers the pair | Requires **exactly one** side to have a qualifying chain; both-or-neither produces no claim, matching the rule that both participants are reported without assigning blame | `explain::tests` composition (`a_real_collision_produces_a_claim_a_remedy_and_a_doc_link`) exercises the no-chains-supplied path; `rules.rs` unit tests cover `winner_is_padding_override` indirectly through `collision_rules` |
| `diff.reflow-observed-alongside` | A [`GeometryDiff`](../crates/grobtrace/src/diff/mod.rs) page with both `break_changes > 0` and `moved > 0` | `Build observed-alongside Text("page P: N grob(s) moved, M break change(s)")` | `Geometry{grob, field: "break"}` for the triggering `BreakChanged` entry | **None — this is a non-causal observation predicate on purpose.** This rule never claims the break *caused* any specific grob's movement; per-grob causal tracing is not implemented (see `docs/GROBTRACE.md`) | The predicate itself (`observed-alongside`, not `caused-by`) is the control: a descriptive, non-causal observation uses a separate observation predicate rather than fake causal evidence | Exercised via `diff::tests::a_broken_spanner_is_aggregated_as_reflow` feeding `explain::rules::diff_rules` |
| `diff.contradiction` | A [`GeometricChangeKind::UnmatchedAmbiguous`](../crates/grobtrace/src/diff/geometry.rs) entry — no tier could uniquely pair a grob | `Grob(X) unresolved Text("N equally-plausible candidate(s)")` | `Geometry{grob, field: "match-candidates"}` | **None.** An ambiguous match is definitionally not evidence for any specific claim. | `crate::diff::matching` never guesses an ambiguous pairing in the first place (`GrobMatch::Ambiguous`, retained rather than silently dropped); this rule only restates that fact as a claim | `diff::matching::tests::two_equally_plausible_structural_candidates_stay_unmatched` (the underlying guarantee); the claim itself is a direct restatement |

---

## 3. `collision.penetration`'s remedy table

`remedy_for_kind` (`crates/grobtrace/src/explain/rules.rs`) maps [`CollisionKind`] to a remedy,
data-driven rather than a chain of conditionals:

| `CollisionKind` | Action | Risk | Condition |
|---|---|---|---|
| `NoteStem`, `NoteAccidental` | Adjust `padding` | Low | Applies when the two participants share a common parent and only their own padding needs to change |
| `ArticulationCurve` | Request an Override Generator proposal on `padding` | Low | Applies to a single curve/mark pair; verify the proposal before applying |
| `TextStaff`, `DynamicObject` | Adjust `outside-staff-padding` | Medium | Affects every object sharing this outside-staff priority slot, not only this pair |
| `LyricObject` | Adjust `padding` | Medium | Affects this lyric line's spacing against the object it collides with |
| `InterStaff` | Adjust `staff-staff-spacing` | High | Changes vertical spacing for the whole system, not only these two grobs |
| `Other { .. }` | Request an Override Generator proposal on `padding` | Medium | No specific rule matched this grob-type pair; inspect before applying |

Every remedy in this table **never emits source code directly** — an
`AdjustProperty`/`RequestOverrideProposal` action names what to change; only
[`grobtrace::override_gen::propose`](../crates/grobtrace/src/override_gen/edit.rs), on explicit
request, produces an actual edit.

[`CollisionKind`]: ../crates/grobtrace/src/collision/classify.rs

---

## 4. Documentation links

[`grobtrace::explain::render::doc_link_for`](../crates/grobtrace/src/explain/render.rs) resolves a
topic (`"collision"`, `"padding"`, `"break-permission"`, `"spacing"`) against a committed table,
keyed by the installed LilyPond's `major.minor` line — `2.24` and `2.26`, the supported releases. An
unsupported line or an unknown topic resolves to `None`, never a guessed URL. This is a static,
reviewed mapping; runtime analysis never scrapes `lilypond.org`.

---

## 5. Why every fired collision rule today is still `collision.insufficient-evidence`, not `collision.penetration` — and why that is no longer about extent

Run against a manifest from the currently committed probe generation, `collision.penetration` still
never fires — but the reason has narrowed. Extent is real today for many grob types (`NoteHead`,
`LyricText`, `Stem`'s own `X-extent` — `docs/GROBLENS-PROBE.md` §4.1, a non-forcing
`ly:grob-property-data` read measured byte-identical across the full fixture corpus). **Absolute
position remains a placeholder for every grob** (§4.2), so `crate::collision::collisions` composes
a real extent shape against a shared, uninformative offset for every finding — real relative size,
not yet a trustworthy absolute placement — and unconditionally reports an `"absolute-position"` gap
on every finding it produces (`crates/grobtrace/src/collision/mod.rs`'s own `evidence_and_gaps`),
regardless of how real the extent behind it is. `explain::rules::collision_rules` still therefore
takes the `collision.insufficient-evidence` path for every finding, correctly refusing to name a
cause it cannot fully support while position is unverified. `crates/grobtrace/tests/collision.rs`'s
own real-LilyPond-gated tests assert both halves of this today: at least one grob resolves a real,
non-placeholder extent, and every resulting finding is still honestly incomplete. The moment a
future probe generation supplies real offsets too (`docs/GROBLENS-PROBE.md` §4.2's own recorded
follow-up), `collision.penetration` starts firing for real, fully-positioned collisions, with no
code change to this rule.

[`AnalysisCompleteness::Partial`]: ../crates/grobtrace/src/analysis.rs

---

## 6. Related documents

- [ARCHITECTURE.md](ARCHITECTURE.md) §3.9 — the hard rule this catalogue serves.
- [GLOSSARY.md](GLOSSARY.md) — `skyline`, `paper column`, `non-musical column`, `override
  proposal`.
- [GROBTRACE.md](GROBTRACE.md) — the empirical basis for what evidence is actually collectible.
- [SCHEME-DEBUGGER.md](SCHEME-DEBUGGER.md) — the sibling security document for `grobtrace::scheme`.
