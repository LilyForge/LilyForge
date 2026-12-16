# `lilyproject`: opening a project, the include graph, and adding a template

This is where the word *project* gets a definition: a root directory, its manifest, an index of its
files, and the graph of what includes what.

The reference document is [`docs/PROJECTS.md`][projects]. This page is the orientation.

[projects]: https://github.com/LilyForge/LilyForge/blob/main/docs/PROJECTS.md

---

## Opening a project

```rust
use lilycore::cancel::CancellationToken;
use lilycore::vfs::{Vfs, VfsPath};
use lilyproject::model::{OpenOptions, Project};

let (mut vfs, fs) = Vfs::in_memory();
fs.insert_str(VfsPath::new("/scores/song.ly")?, "\\version \"2.24.0\"\n{ c4 }\n");

let token = CancellationToken::new();
let root = VfsPath::new("/scores")?;
let opts = OpenOptions { scan_content: true, ..OpenOptions::default() };
let (project, diagnostics) = Project::open(&root, &mut vfs, &opts, &token)?;

assert!(project.manifest().is_synthetic());   // no `lilyforge.toml` was there
assert!(project.default_entry_point().is_some());
```

Notice `&mut vfs`, not `&vfs`: opening a project interns a `FileId` for every file it reads, so
that every diagnostic and every `\include` site carries a real `Span`. `scan_content: true` is
what makes the include graph exist at all — without it, `Project::open` only walks the tree and
classifies files by extension, and `project.compilation_unit(...)` finds nothing to build from.
That is deliberate: `lilyforge project files` does not need to read a single byte of source, and
`lilyforge project includes` does.

## The include graph, from the CLI

```console
$ lilyforge project includes --tree
Include tree from /…/score.ly
/…/score.ly
  /…/lib/melody.ily
```

Every `\include` LilyPond would resolve into its own data tree is reported separately
(`system-includes` in the JSON), and every one that does not resolve at all comes back with the
**exact search path LilyPond itself would print** — measured, not guessed, and reproduced with its
transcript in `docs/PROJECTS.md` §3.2.

## Adding a seventh template

Templates live under `crates/lilyproject/templates/<id>/`, embedded into the binary with
`include_str!` — there is no filesystem lookup at instantiation time, which is what makes a
template usable by a caller with nothing but a `MemoryFileSystem` behind it. Adding one:

1. Create the directory with its `.ly`/`.ily` files, using `{{title}}`, `{{composer}}` and
   `{{instrument}}` where a value should be substituted, and a `template.toml` sidecar recording
   its `id`, `name`, `description` and the variables it accepts — for a human reading the
   directory, not parsed at run time.
2. Add matching entries to the `TEMPLATES` and `TEMPLATE_FILES` constants in
   `crates/lilyproject/src/template.rs`, with an `include_str!` per file.
3. A unit test (`every_template_toml_sidecar_agrees_with_the_rust_constant`) cross-checks the
   sidecar against the Rust constant, so the two cannot silently drift.
4. Run `cargo test -p lilyproject` with a real LilyPond on `PATH`: the gated
   `every_template_compiles_with_no_warnings` test instantiates every template into a temporary
   directory and compiles it, asserting a clean exit and **no warnings at all** — a template that
   emits one is teaching a bad habit.

The `orchestral` template is the one worth reading first: it ships its own `lilyforge.toml`
declaring `include.paths = ["lib"]`, and its part files resolve their shared music through that
`-I` entry rather than a relative `\include`, which is the scenario `docs/PROJECTS.md`'s resolution
order exists to get right.

## Changing what a generated project contains

Generated projects (`lilyproject::instrumentation`, `docs/PROJECT-GENERATION.md`) are not templates:
a template is fixed text, a generated project is computed from an `EnsembleSpec`. A change to the
generator is a change to source a person will maintain, so it goes through three checks:

1. **Compile it first.** Write the LilyPond you intend to generate by hand, compile it with
   `--loglevel=WARNING` on every supported release and read the output — including the MIDI if it
   has a `\midi` block. Several rules the generator follows (`\transposition` on the staff, the
   `"<size>landscape"` paper name, `\remove Staff_performer` on a `TabStaff`) exist because the
   obvious version was wrong in a way only LilyPond showed.
2. **Keep it formatted.** `every_generated_source_parses_cleanly_and_is_already_formatted` holds
   every generated file to `lilyparse::fmt` with and without builtins. If the formatter rewrites
   your construct, prefer a shape it leaves readable over a special case in either.
3. **Bless and read the diff.** `LILYFORGE_BLESS=1 cargo test -p lilyproject --all-features --test
   instrumentation_golden` rewrites `tests/instrumentation/*/expected/`; the diff against the
   review criteria of `PROJECT-GENERATION.md` §4 is what gets reviewed. The gated tests in the same
   file then compile every entry file of every fixture with the installed LilyPond.

A new specification key is a format change: add it with a `serde(default)` so version-1 files keep
reading, regenerate `docs/instrumentation-spec.schema.json` (`LILYFORGE_BLESS=1` on
`the_schema_document_is_the_model_s_own`), then `cargo xtask gen-schema` and `cargo xtask gen-ts` for
the bridge.

## The one thing every project-tree fixture teaches

`fixtures/projects/` (`fixtures/README.md` §8) holds whole directory trees, not single files, and
`lilyfixtures::projects::materialise_project` copies one into a fresh temporary directory the same
way `materialise` does for a single fixture. Opening the result is exactly the snippet at the top
of this page, with `TempTree::root()` as the path:

```rust
let fixture = lilyfixtures::projects::get("parts")?.expect("declared in the catalogue");
let tree = lilyfixtures::materialise_project(&fixture)?;
let root = VfsPath::new(tree.root())?;
// … Project::open(&root, &mut vfs, &opts, &token) …
```
