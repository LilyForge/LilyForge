# ADR-0009 — LilyPond is always an external process

**Status**: Accepted

## Context

LilyForge compiles scores, and needs Guile evaluation in the context of a build for the Scheme
debugger and the [probe](../GLOSSARY.md#probe-lilyforge-term). Both could in principle be done
in-process by linking `libguile` and driving LilyPond's own machinery, which would remove process
spawn latency and give direct access to internal state.

Three facts weigh against that, and they compound.

**LilyPond source is arbitrary code.** A `.ly` file may contain any Guile Scheme, executed with the
full authority of the user ([ARCHITECTURE.md](../ARCHITECTURE.md) §11). In-process execution means
an untrusted score runs inside the editor, with access to its memory and its file handles, and with
no way to terminate it short of killing the application.

**Users have their own LilyPond, and often several.** Scores are written against a specific version,
`\version` records which, and output differs between versions. In-process linking would pin us to
whatever we built against.

**Licensing.** LilyPond is `GPL-3.0-or-later`. Linking `libguile` and LilyPond's code into our
process would place our crates in a materially different position from invoking a separate program
([LICENSING.md](../LICENSING.md)), and would defeat the goal of permissively licensed, reusable
infrastructure.

## Decision

**LilyPond is always invoked as an external process. It is never linked, never patched, never
vendored.**

This holds without exception across the ecosystem:

- `lilybuild` spawns `lilypond` in an isolated working directory, under resource limits and a
  timeout, with a killable process tree.
- `lilytool` spawns `lilypond` only to ask it questions — version, data tree, supported options.
- `grobtrace`'s Scheme debugger evaluates expressions in a **dedicated sandboxed LilyPond process**
  with a mandatory timeout, never inside the application.
- The probe of [ADR-0006](0006-scheme-probe.md) is loaded *by* that external process through
  LilyPond's normal include mechanism. It runs in LilyPond's Guile, not ours.
- `convert-ly` is likewise invoked, never reimplemented.

This is the counterpart to [ADR-0002](0002-native-rust-parser.md), and the pair is deliberate:
**parse natively, execute externally**. Static understanding of source is ours and must be
incremental; execution of Scheme is LilyPond's and must be real.

## Alternatives considered

**Link `libguile` and drive LilyPond in-process.** Would eliminate spawn latency, allow direct
introspection without a manifest file, and make the Scheme debugger far more capable — genuinely
attractive. Rejected on all three counts above: arbitrary user code would execute in the editor's
address space with no isolation and no reliable cancellation; multi-version support would become
impossible; and the licensing position would change fundamentally. A hung or crashing score would
take the application with it.

**Ship a patched LilyPond** with introspection hooks compiled in. Would give the cleanest data
access of any option. Rejected: it violates non-goal 1 in [NON-GOALS.md](../NON-GOALS.md), forces
users onto our build rather than their own, creates a permanent fork to maintain against upstream,
and means the scores we analyse are compiled by a program that is not the one the user ships with.

**A hybrid — external for builds, embedded Guile for the Scheme debugger only.** Superficially
reasonable, since the debugger is where spawn latency is most annoying. Rejected because the
debugger is precisely where arbitrary user expressions are evaluated, so it is the worst possible
place to remove process isolation.

**A long-lived LilyPond server process** kept warm to amortise startup. Rejected for now: LilyPond
is not designed for it, has global interpreter state that would leak between builds, and would make
cancellation and resource limits harder. If startup latency proves to dominate the preview budget
if measurements call for it, a warm-process pool is a possible optimisation — but it would be several isolated
processes within one trust boundary, not one shared process, and would need an RFC.

## Consequences

**Positive.**

- Users keep their own LilyPond, and multi-version support is natural rather than exotic.
- Untrusted scores execute in a separate process with limits, a timeout and a killable process
  tree. A malicious or runaway score cannot take down the editor.
- The licensing position for the Rust crates stays clean and permissive
  ([ADR-0010](0010-licensing-split.md)).
- No `libguile` build dependency for anyone consuming our crates.
- Crash isolation: a segfault is a `BuildOutcome`, not a lost editing session.

**Negative.**

- **Process management is genuinely hard, and platform-specific.** Streaming stdout and stderr
  without deadlocking on pipe buffers, enforcing timeouts, and killing a process tree all work
  differently on Unix and Windows. A substantial part of `lilybuild`, and a recurring source of
  platform bugs.
- **IPC latency and startup cost.** Every build pays process startup, and every preview build pays
  it again. This directly constrains the preview latency budget and is a large part of why caching,
  debounce and coalescing are mandatory in `lilybuild`.
- **Data must be marshalled through files.** The probe cannot hand us Scheme objects; it writes a
  manifest we parse. That means a serialisation format to design, version and parse resiliently —
  including when a build fails halfway and the manifest is truncated.
- **Diagnostics arrive as text**, so LilyPond's output must be parsed into structure, and that
  output is **localised**. `LC_ALL` must be forced and localised forms recognised, or diagnostics
  break for every non-English user.
- **We cannot inspect anything LilyPond does not emit.** Every new datum requires a probe change, a
  manifest format change, and a rebuild.

## References

- [ARCHITECTURE.md](../ARCHITECTURE.md) §11 — the threat model this implements.
- [ADR-0002](0002-native-rust-parser.md) — the other half of the dual strategy.
- [ADR-0006](0006-scheme-probe.md), [ADR-0010](0010-licensing-split.md);
  [NON-GOALS.md](../NON-GOALS.md) §1, §6.
- `lilytool`, `lilybuild`; [SECURITY-BUILD.md](../SECURITY-BUILD.md).
