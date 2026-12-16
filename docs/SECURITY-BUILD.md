# Security: building a score

> **Purpose**: state exactly what protects a user who presses Build, and — just as
> importantly — what does not.
> **Audience**: anyone reviewing `lilybuild`, anyone deciding whether to build a score they did
> not write, anyone auditing this project's security posture.
> **Promised by**: [ADR-0009](adr/0009-out-of-process-lilypond.md), which named this document as
> where its trust policy and resource limits would be written down. [`docs/ARCHITECTURE.md`](ARCHITECTURE.md)
> §11 states the threat model this document answers to.

---

## 1. The one fact this document exists because of

**A `.ly` file is not data. It is a Guile Scheme program, with the full authority of the user who
compiles it.** LilyPond's music functions, its `\include`, and its embedded `#(...)` Scheme are
not a sandboxed expression language — they can read and write files, spawn processes, and make
network connections, because that is what makes music functions possible at all. This is not a
defect in LilyPond; it is documented and load-bearing behaviour this project builds on top of, not
around.

The direct consequence: **opening a score you downloaded and pressing Build is equivalent to
running a script you downloaded.** Every decision in this document follows from taking that
sentence literally.

---

## 2. What actually stands between a malicious score and your machine

In order, strongest to weakest:

### 2.1 Process isolation (the real boundary)

[ADR-0009](adr/0009-out-of-process-lilypond.md)'s decision to run LilyPond as a separate OS
process, never linked into `lilybuild`, is the actual security boundary. A crash, an infinite
loop, or malicious Scheme inside the LilyPond process cannot corrupt LilyForge's own memory, read
LilyForge's own credentials, or survive LilyForge killing the process tree. This is **process
isolation**, provided by the operating system, not a sandbox this project built. It is real, it is
enforced on every platform this project supports, and it is the one item on this page that a
determined attacker cannot bypass by finding a bug in `lilybuild`.

Everything else below is **defence in depth against an accidental or lazy bad actor** — a music
function that writes a stray file next to the score it is compiling, a `\repeat unfold` that never
terminates. None of it is a sandbox in the security sense, and none of it is presented as one.

### 2.2 The trust policy

Whether a project may run its code is a
[`lilyproject::trust::TrustLevel`](../crates/lilyproject/src/trust.rs), recorded by
[`TrustStore`](../crates/lilyproject/src/trust.rs) in `trusted-projects.json` in the user's own
platform data directory. **Nothing inside a project can grant it**: not the manifest
(`lilyforge.toml`) and not `.lilyforge/`, both of which travel with the project, so a decision kept
there could be shipped by whoever made the archive. Earlier builds kept it in
`<project root>/.lilyforge/session.json`; that key is ignored and not migrated, so each project is
confirmed once more.

A project is identified by the canonical path of its root, symbolic links resolved and, on Windows
and macOS, in the spelling the filesystem stores. What follows from that:

- a moved, renamed or copied project is asked about again;
- approving a folder does not approve a project nested inside it, nor the folder around it;
- a different project later put at an approved path is taken to be approved;
- opening a single file in the IDE opens its **folder** as the project, so approving it approves
  everything in that folder. Keep downloaded scores in a folder of their own.

The desktop application's **Reset local application state…** removes every approval.

- **Defaults to `Untrusted`.** A project opened for the first time — including one just
  downloaded, checked out, or extracted from an archive — is `Untrusted` until a human says
  otherwise. There is no code path that infers `Trusted` from anything about the project's
  content.
- **An `Untrusted` project is never built.** Every [`lilybuild::request::BuildRequest`] states
  whether it carries a [`lilybuild::trust::Approval`], and [`lilybuild::process::Builder::run`],
  through which every build and rebuild passes, refuses one that does not before a process is
  spawned. `build/run`, `trace/eval` and the CLI's `build` accept a confirmation. The rebuilds
  LilyForge starts for itself do not: auto-build on save queues nothing, and override verification
  and trace collection report that they could not run. A refused build or evaluation request is a
  normal, reportable outcome: a build that did not happen because nobody said yes.
- **One exception.** The project wizard compiles the files it has just generated, to validate them
  before they are kept.
- **The confirmation itself is supplied by the caller**, through the
  [`lilybuild::trust::TrustConfirmation`] trait. `lilybuild` never renders a dialog, a prompt, or
  any UI of its own — that decision belongs to whichever surface is asking (the desktop IDE, the
  CLI). The CLI's only non-interactive path past a refusal is `lilyforge build --trust`, which must
  be typed or scripted explicitly; there is no environment variable, no config default, and no TTY
  heuristic that supplies it silently, in `--json` mode or otherwise.
- **Confirmed once per project.** A `--trust` confirmation on the command line and one given in
  the IDE's dialog are recorded in the same list, so neither asks again for that project.

### 2.3 Working-directory confinement

A build under the trust policy runs with its **current working directory** set to an isolated
directory under the artifact cache (`lilybuild::trust::isolated_working_dir`,
`<cache dir>/work/<cache key>`) — **never the project root**. LilyPond, and any Scheme it runs,
resolves a relative path against this directory, not against the score's own folder. A music
function that opens `"pwned.txt"` for writing lands it in the isolated directory, not beside the
user's actual files.

This is real and enforced on every platform: it is nothing more than the OS's own `cwd` mechanism,
applied consistently. It does **not** stop an attacker from writing an absolute path
(`/home/user/.ssh/authorized_keys`, `C:\Users\user\...`) — nothing about a working directory
constrains an absolute path, on any platform, and this document does not claim otherwise.

