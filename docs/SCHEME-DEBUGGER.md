# Security: evaluating a Scheme expression

> **Purpose**: state exactly what protects a user who runs `lilyforge grob eval`, and — just as
> importantly — what does not. This document is `docs/SECURITY-BUILD.md`'s sibling for a different
> execution: evaluating a user-typed expression interactively, in a dedicated process, rather than
> compiling a score. **Audience**: anyone reviewing `grobtrace::scheme`, anyone deciding whether to
> evaluate an expression against a score they did not write, anyone auditing this project's security
> posture. **Promised by**: `docs/SECURITY-BUILD.md` §3, which named this document as where the
> Scheme debugger's own sandbox (not a substitute for anything on that page, and not substituted by
> it) would be written down.

---

## 1. The one fact this document exists because of

**A Scheme expression is not data. It is a Guile program, with the full authority of the process
that evaluates it.** Exactly the same fact `docs/SECURITY-BUILD.md` §1 states about a `.ly` file's
own embedded Scheme applies here without qualification — `grob eval` accepts and runs arbitrary
Guile, deliberately: that is the feature. Every decision in this document follows from taking that
literally, restated for a fresh execution rather than a build.

---

## 2. What actually stands between an evaluated expression and your machine

In order, strongest to weakest — the same ordering `docs/SECURITY-BUILD.md` §2 uses, because the
underlying mechanisms are the same ones, applied to a different process:

### 2.1 Process isolation (the real boundary)

[`grobtrace::scheme::eval`](../crates/grobtrace/src/scheme/process.rs) spawns a **fresh, dedicated**
LilyPond process for every request, through `lilybuild::process::Builder` — the same process
manager, the same isolation, `docs/SECURITY-BUILD.md` §2.1 already describes. It is never the
user's own artifact-producing build (ADR-0009's own "never inside a build the user did not
explicitly request"), and it is never linked into `grobtrace` or the CLI's own process. A crash, an
infinite loop, or malicious Scheme inside this process cannot corrupt LilyForge's own memory or
survive `lilybuild` killing the process tree. This is real, enforced on every platform this project
supports, and — as on `docs/SECURITY-BUILD.md`'s own page — the one item here a determined attacker
cannot bypass by finding a bug in `grobtrace` or `lilybuild`.

Everything below is defence in depth against an accidental or lazy bad actor, exactly as
`docs/SECURITY-BUILD.md` §2 states for builds. None of it is a sandbox in the security sense.

### 2.2 The trust policy

[`SchemeRequest::trust`](../crates/grobtrace/src/scheme/request.rs) is a
[`lilybuild::trust::TrustDecision`](../crates/lilybuild/src/trust.rs) the **caller** already
computed, through the same `lilybuild::trust::gate` every build entry point uses
(`docs/SECURITY-BUILD.md` §2.2). `grobtrace::scheme` never computes this itself and never renders a
prompt — [`eval`](../crates/grobtrace/src/scheme/process.rs) checks
`request.trust.is_proceed()` and refuses unconditionally (`SchemeError::TrustRefused`, before any
process is spawned) when it is not `Proceed`. `apps/lilyforge-cli`'s `grob eval --trust` is the one
non-interactive way to supply `Proceed`: mandatory, with no environment variable, config default,
or TTY heuristic that supplies it silently — the same rule `lilyforge build --trust` follows
(`docs/CLI.md` §4.6, §4.12).

### 2.3 Working-directory confinement

