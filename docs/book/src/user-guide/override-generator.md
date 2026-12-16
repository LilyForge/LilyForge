# Override Generator

Turning "I want this slur a bit higher" into correct, minimally-scoped LilyPond — shown as a diff
before anything is written, and verified by recompiling afterwards.

## Starting from a property

Open the [Property Viewer](property-provenance.md) for the grob you want to change, and use
**Override property**. You supply three things:

- **Value type** and **Value** — boolean, number, string or symbol.
- **Scope** — how far the change should reach.

**You choose the scope; LilyForge never infers it.** A click identifies one object, and one object
tells nobody whether you meant *this* note head, *this* moment, the rest of *this* context, or the
context definition for the whole score. Guessing there produces the class of edit that works on the
example and quietly damages the rest of the piece.

| Scope | Reaches |
|---|---|
| **Single object** | The one clicked music event |
| **Single moment** | Everything of that type at that musical moment |
| **Context (remainder)** | That context, from this point to the end |
| **Context definition** | The context's definition — the whole score |

A fifth scope, a bounded **range**, exists in the engine but has no start/end moment picker in the
interface yet; it is reachable from the command line as `lilyforge grob override --intent range`
once that surface grows the range flags. This is stated here rather than quietly omitted.

## The proposal

The backend picks the **smallest mechanism that achieves the requested scope** — a `\tweak` where a
`\tweak` suffices, an `\override` where it does not — and returns:

- the **form** it chose and a **rationale** naming why the alternatives were wider;
- a **unified diff**, displayed exactly as generated.

The diff is the artifact, not a preview rendered from parts. When you confirm, the edit that is
applied is the one the backend produced — it is never re-derived from the displayed text. The
insertion lands in the editor as **one** undo step: one `Ctrl/Cmd+Z` takes the file back.

## Verification

**Verify** does not merely check that the score still compiles. It runs real instrumented rebuilds
of the edited source and of the original, and compares them, so it can answer two separate
questions: did the target property actually reach the value you asked for, and was anything else
disturbed?

| Result | Meaning |
|---|---|
| **Verified** | The target reached its desired value, and protected objects were unchanged |
| **Verification failed** | The target did not reach it, or a protected grob changed |
| **Inconclusive** | The evidence does not settle it either way |
| **Could not run** | No toolchain, project or entry point to verify against |
| **Not verified yet** | You have not asked |

This costs three real LilyPond builds instead of one, and takes correspondingly longer. That is the
price of a real answer, and it is disclosed rather than hidden behind a spinner.

**A failed or inconclusive verification never applies the edit silently.** You can still apply it —
the action is labelled **Apply anyway (unverified)**, deliberately distinct from the ordinary
confirm path, because "the tool told me it worked" and "I chose to override the tool" should not
look the same afterwards.

## From the command line

Everything above has a headless equivalent — `lilyforge grob override … --verify`, with `--json` if
you want to script it. See [The command line](command-line.md).
