# Property Provenance

For any property of any grob: which default, `\override`, `\tweak`, `\set` or callback produced the
value you are actually looking at — and where in your source it lives.

This is the question LilyForge exists to answer. In a score with six overrides of `Slur.thickness`
spread across three included files, LilyPond tells you what it drew; it does not tell you which of
the six won, or why the other five did not.

## Where it lives

The **Property Viewer**, inside the Grob Inspector, for whichever grob is selected. It has two ways
in, and the second one matters more than it looks:

- **The snapshot table** lists a grob's properties with their classification — **Default**,
  **Modified** or **Computed** (a callback decides the value at layout time). Expanding a property
  shows its provenance chain.
- **Trace a property by name** takes a dot-separated property name — `color`,
  `bound-details.left.text` — and builds the chain for it directly.

**Today, the second is the one you will use.** The probe generation currently shipped collects no
full property snapshot for any grob — reading every property at layout time perturbs the layout,
which the [invariant](grob-inspector.md#rebuild-with-inspection-first) forbids — so the table is
empty and says so, in exactly those terms. Provenance itself is unaffected: it is answered from the
manifest and your parsed source, so naming the property works even with an empty snapshot.

## Reading a provenance chain

A chain is an ordered list of every contribution that could have set the value, each with:

- **Origin** — a default, an `\override`, a `\tweak`, a `\set`, or a callback.
- **Value** — what it would have set.
- **Disposition** — what actually happened to it.
- **Evidence** — what the conclusion rests on, expandable, with **Jump to source** where the
  contribution has a real position in your files.

The **Winner** is marked. The dispositions are the interesting part, because they are the
explanation:

| Disposition | What it means |
|---|---|
| **Applied** | This one produced the final value |
| **Superseded** | A later contribution overrode it |
| **Reverted** | A `\revert` removed it |
| **Expired** | A `\once` override that had already been consumed |
| **Wrong context** | Issued in a context that does not reach this grob |
| **Out of scope** | Its scope never covered this grob's moment |
| **Different target** | It targets a different grob type or property |
| **Observed, not causal** | Seen in the trace, but not what set this value |
| **Unresolved** | The collected evidence does not settle it |

**Wrong context** and **Out of scope** are worth knowing by sight: an override that is textually
present, obviously about the right property, and simply never applied is the single most common
source of "why is LilyPond ignoring me". The chain shows the context it was actually issued in
alongside what would have reached this grob. An override in a variable is judged by where that
variable was engraved: if the notes after it landed in another staff, it is **Wrong context** for
a note in this one, even though both staves have a voice of the same kind.

## When the answer is not known

If no candidate is uniquely supported by the evidence, the panel says so — *no candidate is
uniquely supported; this value's cause is unresolved* — and still shows every candidate it found,
with its partial evidence. It does not pick the most plausible one and present it as the answer.
That restraint is a deliberate property of the design, not a gap in it: a confident, wrong
explanation is more expensive than no explanation.

## Trace evidence, on demand

Some questions can only be settled by watching the engraver work. **Get trace evidence** recompiles
the score with trace collection narrowed to this grob type and this one property, then rebuilds the
chain with the real runtime events in it. It is a real recompile, and the panel says so while it
runs.

## From an answer to a change

Every provenance chain leads naturally to the next step: changing the value. That is the
[Override Generator](override-generator.md), which starts from the property you were just looking
at.
