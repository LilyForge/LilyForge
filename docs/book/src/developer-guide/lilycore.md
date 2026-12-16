# `lilycore`, the foundations

`lilycore` is the bottom of the stack. Every other crate depends on it, and it depends on nothing in
the ecosystem. It exists so that the primitives the other crates need are defined **once**: if `lilyparse`
and `lilybuild` each invented their own idea of a source position, every consumer above them would
carry a conversion layer forever.

Two of its responsibilities are load-bearing for the whole project.

## The `Diagnostic` type

Problems arrive from three unrelated places — the incremental parser, semantic analysis, and the real
LilyPond compiler — and must reach the editor, the Problems panel and any third-party LSP client as
**one uniform thing**. A consumer never needs to know which component found a problem in order to
display it.

```rust
Diagnostic {
    severity, code, message, primary,     // where it is: a FileId and a byte range
    related,                              // "the conflicting \override is here"
    source,                               // which component, for filtering and attribution
    fixes, tags,
}
```

The parts that took deciding:

- **`DiagnosticCode` is a type, not a string.** `LP0001` is a namespace and a number, and an
  unstructured code is unconstructible. Codes appear in user-facing output and in the scripts users
  write against them, so a code, once assigned, never changes meaning.
- **`Severity` maps onto LSP severities here and nowhere else.** Two components disagreeing about
  whether a missing `\version` is a warning or a hint is a user-visible inconsistency no single
  component can detect.
- **A `SuggestedFix` says how confident it is.** `Applicability::MachineApplicable` may be applied
  without the user reading it; `MaybeIncorrect` may only be offered. Silently rewriting somebody's
  score with a guess is worse than leaving the problem alone.
- **Deduplication has a documented equivalence notion**, because the parser and LilyPond both notice
  the same missing brace and the user should see it once.

## Position encoding

LilyPond reports byte offsets. LSP clients speak UTF-16 code units. Monaco speaks UTF-16. Rust
strings are UTF-8. A single confusion here puts the cursor in the wrong place on any file containing a
non-ASCII character — and LilyPond sources contain them routinely, in lyrics, titles and markup.

The rule, which binds every later part of the project:

> **A conversion between a byte offset and a line/column pair always names its encoding.**

There is no default, and no function that omits the argument. Conversions happen at exactly two
boundaries — `lilyls`, for anything an editor sends, and `lilybuild`, for LilyPond's own output — and
nowhere else, because nothing else ever sees anything but bytes. The full account is in
[POSITION-ENCODING.md](https://github.com/LilyForge/LilyForge/blob/main/docs/POSITION-ENCODING.md).

The conversions are verified by property tests against an independently written naive implementation,
over generated Unicode that always includes astral-plane characters — four UTF-8 bytes, **two** UTF-16
code units, one UTF-32 unit — which is where encoding bugs live. And they are fast: 13 ns on an
all-ASCII line, against a budget of 1 µs, because the line index records per line whether it contains
any non-ASCII byte at all.

## The rest of the crate

| Module | What it is for |
|---|---|
| `error` | `CoreError`, and the message house style every LilyForge error follows |
| `id` | `FileId`, `Symbol`, an interner, and the `id!` macro downstream crates declare their own identifiers with |
| `span` | `TextSize`, `TextRange`, `Span` — a range that knows which file it is in |
| `cancel` | Hierarchical cooperative cancellation, pollable with no async runtime present |
| `text` | Rope-backed documents, the line index, edits, and the offset map an incremental reparse needs |
| `vfs` | Normalised paths, `file://` URIs, unsaved-buffer overlays, and a debounced watcher |
| `config` | Five configuration layers where every value knows which one it came from |
| `obs` | One `tracing` setup for all three applications, with path redaction |

### Three habits worth acquiring early

**Unsaved buffers are the normal case.** A language server holds the authoritative content of every
file the editor has open, and disk has seen none of it. `Vfs::set_overlay` is that, and the rule when
disk and overlay disagree is that the overlay wins for *content* while the event is still reported —
so the user can be told their file changed underneath them.

**Everything is testable in memory.** `MemoryFileSystem` is not a convenience: a corpus on disk means
tests that depend on somebody's home directory and are too slow to run. Every test in `lilycore`, and
every test in every crate above it, runs in memory except the handful that exist to exercise the real
filesystem.

**Cancellation is cooperative, so it is a discipline.** An operation that can outlast a frame takes a
`CancellationToken` and documents where it checks; a cancelled operation publishes nothing, because the
next reader cannot tell a half-finished result from a finished one.

## Reading the source

```bash
cargo doc --package lilycore --all-features --no-deps --open
```

The rustdoc is the reference: every public item states what it guarantees and when it fails, and the
module documentation states what each module deliberately does *not* own. The measured performance
baseline and the machine it was taken on are in
[`crates/lilycore/README.md`](https://github.com/LilyForge/LilyForge/blob/main/crates/lilycore/README.md).