Only the entry point's own directory and the request's `-I` include paths are made reachable through
the argument vector LilyPond is actually given (`lilybuild::cmdline::CommandLine::build`); the
isolated directory does not by itself widen or narrow that.

### 2.4 The wall-clock timeout

Every build has a timeout (`lilybuild::process::DEFAULT_TIMEOUT`, five minutes by default,
overridable per request), enforced on every platform via `lilybuild`'s process-tree termination
(`SIGTERM` then `SIGKILL` on Unix, a kill-on-close job object on Windows). This catches a genuinely
hung process — an infinite `\repeat unfold`, a Scheme loop with no exit.

**This is explicitly not a security boundary on its own.** A malicious script has the whole
timeout window — five minutes, by default — to do whatever it is going to do before it is killed.
The timeout bounds how long a runaway process can consume CPU and wall-clock time; it says nothing
about what that process did in the meantime.

### 2.5 The memory ceiling — aspirational, not enforced

[`lilybuild::trust::ResourceLimits`] has a `memory_ceiling: Option<u64>` field. **It is not enforced
by this codebase today, on any platform.** `lilybuild` is `#![forbid(unsafe_code)]`
(`docs/CONVENTIONS.md` §1.1), and applying an OS memory limit to a child process — `setrlimit`
between `fork` and `exec` on Unix, a Job Object on Windows — needs either `unsafe` in this crate or
a new dependency nothing yet justifies (`docs/DEPENDENCIES.md` requires a justification per crate).

This is recorded here, in the open, rather than left for a reader to discover by testing: **do not
rely on `memory_ceiling` to stop a malicious build from exhausting memory.** A real ceiling has a
clean, additive path — a safe wrapper crate, evaluated and recorded in `docs/DEPENDENCIES.md`,
consumed from `crate::process` alongside the timeout it already has — and this document will be
updated the day that lands, not before.

### 2.6 What opening a project allows, before any build

Opening and reading a project runs none of its code, and what it contains decides little else:

- **Files.** The bridge reads and writes inside the project, symbolic links resolved. Outside it, it
  reads the files the scores include, the include directories and LilyPond's own sources, only when
  they are LilyPond or Scheme input; it saves an included file, and it writes anywhere else only
  where the user chose in a native save dialog. The application records that choice itself, so a
  request that merely names a path is refused (`crates/lilybridge/src/containment.rs`).
- **Settings.** `.lilyforge/config.toml` supplies only the keys in
  `lilybridge::config::PROJECT_KEYS`. None of them names a file to open, a device, a log or an
  update stream; `toolchain.*` chooses among installations already registered on this computer.
- **Links.** A score can hold a link to any web site. The preview follows none, and the window
  refuses to navigate anywhere but LilyForge's own pages and the manuals it serves
  (`apps/lilyforge/src-tauri/src/navigation.rs`).

These rules hold against what a project *contains*. They do not confine a build, whose Scheme reads
and writes what it likes (§3), and they assume the interface itself has not been taken over: it can
still ask to open another folder as a project.

---

## 3. What is explicitly out of scope here

- **A real sandbox** — namespace isolation, a container, a `seccomp` filter, a restricted user
  account. Process isolation (§2.1) is this project's actual boundary; building one of these on top
  of it would be a much larger undertaking than has been budgeted for, and ADR-0009 did not ask for
  one.
- **Network isolation.** A malicious Scheme expression can open a network connection from inside
  the LilyPond process, on every platform, today. Nothing in this document claims otherwise.
- **The Scheme debugger's sandbox** (`grobtrace`). That is a *different* execution — evaluating a
  user-typed expression interactively, in a dedicated process with its own mandatory timeout — and
  is documented separately, in [`SCHEME-DEBUGGER.md`](SCHEME-DEBUGGER.md). It is not a substitute
  for anything on this page, and this page is not a substitute for it.
- **Filesystem allow-listing.** Nothing here restricts *which* absolute paths a build's Scheme can
  read or write; only the *relative* namespace is confined (§2.3).

---

## 4. Summary table

| Mechanism | What it stops | Enforced on | Real boundary? |
|---|---|---|---|
| Process isolation (ADR-0009) | A crash or malicious code corrupting LilyForge itself | Linux, macOS, Windows | **Yes** |
| Trust policy (§2.2) | An accidental build of an unreviewed score | All (it is a policy, not an OS mechanism) | No — a confirmation, not a technical barrier |
| Working-directory confinement (§2.3) | A stray *relative*-path write landing in the project | Linux, macOS, Windows | No — trivially bypassed by an absolute path |
| Wall-clock timeout (§2.4) | An infinite loop consuming the machine forever | Linux, macOS, Windows | No — bounds duration, not what happens during it |
| File, settings and link rules (§2.6) | A project reaching past its folder by being opened | Linux, macOS, Windows | No — they do not apply to a build |
| Memory ceiling (§2.5) | Memory exhaustion | **Nowhere — aspirational only** | No |

**If you take one sentence from this document: the process boundary is real, and everything else
on this page is a speed bump for a lazy mistake, not a wall against a determined attacker.**

---

## 5. Related documents

- [ADR-0009](adr/0009-out-of-process-lilypond.md) — the decision this document was promised by.
- [`docs/ARCHITECTURE.md`](ARCHITECTURE.md) §11 — the threat model at the architectural level.
- [`docs/BUILDS.md`](BUILDS.md) — the cache, the scheduler, and the preview strategy this policy
  gates.
- [`SECURITY.md`](../SECURITY.md) — how to report a vulnerability, and what the project supports.
