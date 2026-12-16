# `lilybuild`: the cache, the scheduler, watch mode, and point and click

The compiler driver, and everything that makes it usable by an IDE: the cache, the scheduler, watch
mode, the preview strategy, point and click, the trust policy, and `convert-ly`.

The reference documents are [`docs/BUILDS.md`][builds] and [`docs/SECURITY-BUILD.md`][security].
This page is the orientation.

[builds]: https://github.com/LilyForge/LilyForge/blob/main/docs/BUILDS.md
[security]: https://github.com/LilyForge/LilyForge/blob/main/docs/SECURITY-BUILD.md

---

## Building once, through the scheduler and its cache

A single build, cached, is the same shape as a bare `Builder::run`, just wrapped:

```rust
use lilybuild::cache::ArtifactStore;
use lilybuild::scheduler::{BuildSinks, Priority, Scheduler, SchedulerOptions};

let store = ArtifactStore::under(&cache_dir)?;
let scheduler = Scheduler::real(store, SchedulerOptions::default());

let cached = scheduler
    .request(request, Priority::UserInitiated, BuildSinks::default())
    .await?;

// `cached.outcome` is a `BuildOutcome`, exactly as `Builder::run` would have returned — a hit
// skips the process entirely, and `cached.source_map` is populated either way.
```

`Scheduler::real` uses [`RealRunner`], which spawns actual LilyPond processes through
`crate::process::Builder`. Tests use `Scheduler::new` with a test double implementing the `Runner`
trait instead — a counting double, which a concrete `Builder` parameter could not accept.
`crate::scheduler`'s module documentation records why at its definition.

## What "coalescing" and "cancelling a superseded build" actually mean together

Coalescing and superseding read, taken separately, like two policies for the same situation — a
request arriving for a target that already has one in flight. The scheduler resolves it by
**phase**:

- Still **debouncing or waiting for a concurrency slot** → coalesce. Nothing has been spawned, so a
  new request just attaches.
- **Already dispatched** → supersede, unconditionally. The running process is cancelled, and every
  caller already attached to that round — the new one included — rolls forward into the *next*
  round, because a caller asked about the target, not one specific, now-stale snapshot of it.

This is why "ten IDE panels watching one file share one build" holds for the ordinary case: ten
requests arriving inside one debounce window all land in the same, not-yet-dispatched round.

## Watch mode, and why it needs a `Toolchain` up front

```rust
use lilybuild::watch::{watch, WatchOptions};

let project = Arc::new(tokio::sync::Mutex::new(project));
let scheduler = Arc::new(Scheduler::real(store, SchedulerOptions::default()));
let mut stream = std::pin::pin!(watch(
    project,
    scheduler,
    WatchOptions::new(toolchain),   // resolved once, not re-probed per file
    token,
));

while let Some((entry_point, result)) = stream.next().await {
    // one `(EntryPoint, Result<CachedOutcome, BuildError>)` per affected entry point
}
```

`watch` fans a changed file out to every entry point whose compilation unit contains it, through
`IncludeGraph::included_by`'s transitive closure — computed in `crate::watch` itself, not
delegated to `lilyproject::index::IndexDelta`, which only names entry points an *include-set*
change affects (adding or removing an `\include` line), not an ordinary content edit to a shared
`.ily`. Edit `lib/music.ily` in the `parts` fixture and every one of `cello.ly`, `viola.ly` and
`violin.ly` rebuilds, not only whichever was open.

## Point and click, through an `\include`

The two fields in a `textedit:` URI are not what their names suggest — re-verified against a real
LilyPond 2.26.0 build, not taken from `docs/GLOSSARY.md`'s prose alone:

```rust
use lilybuild::pointclick::TexteditUri;

let uri = TexteditUri::parse("textedit:///scores/melody.ily:2:19:20")?;
assert_eq!(uri.char0, 19);    // 0-based CODE POINTS, despite the name — not a byte offset
assert_eq!(uri.column1, 20);  // char0 + 1, still code points

let span = uri.to_span(&mut vfs)?;   // the one conversion point; nothing downstream sees CHAR again
```

A click resolved through `main.ly`'s rendered output, on a note actually written in `melody.ily`,
resolves to a `Span` in **`melody.ily`'s own coordinates** — because `SourceMap::build` reads the
`file` field of every `textedit:` URI it finds, and LilyPond echoes back the file that actually
contains the note's Scheme origin, not the entry point that pulled it in via `\include`. One
source `Span` can map to *more than one* rendered region — `SourceMap::at` is one-to-many — which
is what a note split across a page break needs.

An automatically inserted grob (a default clef, an automatic bar line) is not wrapped in an `<a>`
at all — measured directly, not assumed — so it simply never appears in the map. There is no
special case for it, and there should not be one: a source map that invented a position for a grob
LilyPond did not attribute one to would be worse than the gap.

## The trust policy is a caller-supplied decision, not a dialog

```rust
use lilybuild::trust::{gate, AlwaysConfirm, TrustDecision};
use lilyproject::trust::TrustStore;

let level = TrustStore::under(data_dir).level(project.root());
match gate(level, &project, &AlwaysConfirm) {
    TrustDecision::Proceed => { /* build */ }
    TrustDecision::Refused => { /* report it — not a `BuildError` */ }
}
```

`lilybuild` never renders anything; `AlwaysConfirm`/`NeverConfirm` are for a caller that has
already decided, and a real UI implements `TrustConfirmation` itself. See
[`docs/SECURITY-BUILD.md`][security] for exactly what this policy protects against and — just as
important — what it does not: process isolation (ADR-0009) is the real boundary, everything else
here is a speed bump for an accidental mistake.
