# Vision

> **Purpose**: state why LilyForge exists, what it believes, and what would count as success.
> **Audience**: contributors, prospective users, and anyone deciding whether to build on it.

## 1. Problem statement

GNU LilyPond produces some of the finest music engraving available, and it is famously difficult
to control. The difficulty is not the syntax. It is that the engraving process is **opaque**.

LilyPond turns source text into a printed page through a long pipeline: parsing, interpretation
into a music expression, iteration, engraving into [grobs](GLOSSARY.md#grob), layout, spacing,
line and page breaking, and stencil rendering. Almost none of that pipeline is observable from
outside the program. The user sees the input and the output, and must infer everything in between.

So an ordinary working session produces questions that have no practical way to be answered:

- *Why is this slur 0.4 staff spaces higher than I expected?*
- *I wrote `\override NoteHead.color = #red` and nothing happened. Why not?*
- *Which of my six overrides is the one that actually set this value?*
- *These two objects look like they collide, but LilyPond issued no warning. Do they?*
- *Why did adding one note in bar 12 move a page break on page 40?*
- *What object is this, exactly? What is it attached to? What decides where it sits?*

Today the answers come from the mailing list, from years of accumulated intuition, and from
guess-and-recompile. A user changes something, waits, looks, and changes something else. For a
short piece this is tolerable. For a 200-page orchestral score it is the dominant cost of the
work.

Existing tooling addresses the *editing* of LilyPond source, and does so well. Nothing addresses
the *engraving process itself*. That is the gap.

## 2. Vision

**LilyForge is an ecosystem of libraries, services and applications for LilyPond — not an IDE that
happens to have some libraries inside it.**

The order matters. Reusable libraries come first; applications come second and are built on the
same public interfaces anyone else can use. Eleven Rust crates own the domain. Three applications
consume them: a desktop IDE, a standalone language server for third-party editors, and a headless
CLI.

The thesis is that the hard, valuable, reusable asset is the **infrastructure**: a real parser for
the LilyPond language, a real build pipeline, a real model of grobs and geometry, and a real
provenance engine. Given those, a good IDE is comparatively straightforward — and so is a
plug-in for someone else's editor, a batch score-linting tool in CI, or something nobody has
thought of yet.

The distinctive capability this infrastructure is built to deliver is **making the engraving
process observable, explicable and controllable**: selecting an object in the rendered score and
being told what it is; seeing extents, reference points and skylines; tracing any property value
back to the exact `\override` that produced it, with its file and line; detecting real collisions
rather than warning about possible ones; and turning a desired visual change into minimal,
correctly scoped LilyPond code.

These capabilities are implemented in the libraries, the desktop IDE, the language server and the
CLI. The current release status and remaining qualification work are recorded in the root
[README](../README.md) and [roadmap](ROADMAP.md). The principles below govern their continued
development.

## 3. Principles

Six principles. Each has a justification and a consequence that can be checked.

### 3.1 Radical modularity

*Every component is independently developable, testable, documentable, publishable and usable by
third-party software.*

**Why.** A monolith with a GUI on top can only ever be used the way its authors imagined.
LilyPond's community is small and its needs are varied; the way to serve it is to make the parts
reusable, so that the one tool nobody at LilyForge would ever build can still be built by someone
else in an afternoon.

**Consequence.** A crate that cannot be used without the IDE running is a defect. Each crate has
its own charter, its own tests, its own documentation with a working example, and its own
changelog, and is published to crates.io on its own version number.

### 3.2 Logic lives in Rust

*The GUI coordinates; it never decides.*

**Why.** Logic in the frontend is untestable without the frontend, unusable from the CLI or a
third-party editor, and impossible to keep consistent between clients. It is also the failure mode
of every ambitious editor project: a year in, the important behaviour is in TypeScript and can
never come out.

**Consequence.** Every feature is exercisable headlessly through `apps/lilyforge-cli`. If a
capability exists in the IDE but has no CLI subcommand, logic has leaked into the GUI. This is why
`groblens` hands the frontend pre-computed [overlay
primitives](GLOSSARY.md#overlay-primitive-lilyforge-term) rather than grob geometry to draw with.

### 3.3 Observability over guesswork

*The engraving process must be inspectable, and every claim the software makes about a score must
be traceable to measured data.*

**Why.** This is the project's reason to exist. It is also the discipline that keeps it honest: a
tool that explains typography is worse than useless if its explanations are plausible inventions,
because the user has no way to tell the difference and will act on them.

**Consequence.** The explanation engine in `grobtrace` states no cause that is not supported by
collected data. When the data is insufficient, the software says so. "I cannot determine this" is
an acceptable answer; a confident guess is not.

### 3.4 Never simulate

*No placeholder behaviour, no fabricated data, no mocked feature presented as working.*

**Why.** A stub that returns a plausible value is worse than a missing function, because it
survives review, ships, and is trusted. The cost is paid later by someone who cannot understand
why the numbers are wrong.

**Consequence.** `todo!()`, `unimplemented!()`, stub functions returning invented values and mocks
presented as implementations are prohibited by [CONVENTIONS.md](CONVENTIONS.md). Tests that need a
real LilyPond installation and do not find one are **skipped with a clear message**, never
silently passed.

### 3.5 Incrementality is a requirement, not an optimisation

*The analysis layer must survive real-time typing on large scores.*

**Why.** Responsiveness is not a feature that can be added afterwards; it is a property of the
data structures. A parser that reparses the file on every keystroke can be made faster, but it
cannot be made incremental without being rewritten. Choosing a lossless CST and a memoised query
engine at the start costs complexity now and buys a capability that is otherwise unreachable.

**Consequence.** [ADR-0001](adr/0001-lossless-cst.md) and
[ADR-0003](adr/0003-incremental-query-engine.md) are foundational rather than convenient. The
design target is a 200-page orchestral score, not a four-bar example.

### 3.6 Interoperability

*The language server, the CLI and the protocol must be usable without the IDE.*

**Why.** Most LilyPond users already have an editor they love. Requiring them to abandon it in
order to get better tooling is both presumptuous and a good way to reach nobody. Being
infrastructure means being useful to people who will never install our application.

**Consequence.** `apps/lilyls-server` is a first-class deliverable with reference configurations
for several editors. LilyForge's own protocol extensions are namespaced and optional: a generic
LSP client sees a conforming language server, never an error.

## 4. Target users

### The engraver

Produces publication-quality scores and fights the layout engine daily. Knows LilyPond well.
Spends real time on collisions, spacing and page turns, and has a folder of overrides accumulated
over years, most of which they can no longer justify.

**Needs**: to know why an object sits where it does; to find which override is responsible for a
value; to see real collisions rather than possible ones; to make a visual change without a
guess-and-recompile cycle.

### The library and template author

Writes reusable LilyPond code — house styles, orchestral templates, engraving packages — for other
people. Needs to understand grob behaviour precisely, because their code must work on input they
have never seen.

**Needs**: accurate grob and property information for the version they target; to see the effective
context hierarchy; to understand override scoping properly rather than by experiment; to check
that a change did not perturb output elsewhere.

### The tool builder

Wants to build software that understands LilyPond, and today has no option but to shell out to
`lilypond` and parse text, or write another partial parser.

**Needs**: a real parser as a library; a project and include model; a build driver with structured
diagnostics; a documented protocol. Wants to depend on `lilyparse` without acquiring a GUI, a
process manager or an opinion about editors.

## 5. Relationship with existing tools

**Frescobaldi is a good program, and LilyForge does not aim to replace it.**

Frescobaldi is the established LilyPond editor: mature, stable, genuinely useful, and the tool a
large part of the community reaches for. It offers a capable editor with LilyPond-aware
highlighting and completion, an integrated PDF preview with working point-and-click in both
directions, score wizards, a Snippet manager, MIDI playback, and a thoughtfully assembled set of
tools built up over many years of contact with real users. It solves the *editing* problem well.

Reimplementing that feature set would be a poor use of effort. It exists, it works, and doing it
again slightly differently helps nobody.

LilyForge addresses a different and harder problem: making the engraving process itself
observable. Grob inspection, geometry overlays, property provenance, collision analysis and
override generation are not features Frescobaldi lacks through oversight — they require a deep
model of LilyPond's internals and an instrumented build pipeline, which is a different kind of
project with a different cost.

The two are also different in shape. Frescobaldi is an application. LilyForge is infrastructure
with applications on top, and its language server is designed to be used from any editor. Nothing
in principle prevents another tool from consuming LilyForge crates or its LSP server, and we would
consider that a success rather than a competition.

## 6. Success criteria

LilyForge has succeeded when:

1. **A user can select any object in a rendered score and be told what it is, where it sits, what
   it is attached to, and why its properties have the values they have** — with every claim
   traceable to measured data and every override linked to its file and line.
2. **The guess-and-recompile loop is no longer the primary way to control layout.** A desired
   visual change produces minimal, correctly scoped LilyPond source, verified by recompilation.
3. **At least one significant tool exists that is built on LilyForge crates and is not written by
   us.** This is the real test of the infrastructure thesis; everything else can be achieved by a
   sufficiently large monolith.
4. **LilyPond users get better tooling in the editor they already use**, through
   `apps/lilyls-server`, without adopting our application.
5. **Analysis stays responsive while typing on a 200-page orchestral score**, against stated and
   measured budgets — not against an impression.
6. **A contributor can implement a feature in one crate without reading the others**, because the
   boundaries in [ARCHITECTURE.md](ARCHITECTURE.md) hold in practice and not only on paper.
7. **The software says "I do not know" when it does not know.** Measured by the absence of the
   opposite: no invented explanations, no fabricated values, no mocked features presented as real.

Criteria 1, 2 and 5 depend on a technical bet that has not yet been made good: that LilyPond can
be instrumented to expose grob data **without altering the layout it produces**. That bet is stated
plainly in [ADR-0006](adr/0006-scheme-probe.md), along with what happens if it fails.
