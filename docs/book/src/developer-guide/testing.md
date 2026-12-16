# Testing across the workspace

There is no single test command that proves LilyForge works, because the things that could be
wrong are of different kinds: a parser that misreads a file, a probe that perturbs the layout it is
measuring, an explanation that sounds right and is not, a panel that no keyboard can reach. This
page is the map of which mechanism proves which of those, and where each one's honest limits are.

`cargo xtask ci` runs the Rust half of it locally in CI's own order. The frontend and end-to-end
suites are separate commands, listed in [Building LilyForge](building.md#the-frontend).

## The layers

| Layer | What it proves | Where |
|---|---|---|
| Unit tests | Ordinary correctness, per crate | `cargo test --workspace --all-features` |
| The fixture corpus | That a claim about LilyPond's behaviour was checked against a real compiler | `fixtures/`, `lilyfixtures` |
| Differential conformance | How closely `lilyparse` agrees with a real LilyPond, measured | `cargo xtask measure-conformance`, `docs/CONFORMANCE.md` |
| Fuzzing | That the parser survives arbitrary input | `cargo fuzz run parse`, in CI |
| Golden logs | That build-log parsing does not silently drift | `cargo xtask capture-logs` |
| The observational invariant | That instrumentation does not change the engraved output | `crates/groblens/tests/invariant.rs` |
| Real-wire LSP tests | That the server works over a real transport, not only in-process | `apps/lilyls-server/tests` |
| Schema drift | That the committed JSON Schema and TypeScript match the Rust DTOs | `schema-drift` job, `cargo xtask gen-schema`/`gen-ts` |
| Layer and thinness checks | That the architecture holds mechanically | `cargo xtask check-layers`, `check-ls-handlers` |
| Frontend unit/component tests | Store logic, primitives, docking, LSP maths | `npm test` (Vitest) |
| Accessibility | Structural ARIA, contrast, focus, tab order | `axe-core` in `npm test`, contrast tests over the real theme files |
| Visual regression | That the presentation layer did not shift unintentionally | `npm run test:visual` (Playwright) |
| Security audit | Zero outbound requests; CSP genuinely enforced | `npm run audit:security` |
| Locale completeness | That no secondary locale has fallen behind `en` | `npm run i18n:status` |
| End to end | The real compiled desktop binary, over real Tauri IPC | `e2e/` (`tauri-driver`) |
| Performance corpus and bundle gate | Reproducible input projects and a stable, platform-independent bundle ceiling | `cargo xtask perf list`, `cargo xtask perf generate --force`, `npm run perf:bundle` |

## The rule about LilyPond-dependent tests

**A test that needs a real LilyPond and cannot find one is skipped with a clear message — never
silently passed.** `lilyfixtures::require_lilypond` is the mechanism, and using it is not optional:
a test that quietly reports success without having run is worse than no test, because it converts a
missing dependency into a false green.

The corresponding rule for claims: `fixtures/manifest.toml` records what each fixture is *expected*
to do, and `lilyforge fixtures verify` checks those expectations against a real compiler. An
expectation in that manifest is a claim, and a claim that has never been checked does not belong
there.

## The invariant that outranks the others

`crates/groblens/tests/invariant.rs` compiles the whole fixture corpus twice — instrumented and not
— and requires byte-identical output. Every grob, provenance, collision and spacing feature in the
ecosystem rests on it: if the probe changes the layout, then everything the Inspector shows you
describes a score that is not the one you are looking at.

Any change to what the probe reads must keep this green, and the way to find out that a read is
unsafe is to bisect a real byte-level difference — which is how each of the currently dropped reads
was found. `docs/GROBLENS-PROBE.md` records those bisections.

## Testing the desktop application

Four distinct surfaces, deliberately not one:

- **`cargo test --package lilyforge`** — `tests/dispatch_pipeline.rs` exercises the Tauri IPC
  transport end to end over `tauri::test`'s mock runtime, and `tests/ls_domain_thin.rs` compares
  every representative `ls/*` handler's response against a direct `LanguageServer` call.
- **`cargo xtask check-ls-handlers`** — the mechanical proof that those handlers stay thin.
- **`npm test`** — Vitest with Testing Library and `axe-core`, over pure logic: stores, the
  JSON-Schema walker, the command registry, LSP position conversion, diagnostic merging, and one
  `axe-core` pass per panel. A panel added to an existing tabbed group needs its **own** direct
  render in `shell/panels/debuggerPanels.axe.test.tsx` to actually get accessibility coverage — the
  whole-shell pass only mounts whichever tab the docking library left active.
- **`npm run test:visual`** — deterministic Playwright screenshots of mocked scenarios in
  `harness.html`. Presentation only, never proof of domain correctness. Update a baseline
  intentionally with `test:visual:update`, never to silence a diff nobody reviewed.

## What is *not* automated, stated plainly

The generated workload corpus belongs under ignored `target/perf/workloads/`; it is reproducible
input, never a giant committed fixture. `docs/PERFORMANCE.md` records its machine metadata and
actual results. Real desktop frame time, memory plateau and Tauri IPC traces remain reported manual
measurements until the platform-specific end-to-end harness has run successfully; a browser-only
test does not substitute for those numbers. `docs/RELIABILITY.md` records the associated
cancellation, soak and fault-injection evidence.

- **Virtualisation at 50,000 rows.** jsdom has no layout engine, so the numbers (36 mounted rows,
  235–238 DOM nodes) were measured in a real browser and recorded in the components' own test files
  rather than asserted by a test that would pass for the wrong reason. Follow that precedent.
- **Screen readers.** No VoiceOver/NVDA/JAWS/Orca pass has been performed; `axe-core` proves
  structure, not announcement. `docs/ACCESSIBILITY.md` §4 says exactly what is missing and where a
  contributor with the hardware should start.
- **The end-to-end suite has been written and reviewed but never executed.** `tauri-driver`
  supports Linux and Windows only — WKWebView has no equivalent WebDriver endpoint — and the
  environment that wrote the suite was macOS. There is no CI job running it yet. `e2e/README.md`
  states this without softening it, and getting it green on a real Linux or Windows runner is one
  of the more valuable contributions available today.

Each of those is written down because a limit that is not written down gets mistaken for coverage.
