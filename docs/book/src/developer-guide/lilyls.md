# `lilyls`: the language server core, and the fake-client pattern

This is the crate where the parse side (`lilyparse`) and the build side (`lilybuild`) finally meet:
`LanguageServer` negotiates an LSP session, keeps `lilycore::vfs::Vfs`'s overlay in sync with an
editor, wires `lilyparse::db::AnalysisHost` to a real project, and merges what `lilyparse` knows
without compiling with what `lilybuild` last actually compiled.

`docs/ARCHITECTURE.md` §5.1 walks the whole keystroke-to-diagnostic path clause by clause; this
page is the orientation for working on the crate that implements most of it.

---

## The fake-client pattern

`lilyls` has no transport. `apps/lilyls-server` adds one (stdio), but this crate's own test suite
never touches a process, a socket, or JSON-RPC framing — it calls `LanguageServer`'s methods
directly, with `lsp_types` values built by hand:

```rust
use lilycore::vfs::Vfs;
use lilyls::{LanguageServer, ServerConfig};

let (vfs, fs) = Vfs::in_memory();
fs.insert_str(
    lilycore::vfs::VfsPath::new("/score.ly").unwrap(),
    "\\version \"2.24.0\"\n{ c'4 d'4 e'4 f'4 }\n",
);

let mut server = LanguageServer::new(vfs, ServerConfig::default());
server.initialize(lilyls::test_support::fake_initialize_params()).unwrap();
server.initialized();
```

This works because every `LanguageServer` method takes and returns plain values — `lsp_types`
structs in, `lsp_types` structs (or `Option<...>`) out — with no assumption about how a request
arrived. `crate::test_support` (behind `#[doc(hidden)]`, not part of the public API) builds the
common request shapes so tests and the crate's own doctest do not each hand-roll the same
boilerplate; a real client builds these values from the wire instead.

Two consequences worth knowing before you add a test:

- **Most scenarios belong in `tests/fake_client.rs`**, calling only the public API. That is the
  crate's real acceptance surface, and it is what proves, without any transport, that a real client
  sees correct behaviour. See [`lilyls-server`](lilyls-server.md) for the over-the-wire layer that
  now sits on top of it.
- **A handful of scenarios need a real, `Vfs`-issued `FileId`** — proving the diagnostic-dedup
  ordering choice end to end, for instance, requires constructing a `lilybuild::BuildOutcome` whose
  diagnostics carry the *same* `FileId` a real build would have used, and there is no public way to
  ask `LanguageServer` "what `FileId` did you give this URI?" (deliberately — see below). Tests
  like this live inside the crate, in the relevant module's own `#[cfg(test)]` block, with access
  to `LanguageServer`'s private fields.

## Wiring `AnalysisHost` to a real project

`lilyparse::db::AnalysisHost` and `Snapshot` are built against two rules: nothing inside the query
engine ever touches the filesystem, and `\include` resolution is supplied by the caller, never
looked up by the host itself —

```rust,ignore
pub fn set_include_resolution(&mut self, file: FileId, site: usize, target: Option<FileId>);
```

— where `site` is not a byte offset or a span. It is the position of an `\include` directive
within `lilyparse::directives::scan_directives(file).includes`, in source order: the *n*-th
`\include` the parser found in that file.

`lilyproject::include::CstScanner` builds a project file's own scanned include list one-for-one from
that same `scan_directives` call, so the position of a site within `ProjectFile.scan.includes` *is*
the correct `site` index — `lilyls::analysis` does not recompute anything; it reads `lilyproject`'s
already-resolved `IncludeGraph` and translates each edge into one `set_include_resolution` call:

```rust,ignore
for (site, include_site) in scan.includes.iter().enumerate() {
    let target = resolved
        .iter()
        .find(|edge| edge.site.spelling == include_site.spelling && edge.site.span == include_site.span)
        .and_then(|edge| index.vfs_file_id(edge.to, vfs));
    host.set_include_resolution(file_id, site, target);
}
```

**The trap this page exists to name**: `AnalysisHost` only knows a file's *text* once told, via
`set_file_text` — same rule, same reason. A file `\include`d by an open document but never itself
opened as an editor tab is invisible to `AnalysisHost` unless something calls `set_file_text` for
it too. `lilyls::analysis` does this for every file `lilyproject`'s project scan discovers, not
only the ones a client has opened — skip it, and `Snapshot::compilation_unit_closure` and
`Snapshot::index` come back `None` the moment they try to reach that file, silently, with no error
to explain why. (This is not a hypothetical: the `parts`-fixture test in `tests/fake_client.rs` — a
`\score` file `\include`ing a shared `lib/music.ily` it never opens directly — caught exactly this
during this crate's own development.)

## Opening a project with its include graph populated

`lilyproject::model::Workspace::add_project` hardcodes `OpenOptions::default()`
(`scan_content: false`) — a deliberately cheap default for a caller that only wants a file listing.
`lilyls` needs the include graph, so it calls the additive method that exists for it instead:

```rust,ignore
let opts = lilyproject::model::OpenOptions { scan_content: true, ..Default::default() };
workspace.add_project_with_options(&root, &opts, &token)?;
```

See `crates/lilyproject/CHANGELOG.md` for the other two additive methods this needed
(`project_and_vfs_mut`, for the split borrow of a project and the shared `Vfs` that resolving a
`ProjectFileId` to a `FileId` requires).
