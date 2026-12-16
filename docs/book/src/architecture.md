# Architecture

The architecture is defined in
[`docs/ARCHITECTURE.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/ARCHITECTURE.md), and
that document is the authority: four layers, eleven crates, three applications, the dependency rules,
the architectural contracts, the concurrency doctrine and the threat model.

It is not reproduced here. Two copies of an architecture disagree within a month, and the copy in
the manual is always the one that is wrong. What this page does instead is tell you which document
answers which question.

## The founding documents

| Document | Answers |
|---|---|
| [`VISION.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/VISION.md) | What this is for, and for whom |
| [`ARCHITECTURE.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/ARCHITECTURE.md) | The components and the rules between them |
| [`GLOSSARY.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/GLOSSARY.md) | The LilyPond vocabulary, written for engineers who have never seen a grob |
| [`CONVENTIONS.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/CONVENTIONS.md) | The rules the code follows, and which mechanism enforces each |
| [`NON-GOALS.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/NON-GOALS.md) | What this project deliberately will not do, and what would change that |
| [`ROADMAP.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/ROADMAP.md) | Where the project stands, and what remains |
| [`adr/`](https://github.com/LilyForge/LilyForge/tree/main/docs/adr) | The architectural decisions, with their alternatives and accepted costs |

## The subsystem references

Each of these is the normative record for one subsystem — the place where a measurement, a limit or
a wire format is recorded once, and where every other document points.

| Document | Subsystem |
|---|---|
| [`TOOLCHAIN.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/TOOLCHAIN.md) | Finding, identifying and probing a LilyPond installation |
| [`PROJECTS.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/PROJECTS.md) | The project model: manifest, index, include graph, entry points |
| [`BUILDS.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/BUILDS.md) | Profiles, the cache, the scheduler, artifacts |
| [`SECURITY-BUILD.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/SECURITY-BUILD.md) | The trust policy for compiling untrusted scores |
| [`LILYPOND-GRAMMAR.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/LILYPOND-GRAMMAR.md) | The evidence-cited grammar `lilyparse` implements |
| [`DIAGNOSTICS.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/DIAGNOSTICS.md) | Diagnostic codes and their contracts |
| [`FORMATTING.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/FORMATTING.md) | The canonical formatter and its deliberate scope limit |
| [`CONFORMANCE.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/CONFORMANCE.md) | Measured differential conformance against a real LilyPond |
| [`POSITION-ENCODING.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/POSITION-ENCODING.md) | UTF-8/UTF-16 position encoding across every boundary |
| [`LSP-EXTENSIONS.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/LSP-EXTENSIONS.md) | The `lilyforge/*` namespace and its degradation contract |
| [`EDITORS.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/EDITORS.md) | Reference editor configurations, and how each was tested |
| [`BRIDGE-PROTOCOL.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/BRIDGE-PROTOCOL.md) | The versioned Rust↔TypeScript wire protocol |
| [`GROBLENS-PROBE.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/GROBLENS-PROBE.md) | The Scheme probe: what it reads, what it cannot, and every bisection behind that |
| [`GROBTRACE.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/GROBTRACE.md) | The trace format and the empirical hook matrix by LilyPond version |
| [`EXPLANATIONS.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/EXPLANATIONS.md) | The explanation rule catalogue, with each rule's evidence requirement |
| [`SCHEME-DEBUGGER.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/SCHEME-DEBUGGER.md) | What actually isolates an evaluated Scheme expression, and what does not |
| [`CLI.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/CLI.md) | Every command, flag, JSON shape and exit code |
| [`UX-UI.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/UX-UI.md) | The design system, the evidence vocabulary, the workbench information architecture |
| [`ACCESSIBILITY.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/ACCESSIBILITY.md) | What was tested, with what, and what was not |
| [`DEPENDENCIES.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/DEPENDENCIES.md) | Every third-party dependency, and why it is there |
| [`LICENSING.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/LICENSING.md) | The licensing split, and the rules for anything not originally written here |

## The shape, in one paragraph

Four layers, depended on downward only: **foundations** (`lilycore`, `lilytool`, `lilyfixtures`),
**domain** (`lilyproject`, `lilybuild`, `lilyplay`, `lilyparse`), **services** (`lilyls`, `groblens`,
`grobtrace`) and the **boundary** (`lilybridge`), with the three applications as leaves. The rule is
machine-checked by `cargo xtask check-layers` against `layers.toml` — see
[Workspace layout](developer-guide/workspace-layout.md) — because a layering rule that lives only
in prose is a layering rule that gets broken.
