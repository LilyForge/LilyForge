# Collision and spacing debugger

Detecting and explaining real overlaps and spacing decisions, rather than warning that something
*might* be wrong. Four panels — **Collisions**, **Spacing**, **Scheme Console** and **Explanation**
— all working from one instrumented build, and all switched to at once by the **Debugging** layout
preset.

Each of them needs an instrumented build, and offers **Rebuild with Inspection** when there is not
one; see [Rebuild with inspection first](grob-inspector.md#rebuild-with-inspection-first) for what
that means and why it does not change your score.

## Collisions

Findings, grouped by severity and filterable by page, by axis, by severity and by proximity
threshold — the same filters `lilyforge grob collisions` takes. Each finding shows:

- its **participants**, by grob type, with a menu on the row to inspect either one (in the
  [Grob Inspector](grob-inspector.md)) or show it in the source;
- the **contact kind** — a real overlap, a touch, or a proximity finding below your threshold;
- the measured **penetration** or interval, and the finding's **classification**;
- **Responsible**, when the evidence supports assigning responsibility to one side;
- **Completeness** — named when it is short of complete: *Partial*, *Unsupported* or
  *Unavailable*.

Two honest notes about what you will actually see today. First, where nothing in the evidence
assigns blame, the panel says **Both participants (no evidence assigns responsibility)** rather
than picking the more likely-looking side; readability is not worth a fabricated cause. Second,
overlap is proved with **skyline** geometry, never a bounding-box approximation — and because grob
placement evidence from the current probe generation is not yet complete for every object, findings
are commonly reported as *Partial*, with the explanation engine correspondingly declining to name a
cause. When a future probe generation supplies the missing placement data, the same rules start
producing full causal claims with no change to how you use the panel.

## Spacing and breaks

Two tables per system:

- **Horizontal spacing** — per column: actual, ideal and minimum distance, the constraints that
  were active, and a compression classification.
- **Break candidates** — each candidate's kind, permission, penalty, and whether it was the break
  actually selected.

Anything the build did not report is shown as **not observed**, never as a zero.

### Before / after comparison

"Why did that line break move?" cannot be answered from one build, so LilyForge does not pretend
to: **Compare with build id** diffs two builds geometrically and reports what was added, removed
and moved, and whether the change passes the comparison policy. This is the same engine behind
`lilyforge grob diff`, whose exit code (`5`) makes it usable as a regression gate in a script.

## The Scheme console

An expression input, evaluated against a real LilyPond — `(+ 1 2)`, or something that reaches into
the score's own state — with the result rendered by its actual type: booleans, integers, exact
rationals, floats, strings, symbols, lists, improper lists, grobs, contexts, opaque values, and
truncated ones marked as truncated. Nothing recursive is printed unbounded.

**Evaluation happens in a dedicated LilyPond process, never in your own build.** Under the
expression field the panel shows a **platform isolation matrix**, open until you fold it: each mechanism, what it is enforced on,
and — the column that matters — whether it is a **real boundary** on the platform you are running
on, with the caveat spelled out where it is not. LilyForge does not call this "sandboxed" and leave
you to assume the rest.

What actually stands between an expression and your machine:

| Mechanism | What it is |
|---|---|
| A separate process | The real boundary: a crash or a hang takes the process, not the IDE |
| The trust policy | An untrusted project must be confirmed before anything is evaluated |
| Working-directory confinement | Where the evaluating process runs |
| A wall-clock timeout | Mandatory, ten seconds by default, with a visible **Cancel** |
| A memory ceiling | Aspirational, not enforced — stated as such |

[`docs/SCHEME-DEBUGGER.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/SCHEME-DEBUGGER.md) is
the full security framing. Read it before evaluating expressions from a score someone sent you.

### Callback breakpoints

A filter over callback events — by grob type, by property, by context prefix, with a hit count —
returning the matching events with their arguments, return values and backtrace where those are
observable.

**This is a filter over a trace collected by a dedicated debug rebuild, not a live pause inside
your own build.** The panel says so, in those words, every time. Nothing here steps a running
compile, and presenting it as if it did would be the kind of convenient fiction this project
refuses.

## Explanations

The Explanation panel renders what the analysis actually concluded, as a typed graph rather than
generated prose:

- **Claims**, each as a sentence, followed by a **Rule** link to the rule catalogue (its rule id
  is the link's tooltip) and, where there is any, its count of supporting evidence;
- **Remedies**, each with a risk level — when the evidence supports proposing one at all.

Where the data does not support a conclusion, the panel says so and stops. There is no fallback
into a plausible-sounding paragraph; the rule catalogue in
[`docs/EXPLANATIONS.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/EXPLANATIONS.md) records
exactly which rule fires on which evidence, which is what makes that promise checkable.

**Copy report** produces a plain-text rendering of an explanation or a whole session, generated
from the same typed model the panel displays — ready to paste into a bug report, a forum question
or a lesson.
