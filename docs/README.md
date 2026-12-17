# Documentation index

> **Purpose**: say what each document in this tree is for and which one is authoritative for what.
> **Audience**: anyone looking for the right document.

When two documents appear to disagree, the one listed as **authoritative** for that subject
wins, and the disagreement is a bug to be fixed.

## Product documentation

### Founding documents

| Document | Authoritative for |
|---|---|
| [VISION.md](VISION.md) | Why the project exists; its principles; success criteria |
| [NON-GOALS.md](NON-GOALS.md) | What LilyForge will not do, and when to revisit |
| [GLOSSARY.md](GLOSSARY.md) | **All terminology.** Every other document defers to it |
| [ARCHITECTURE.md](ARCHITECTURE.md) | Components, dependencies, contracts, threats |
| [CONVENTIONS.md](CONVENTIONS.md) | Code, docs, testing, logging and commit rules |
| [LICENSING.md](LICENSING.md) | The licensing analysis and its reasoning |
| [DEPENDENCIES.md](DEPENDENCIES.md) | Every third-party crate, the MSRV and lock-file decisions, build baselines |

### Reference

| Document | Authoritative for |
|---|---|
| [POSITION-ENCODING.md](POSITION-ENCODING.md) | The UTF-8 / UTF-16 / UTF-32 encodings, where each is used, the rule that a conversion always names one, and what LilyPond's own positions mean |
| [TOOLCHAIN.md](TOOLCHAIN.md) | How LilyForge finds LilyPond: precedence, platform locations, the two identification channels, the capability cache, and why yours is not detected |
| [CLI.md](CLI.md) | The `lilyforge` command line: global options, every command, the `--json` shapes, the exit codes |
| [PROJECTS.md](PROJECTS.md) | Projects, manifests, the file index, the include graph, entry-point inference, session state, templates, VCS status |
| [PROJECT-GENERATION.md](PROJECT-GENERATION.md) | The instrumentation specification, generated source and its review criteria, atomic creation, wizard and CLI |
| [SNIPPETS.md](SNIPPETS.md) | Versioned snippets, scope precedence, portable format, recovery and insertion |
| [THEMES.md](THEMES.md) | Installable colour themes: the portable file, its colour keys, installation and the setting |
| [BUILDS.md](BUILDS.md) | The build vocabulary, the process manager, the output parser, diagnostic provenance, the golden log corpus |
| [SECURITY-BUILD.md](SECURITY-BUILD.md) | Trust policy and sandboxing for executing untrusted Scheme |
| [SCHEME-DEBUGGER.md](SCHEME-DEBUGGER.md) | What protects a user who evaluates a Scheme expression against a build |
| [LILYPOND-GRAMMAR.md](LILYPOND-GRAMMAR.md) | The formal specification of LilyPond's lexical modes and grammar |
| [DIAGNOSTICS.md](DIAGNOSTICS.md) | `lilyparse`'s `LP0001…` diagnostic catalogue |
| [FORMATTING.md](FORMATTING.md) | The canonical formatter's style rules and configuration surface |
| [TRANSFORMATIONS.md](TRANSFORMATIONS.md) | The semantic contract of every source transformation |
| [CONFORMANCE.md](CONFORMANCE.md) | Measured agreement between `lilyparse` and real LilyPond (generated) |
| [GROBTRACE.md](GROBTRACE.md) | The trace format, the hook matrix and the evidence discipline behind provenance |
| [EXPLANATIONS.md](EXPLANATIONS.md) | Every rule the explanation engine can fire, and the evidence each requires |
| [MIDI-PLAYBACK.md](MIDI-PLAYBACK.md) | What proofreading playback plays, its backends, score following and licensing |
| [DOCUMENTATION-SERVICE.md](DOCUMENTATION-SERVICE.md) | How LilyPond's documentation is found, indexed and shown |
| [ACCESSIBILITY.md](ACCESSIBILITY.md) | What has, and has not, been verified about the IDE's accessibility |
| [DESKTOP-RECOVERY-DESIGN.md](DESKTOP-RECOVERY-DESIGN.md) | Recovery ownership, journal format and E2E provider decision |
| [DATA-RECOVERY.md](DATA-RECOVERY.md) | Recovery Centre and safe-mode user/developer guidance |
| [DESKTOP-SUPPORT.md](DESKTOP-SUPPORT.md) | The platform qualification matrix |
| [PRIVACY.md](PRIVACY.md) | Local data and recovery privacy |
| [COMPATIBILITY.md](COMPATIBILITY.md) | Which contracts are stable, what a version may change, upgrading, going back and deprecation |
| [KNOWN-ISSUES.md](KNOWN-ISSUES.md) | What is known not to work or not to have been checked |
| [SUPPORT.md](SUPPORT.md) | Where to ask and report, what to include, and how a report is handled |
| [INSTALLATION.md](INSTALLATION.md), [UPDATES.md](UPDATES.md), [UNINSTALL.md](UNINSTALL.md) | Installing, updating, going back and removing |
| [releases/](releases/) | The notes of each release |
| [LSP-EXTENSIONS.md](LSP-EXTENSIONS.md) | The namespaced `lilyforge/*` protocol extensions |
| [EDITORS.md](EDITORS.md) | Setting up `lilyls-server` in third-party editors |
| [BRIDGE-PROTOCOL.md](BRIDGE-PROTOCOL.md) | The versioned Rust↔TypeScript wire protocol |

