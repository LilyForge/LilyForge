# Diagnostics — the `LP00xx` catalogue

> **Purpose**: the reference for every static diagnostic `lilyparse` raises: what each code means,
> its severity, whether it carries a suggested fix, and the rationale behind codes that are shared
> across several kinds of problem. **Audience**: anyone reading a diagnostic in an editor or in
> `lilyforge check --json` output, and anyone adding a code to this catalogue.

Companion to [PROJECTS.md](PROJECTS.md) §9, which is the identical reference for `lilyproject`'s own
`LF00xx` catalogue (the two share `lilycore::diagnostic`'s type, never its number space — see that
document for why `lilyproject`'s prefix is `LF`, not `PJ`).

---

## 0. The standing rule

**Every code is a `const lilycore::diagnostic::DiagnosticCode`, in
`crates/lilyparse/src/diagnostics/catalogue.rs`, never assembled from a string at run time.** A
change that adds a diagnostic adds:

1. the `const` in `catalogue.rs`, with the next free number;
2. its conversion function in `crates/lilyparse/src/diagnostics/convert.rs` — a **pure** function
   from an already-computed fact to a `lilycore::diagnostic::Diagnostic`, per that module's own
   documentation;
3. a row in the table below;
4. at least one test asserting the exact code, severity, message content and suggested fix (where
   one exists).

`LP0001` is fixed, not chosen: `lilycore::diagnostic::DiagnosticCode`'s own doctest already names it
"missing `\version`", reserved by `lilycore` before this crate's catalogue existed. Every other code
starts from `LP0002`; none is ever renumbered or reused for a different meaning
(`docs/GLOSSARY.md`).

---

## 1. The catalogue

| Code | Severity | Meaning | Suggested fix |
|---|---|---|---|
| `LP0001` | Warning | No `\version` statement. | Machine-applicable: inserts `\version "<newest embedded version>"`. |
| `LP0002` | Error | A syntax problem `crate::parser`'s recovery noticed. See §2. | None. |
| `LP0003` | Information | The declared `\version` predates the newest LilyPond release this build's embedded `BuiltinDb` knows about. | None (see §3 for why not). |
| `LP0004` | Error | A note-mode word did not resolve to a pitch under the active `\language`'s table. | None — a bounded, ranked edit-distance suggestion in the message only (§5). |
| `LP0005` | Error | An unrecognised grob, grob property, interface, context, markup command, or music function name. See §4. | None — a bounded, ranked edit-distance suggestion in the message only (§5). |
| `LP0006` | Warning | An `\override`/`\once`/`\set`/`\revert` whose explicit `Context.Grob.property` (or `Context.property`) form names a context that is not reachable from where it was issued. See §6. | None. |
| `LP0007` | Error | A zero-argument bare command word (`\foo`) that resolves neither to a definition in the compilation unit's `crate::index::Index` nor to a builtin music function. | None — a bounded, ranked edit-distance suggestion against the compilation unit's own definitions only (§5). |

`PJ`/`LF3002` (`lilyproject`'s unresolved-`\include` diagnostic) is documented in
[PROJECTS.md](PROJECTS.md) §9, not repeated here — it is raised by a different crate, under a
different `CodeProducer`, and this document's own scope is `lilyparse`'s `LP` namespace.

---

## 2. `LP0002` — why every `SyntaxError` shares one code

The rule is one code per *class* of syntax problem, and no finer categories than the parser itself
tracks. `crate::parser::SyntaxError` is checked against that literally: `crate::parser::recovery`'s
own documentation names **two** recovery *shapes* — token-level forgiving (`error_wrap_one`,
wrapping one bad token in an `ErrorNode`) and construct-level silent (`unclosed`, closing an
unclosed sequence early) — but both produce the *identical*
`SyntaxError { range, message, expected }` shape, with no field distinguishing which shape produced
a given instance. Recovering a taxonomy from `message`'s prose would be exactly the
invented-finer-category mistake the rule excludes — a wording change in `crate::parser::recovery`
would silently reclassify diagnostics nobody asked it to reclassify. So `LP0002` is the one code for
every `SyntaxError`, matching the type's own flat shape; the message and span come from the
`SyntaxError` verbatim.

---

## 3. `LP0003` — why there is no `SuggestedFix`

This diagnostic points at `lilyforge convert`, but a `lilycore::diagnostic::SuggestedFix` is a set
of text **edits** (`SuggestedFix::edits`), and there is no edit that honestly represents "run an
external command" — fabricating one with an empty or no-op edit just to populate the field would
give `lilyls` a code action it could not actually apply. The message names `lilyforge convert` in
prose instead.

Severity is `Information`, not `Warning`: an outdated `\version` is not "probably wrong" in
`lilycore::diagnostic::Severity`'s own documented sense — the file most likely still compiles
exactly as its author intended — it is simply behind what this build could upgrade it to.

---

## 4. `LP0005` — one shared code, six kinds

Either "one code per kind" or "one shared code with a `kind` discriminant" would serve for unknown
grob/grob-property/interface/context/markup-command/music-function names. This catalogue uses the
shared form, `LP0005` plus `crate::diagnostics::NameKind`: the kinds share one message shape
("unknown *kind* `name`, did you mean …") and one suggestion mechanism (edit distance against the
appropriate `crate::builtins::BuiltinDb` table), so six near-identical codes would not help a
consumer that already branches on `kind` for anything that matters — filtering, grouping, wording —
while doubling the catalogue for no distinction a user reading this document, or a script matching
on a code, would actually use.

`NameKind::Grob` covers **both** a grob type name and a grob interface name: neither is
syntactically distinguishable from the other at an `\override`'s leading path segment, so both
`BuiltinDb::grob` and `BuiltinDb::interface` are checked before this code is raised for that
position (`crate::diagnostics::convert::unknown_override_name_diagnostics`).

---

## 5. Edit-distance suggestions, bounded

Every suggestion (`LP0004`, `LP0005`, `LP0007`) goes through `crate::diagnostics::suggest`:
Levenshtein distance (`strsim`, see `docs/DEPENDENCIES.md` §3.18 for why plain Levenshtein over
Damerau-Levenshtein or Jaro-Winkler), bounded to at most half the word's own character count
(never zero, so a one- or two-character word does not make everything "close"), and capped at
**two** results, nearest first. Context's own rule: "a diagnostic offering ten equally-plausible
misspellings is not more helpful than one."

`LP0007`'s suggestion pool is deliberately narrower than `LP0004`/`LP0005`'s: only the compilation
unit's own `crate::index::Index::definitions`, never `BuiltinDb` — "a typo'd variable name is not a
builtin-name problem".

---

## 6. `LP0006` — the mis-scoped-override check, precisely

`docs/GLOSSARY.md`'s `\override` entry names this the most common source of an override that
appears to do nothing: "an override issued in `Voice` does not affect grobs created in `Staff`."
Only the explicit **`Context.Grob.property`** (or, for `\set`, `Context.property`) form is
checked — `crate::semantic::OverrideSite::property_path.len() >= 2`, per
`crate::semantic::overrides::split_path`'s own shape, where the site's `grob` field is therefore
the *requested context*, not a grob name at all in this form.

The bare `Grob.property` form (`property_path.len() == 1`) carries no context redirect to check
and is never flagged: `crate::builtins::schema::ContextDefinition` records no grob-to-context
association, so "does this context actually create this grob" is not data this crate has — only
"is the *requested* context reachable at all" is, which is exactly what this check answers, via
`crate::semantic::ContextTree`'s ancestor chain from the issuing site.

Returns no diagnostic when: the site is a `\tweak` (attaches to one event, not a context); the path
carries no context redirect; the site sits at the top level with no enclosing explicit
`\new`/`\context` for `ContextTree` to check ancestry against, so it cannot determine one; or the
requested context *is* reachable, as the issuing context itself or one of its ancestors.

---

## 7. Related documents

- [GLOSSARY.md](GLOSSARY.md) — the vocabulary these messages use (`\override`'s scoping rule,
  `moment`, `grob interface`).
- [CONFORMANCE.md](CONFORMANCE.md) — several `LP0005`/`LP0004` cases are exactly the fixtures where
  lilyparse and real LilyPond agree to disagree about *when* a problem is reported (a parse-time
  rejection for LilyPond, a semantic diagnostic here) — see that document's §3.
- [PROJECTS.md](PROJECTS.md) §9 — `lilyproject`'s own `LF00xx` catalogue, including `LF3002` for an
  unresolved `\include`, the one deferred fact that is not `lilyparse`'s diagnostic to raise.
- [CLI.md](CLI.md) §4.9 — `lilyforge check`, which runs this whole catalogue over a project.
- `crates/lilyparse/src/diagnostics/` — the implementation: `catalogue.rs` (the codes),
  `convert.rs` (the conversions), `analyze.rs` (`analyze_file`, the one entry point that drives the
  whole pipeline over a file).