The dedicated process's working directory is whatever the **caller**'s
[`BuildRequest`](../crates/lilybuild/src/request.rs) skeleton names (`grobtrace::scheme::process`'s
own module documentation: this crate has no `lilyproject` dependency in production code and so
cannot construct one itself — see §5 below). Every call site in this ecosystem
(`apps/lilyforge-cli`'s `grob eval`) points this at a fresh, isolated scratch directory, never the
project root — the same mechanism, the same honest limit, as `docs/SECURITY-BUILD.md` §2.3: real
and enforced for a *relative* path; trivially bypassed by an absolute one.

### 2.4 The wall-clock timeout

`SchemeRequest::limits.timeout` (default `10` seconds, `grob eval --timeout` overridable) is
enforced through the identical `lilybuild::process::Builder::run` mechanism `docs/SECURITY-BUILD.md`
§2.4 describes for a build: `SIGTERM` then `SIGKILL` on Unix, a kill-on-close job object on Windows.
`crates/grobtrace/tests/scheme.rs`'s `an_infinite_loop_is_killed_at_the_declared_timeout` proves
this against a real LilyPond process — `(let loop () (loop))` is killed within the declared bound,
and `eval`'s own future does not resolve until the process tree is confirmed gone.

**This is explicitly not a security boundary on its own** — the same restatement
`docs/SECURITY-BUILD.md` §2.4 makes: the timeout bounds how long a runaway expression can consume
CPU and wall-clock time, not what it does during that window.

### 2.5 The memory ceiling — aspirational, not enforced

`SchemeRequest::limits.memory_ceiling: Option<u64>` exists on the type. **It is not enforced by
this codebase today, on any platform**, for the identical reason `docs/SECURITY-BUILD.md` §2.5
states for `lilybuild::trust::ResourceLimits`: this ecosystem is `#![forbid(unsafe_code)]`
throughout, and a real OS memory limit needs either `unsafe` or a new dependency neither crate has
grounds to add unilaterally. Recorded here in the open rather than left for a reader to discover by
testing.

---

## 3. What "bounded" means for the returned value, and why it matters here specifically

Unlike an ordinary build, `grob eval`'s result is a value a user chose to compute and expects to
see — [`SchemeValue`](../crates/grobtrace/src/scheme/value.rs) is deliberately **not** a general
Scheme serialiser:

- **Depth- and list-length-bounded** (`GUILE_PRINTER`'s own `lilyforge-eval-max-depth`/
  `lilyforge-eval-max-list`, both enforced *inside* the Guile process before anything is written to
  disk). A cyclic or unbounded object graph is truncated (`SchemeValue::Truncated`), never
  traversed to exhaustion — the printer itself cannot hang or produce unbounded output.
- **Character-bounded** per string/opaque display (`lilyforge-eval-max-chars`), so a value whose
  printed form would be enormous is truncated rather than filling a result file without limit.
- **A grob or context reference is an opaque, bounded display string**
  (`SchemeValue::Grob`/`SchemeValue::Context`), never a raw pointer or an address that could leak
  process memory layout.
- **An evaluation error is a normal result, not a crash**: the wrapper's own
  `with-exception-handler` catches any Guile exception and reports it as
  `SchemeValue::Opaque { type_name: "error", .. }` — `crates/grobtrace/tests/scheme.rs`'s manual
  verification (an unbound-variable reference) confirms this returns a real, bounded, non-panicking
  result rather than a failed build.

None of this is a security boundary in the sense §2 describes — it is what keeps a legitimate,
successful evaluation's own output from becoming a resource-exhaustion or memory-disclosure vector
on the Rust side, once the process itself has already run to completion inside the real boundary of
§2.1.

---

## 4. Callback breakpoints — what this generation can and cannot do

[`grobtrace::scheme::breakpoint`](../crates/grobtrace/src/scheme/breakpoint.rs) matches against an
**already-collected trace** (`GrobCreated`/`PropertyObserved` events) — a dedicated-debug-run
filter, never a live pause inside a running build, and never itself a new execution surface: it
adds no new capability beyond what `crate::trace` already collects, and so needs none of the
process-boundary reasoning above on its own.

An optional predicate over that filter is **not implemented**. Evaluating a predicate expression
safely inside the probe's own collection point would need the same dedicated-process discipline this
document describes, but wired into trace collection itself (`xtask/src/command/gen_probe_core.scm`),
which is `groblens`' own probe-generation work, not `grobtrace`'s. `docs/GROBTRACE.md` §5 already
made the identical scope decision, for the identical reason, about
`CallbackEntered`/`CallbackReturned`: true mid-callback observation needs either forcing evaluation
(proven unsafe against layout) or substituting the stored procedure with a logging wrapper, and
building that technique's own safety case has not been done. Every `BreakpointSnapshot` this
generation produces is honestly tagged `AnalysisCompleteness::Unsupported("callback-entry")` rather
than silently claiming a capability that is not there.

---

## 5. Why this crate cannot spawn a process entirely on its own

`grobtrace`'s dependency charter (`docs/ARCHITECTURE.md` §3.9) permits `lilycore`, `lilybuild`,
`lilyparse`, `groblens` — not `lilyproject`, which is what constructing a
`lilybuild::request::BuildRequest`'s `CompilationUnit`/`ProjectFileId` from scratch would need.
[`grobtrace::scheme::process::eval`](../crates/grobtrace/src/scheme/process.rs) therefore takes an
already-built `BuildRequest` skeleton from its caller — the identical pattern
`crate::trace::collect::prepare` already established for trace collection — and writes the
evaluation wrapper into that request's own entry file. The caller (`apps/lilyforge-cli`'s `grob
eval`) is who actually resolves a toolchain, creates the isolated scratch directory (§2.3), and
applies the trust decision (§2.2) before calling `eval`. This is an architectural boundary, not a
security one: it keeps process-spawning logic in exactly one place (`lilybuild`) and keeps
`grobtrace` from becoming a second process manager, per its own charter.

---

## 6. Summary table

| Mechanism | What it stops | Enforced on | Real boundary? |
|---|---|---|---|
| Process isolation (§2.1) | A crash or malicious Scheme corrupting LilyForge itself | Linux, macOS, Windows | **Yes** |
| Trust policy (§2.2) | An accidental evaluation against an unreviewed score | All (a policy, not an OS mechanism) | No — a confirmation, not a technical barrier |
| Working-directory confinement (§2.3) | A stray *relative*-path write landing outside the scratch directory | Linux, macOS, Windows | No — trivially bypassed by an absolute path |
| Wall-clock timeout (§2.4) | An infinite loop consuming the machine forever | Linux, macOS, Windows | No — bounds duration, not what happens during it |
| Memory ceiling (§2.5) | Memory exhaustion | **Nowhere — aspirational only** | No |
| Bounded value printer (§3) | Unbounded/cyclic result serialisation | Inside the Guile process, before any output is written | Yes, for the printer itself — not a claim about the evaluation's own effects |

**If you take one sentence from this document: it is the same sentence `docs/SECURITY-BUILD.md`
ends on, restated for a fresh process — the process boundary is real, and everything else on this
page is a speed bump for a lazy mistake, not a wall against a determined attacker.**

---

## 7. Related documents

- [`docs/SECURITY-BUILD.md`](SECURITY-BUILD.md) — the build-time sibling of this document; §3
  named this document as the place its own sandbox would be written down.
- [`docs/adr/0009-out-of-process-lilypond.md`](adr/0009-out-of-process-lilypond.md) — the decision
  both documents implement.
- [`docs/GROBTRACE.md`](GROBTRACE.md) §5 — the identical scope decision this document's §4 mirrors,
  for `CallbackEntered`/`CallbackReturned`.
- [`docs/EXPLANATIONS.md`](EXPLANATIONS.md) — the sibling normative document for
  `grobtrace::explain`.