The schemas [instrumentation-spec.schema.json](instrumentation-spec.schema.json) and
[snippet-format.schema.json](snippet-format.schema.json) describe file formats a user writes, and
are product documentation too.

### The manual

[`book/`](book/) is the mdBook user and developer manual, also served inside the application. It is
built from `book/src/`, and its rendered output is git-ignored.

### Decisions

| Document | Authoritative for |
|---|---|
| [adr/README.md](adr/README.md) | The ADR index, format, and the immutability rule |
| [adr/0001](adr/0001-lossless-cst.md) – [0015](adr/0015-gpl-applications.md) | Each decision |

An ADR is authoritative for its own decision. Where [ARCHITECTURE.md](ARCHITECTURE.md) summarises a
decision, the ADR carries the reasoning and the ARCHITECTURE entry is a pointer.

**ADRs are immutable once accepted.** To change a decision, write a new one; see
[adr/README.md](adr/README.md). An ADR is dated and keeps its words, like a record, but what it
decides is still in force.

## Measurements

| Document | Subject |
|---|---|
| [UX-UI.md](UX-UI.md) | The workbench's visual rules |
| [PERFORMANCE.md](PERFORMANCE.md) | Performance measurements at named baselines |
| [RELIABILITY.md](RELIABILITY.md) | Soak and fault-injection evidence |
| [GROBLENS-PROBE.md](GROBLENS-PROBE.md) | What was measured while the Scheme probe was built |

## Forthcoming

Referenced elsewhere as forthcoming, and **not yet present**:

| Document | Created by | Subject |
|---|---|---|
| `GOVERNANCE.md` | 1.0 | Project governance |
| `RELEASE-1.0-CHECKLIST.md` | 1.0 | Verification of everything 1.0 must satisfy |
| `rfc/` | the RFC process | The RFC process and templates |

[SECURITY.md](../SECURITY.md) and the issue and pull request templates live at the repository root
and under `.github/`.

## Documents outside `docs/`

| Document | Subject |
|---|---|
| [../README.md](../README.md) | Project overview and entry point |
| [../CONTRIBUTING.md](../CONTRIBUTING.md) | How to contribute |
| [../CODE_OF_CONDUCT.md](../CODE_OF_CONDUCT.md) | Expected conduct |
| [../LICENSE](../LICENSE) | The licences and which paths they cover |

## Conventions for documents in this tree

- Every document opens with a one-sentence statement of its **purpose** and its **audience**.
- Diagrams are **Mermaid embedded in Markdown**, never binary images, so they remain reviewable in
  diffs.
- Terminology follows [GLOSSARY.md](GLOSSARY.md), spelled identically.
- British English, per [CONVENTIONS.md](CONVENTIONS.md) §0.
- Markdown lints cleanly under `markdownlint` defaults with line length relaxed to 100.
- Everything in `docs/` is versioned in git. Nothing here is generated at build time except the
  rendered mdBook output, which is git-ignored.
