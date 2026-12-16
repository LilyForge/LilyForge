# The documentation service

> **Purpose**: what LilyPond documentation actually looks like on disk, how LilyForge finds it,
> and what the index over it does and does not contain.
> **Audience**: anyone changing documentation discovery, indexing or the documentation browser.
>
> **Code**: `lilytool::docs` and `lilybridge`'s `docs` domain.

---

## 1. Measured on a real documentation tree

Every number below was measured on the official `lilypond-2.26.0-documentation.tar.xz`
(179,313,360 bytes, from `gitlab.com/lilypond/lilypond/-/releases/v2.26.0`), unpacked on the macOS
development machine. Nothing here is inferred from what the manuals say about themselves.

### 1.1 The archive is a prefix overlay, not a self-contained bundle

It unpacks two trees meant to land on an installation prefix:

```text
share/doc/lilypond/html/     the HTML manuals, plus VERSION, index.html and input/regression
share/info/                  38 files: lilypond-{notation,learning,usage,…}.info and their
                             numbered continuations, plus a lilypond/ image subdirectory
```

There is no `share/info/dir` file, so the info tree is not self-describing: a reader has to know
the file names. This matters for discovery — see §2.3.

Two other layouts were checked:

| Installation | Documentation | How this was established |
|---|---|---|
| Homebrew `lilypond` 2.26.0 (macOS) | **none at all** — the Cellar holds `share/{emacs,lilypond,locale}` and nothing else | observed on the development machine |
| Debian `lilypond-doc` | `/usr/share/doc/lilypond/html/Documentation/` | the package's own file list on `packages.debian.org` |
| Official binary tarball `lilypond-<os>-<arch>[-full].tar.gz` | not included — the builder describes it as "a minimal version with only LilyPond and required files" | the release build scripts' own README |

The conclusion that governs documentation discovery: **an installed LilyPond usually does not carry
its documentation.** "No local manual, here is how to get one" is the common state on at least
macOS, not a rare fallback, and the same `share/doc/lilypond/html` + `share/info` pair is what both
a distribution package and a hand-unpacked tarball produce.

### 1.2 The HTML tree

`share/doc/lilypond/html/` holds a `VERSION` file whose entire content is `2.26.0`. That is the
version stamp the index uses; nothing has to parse a page to learn which release a tree describes.

`Documentation/` holds the manuals as directories, each manual also as a single
`<manual>-big-page.html`, each with translations named `<page>.<lang>.html`, and 256 two-hex-digit
directories holding the example images.

English pages and bytes, per manual, excluding translations:

| Manual | Pages | Bytes |
|---|---:|---:|
| `snippets` | 913 | 158,128,256 |
| `internals` | 1,564 | 95,828,476 |
| `notation` | 624 | 28,551,925 |
| `music-glossary` | 361 | 13,520,434 |
| `contributor` | 218 | 8,090,617 |
| `learning` | 175 | 6,675,250 |
| `usage` | 76 | 1,644,277 |
| `extending` | 75 | 1,574,847 |
| `web` | 41 | 854,090 |
| `essay` | 25 | 393,862 |
| `changes` | 13 | 242,921 |
| *the eleven `-big-page.html` files* | 11 | 24,203,631 |

14,697 HTML files in total including every translation; 4,102 English.

### 1.3 Not every page is a page

A large share of the per-node HTML files are **redirect stubs**: a texi2any header saying "This
file redirects to the location of a node or anchor" and a
`<meta http-equiv="Refresh" content="0; url=writing-pitches.html#absolute-octave-entry">`.

| Manual | English pages | of which stubs |
|---|---:|---:|
| `notation` | 624 | 405 |
| `internals` | 1,564 | 762 |
| `learning` | 175 | 0 |
| `usage` | 76 | 0 |

The split is per manual, not global: the Notation Reference groups subsections into one page per
section and stubs the rest, while the Learning Manual gives every node its own page. An indexer
that treats a stub as a document produces four hundred empty results for the Notation Reference
alone.

A stub is not noise, though. It is a **node-name → page + anchor map** that LilyPond generated, and
it is exactly what "open the documentation for the thing under the cursor" needs.

### 1.4 The manuals carry their own symbol index

Content pages carry the Texinfo index entries as anchors:

```html
<span id="index-_005cfixed"></span>
<span id="index-octave-changing-mark"></span>
```

Two encoding rules govern those anchors, and the second is what makes the first unambiguous:

- **a hyphen is a space** — `index-octave-changing-mark` is the entry "octave changing mark", and
  the node "Note names in other languages" anchors as `Note-names-in-other-languages`;
- **`_` followed by four lower-case hex digits is that code point**, which is how any character
  that is not a letter or digit is written — `_005c` `\`, `_0027` `'`, `_002c` `,`, `_0021` `!`,
  `_0025` `%`, and crucially `_002d` for a *literal* hyphen, as in
  `index-Arabic-semi_002dflat-symbol` for "Arabic semi-flat symbol".

Distinct `\command` index anchors, English pages:

| Manual | Distinct `\command` anchors |
|---|---:|
| `notation` | 928 |
| `learning` | 201 |
| `extending` | 9 |
| `usage` | 7 |

This is an authored map from a LilyPond command to the exact place in the manual that documents it —
not a heuristic, not a guess from a name. **Show Documentation for Symbol** resolves through it, and
reports ranked candidates when a symbol has several (`\RemoveEmptyStaves` and `\RemoveEmptyStaves-1`
are two anchors, in two places).

Sectioning is equally explicit: `<div class="section" id="writing-pitches">`,
`<div class="subsection" id="absolute-octave-entry">`, `<h3 class="section">`,
`<h4 class="subsection">`, and a `<title>` that names the section number, the section and the
manual: `1.1 Writing pitches (LilyPond Notation Reference)`.

### 1.5 What follows for the index

- **Not everything is indexed.** The indexed corpus — `learning`, `notation`, `usage`, `essay`,
  `extending`, `music-glossary`, `web`, `changes` — is 53,457,606 bytes across 1,390 English pages.
  `internals` is 96 MB and is *already* covered, version-matched, by the grob/property/context
  catalogue; it is a link target, not a full-text corpus. `contributor` documents LilyPond's own
  development. `snippets` is 158 MB, and most of that is per-page boilerplate rather than content —
  its images are external (`src="../8c/lily-e8ec9c7f.png"`), so text extraction shrinks it
  drastically.
- **The stub map and the content index are two different things**, built in one pass and stored
  separately.
- **The version comes from `VERSION`**, and a tree whose `VERSION` disagrees with the toolchain is
  labelled, never silently used as if it matched.
- **Four regions of a page are furniture, not content**, and all four had to be found before the
  index was worth searching: `<table class="nav_table">` and `<table class="menu">`, and the
  `<div id="tocframe">` sidebar — which carries the manual's entire heading list on 470 of the 875
  English pages of `learning`, `notation` and `usage` — plus `<div id="footer">` and
  `<div id="highlighting-settings">`. Those three ids and `main` are the complete set of
  `<div id=…>` values the indexed manuals use.

### 1.6 What the reader gets out of that corpus

`lilytool::docs::texinfo` reads all 1,390 English pages of the eight manuals in 1.0 s and finds:

| | |
|---|---:|
| pages with a title | 1,390 of 1,390 |
| sectioning `div`s | 1,349 — every one the corpus contains |
| distinct index terms | 3,917 |
| redirect stubs | 405 in `notation`, 0 in `learning` and `usage` |
| extracted text | 2.59 MB |

Those numbers are asserted, not restated:
`texinfo::tests::the_reader_holds_against_the_whole_real_corpus` fails if a future documentation
build changes the split, and checks on every page that no markup survived into the text.

The extracted-text figure is asserted as a **range**, 2–4 MB, because both edges are a defect that
happened. Above it means the sidebar table of contents is being indexed as section text again —
that put the total at 7.2 MB and made every Learning Manual page match every query about any of its
headings. Below it means prose is being discarded at a subheading again — `See also` and `Known
issues and warnings` are `<h4 class="subheading">` *inside* the section they belong to, and an
earlier version cleared the text buffer at every heading, which put the total at 215 KB and left
every section that has one with no text at all. Both were found by running
`lilyforge docs search polyphony` against the real manuals and reading the results, not by a test.

The markup check is written with markers that carry an attribute — `<span id=`, `<div class=`,
`<table class=`, `<a href=` — and not with bare tag names. The manuals legitimately discuss `<p>`,
`</p>`, `<lilypond>` and `<musicxmlfile>`, written escaped and correctly decoded;
`usage/music-fragment-options.html` failed an earlier version of the assertion for being right. No
escaped tag anywhere in the corpus carries an attribute.

### 1.7 What a section carries besides its text

Two more things a page holds are worth keeping per section, and both are as fixed in shape as the
rest of `texi2any`'s output:

- **Verbatim examples.** A `@lilypond[verbatim]` example is written as highlighted source in
  `<pre class="verbatim">`, followed by the engraved image linked to its `.ly` file. The source is
  what the documentation build itself compiled into that image, so it is real LilyPond and is what
  *Insert example* offers. The `.ly` file is not: it wraps the example in `lilypond-book`'s preamble
  and paper settings. A `<pre class="example">` is a fragment the prose discusses — a command line,
  half an expression — and is not an example to insert.
- **Internals Reference links.** A section's "See also" names the grobs, interfaces, contexts and
  engravers it concerns as `<a href="../internals/<page>.html">Name</a>`. The link text is the
  Internals Reference's own name for the thing, which is also the catalogue's.

Measured over the same 1,390 English pages:

| | |
|---|---:|
| verbatim examples | 1,682 |
| their source | 409 KiB |
| Internals Reference links, once per section | 516 |
| links to a *remote* Internals Reference (`lilypond.org/doc/v2.24/…`) | 2 — not recorded |

`texinfo::tests::the_reader_holds_against_the_whole_real_corpus` asserts the two counts and bounds
the example source at 300–600 KB, since much more would mean highlighting markup or page text was
being captured with it; it also checks that no `<span` survived into any example.

---

## 2. The index

### 2.1 One entry per section, not per file

`lilytool::docs::index` holds a `DocEntry` per **section**, addressed as `page#anchor`. §1.3 is the
reason: a per-file index would return four hundred empty results for the Notation Reference and
could not link to a subsection at all, because in that manual a subsection is an anchor inside a
grouped page rather than a page.

A redirect stub becomes an `Alias` — the node name the rest of the corpus links to — resolved to
the entry it points at. So `absolute-octave-entry.html`, which every other page treats as the
address of "Absolute octave entry", answers as the subsection it actually shows.

### 2.2 What it covers, and what it does not

Indexed: `learning`, `notation`, `usage`, `essay`, `extending`, `music-glossary`, `web`, `changes`.

Not indexed, each for a stated reason rather than for size alone:

| Left out | Why |
|---|---|
| `internals` | 96 MB, and already covered version-matched by the grob/property/context catalogue. A second full-text answer to the same question is a second answer that can disagree. |
| `contributor` | documents LilyPond's own development, not the writing of scores |
| `snippets` | 158 MB; belongs to the snippet library, which is where snippets are used |
| every translation | the index holds the English page. A query in another language finds nothing rather than something wrong. A real limitation, recorded as one. |
| `<manual>-big-page.html`, `<manual>_toc.html` | the same sections again, under another address |

### 2.3 Measured on the real tree

Built over the unpacked 2.26.0 documentation on the macOS development machine
(`index::tests::the_real_corpus_indexes_within_the_prompts_budget`):

| | Measured | Budget |
|---|---:|---:|
| entries (sections) | 1,349 | — |
| aliases (stubs) | 405 | — |
| distinct index terms | 3,913 | — |
| extracted text held | 2,588 KiB | — |
| build | 1.02 s | — |
| warm symbol lookup | **2.9 µs** | < 50 ms p95 |
| full-text search, 24 hits | **6.9 ms** | < 100 ms p95 |

**Size limits** (`index::IndexLimits::DEFAULT`), set from those figures and the largest English
page, `notation/index-of-commands-and-concepts.html` at 1,257,142 bytes:

| Limit | Value | What happens past it |
|---|---:|---|
| one page | 8 MiB | the page is skipped unread, as an unreadable one is, with a `warn` |
| entries | 12,000 | the rest of the tree is not read; the index holds what was, with a `warn` |
| extracted text | 64 MiB | the same |
| a cache entry (§3) | 128 MiB | discarded unread, as a corrupt entry is |

Each is several times the real tree, so a larger release fits; a tree that reaches one is not
LilyPond's manuals, and is bounded rather than read whole. `index::tests::a_page_over_the_size_limit_is_skipped_unread`,
`index::tests::indexing_stops_at_the_entry_and_text_limits` and
`cache::tests::an_entry_over_the_size_limit_is_discarded_unread` hold them.

The full-text figure is what justifies the design: a case-insensitive scan over 2.6 MB of extracted
text answers in a fifteenth of the budget, so the index is a `Vec` and a `BTreeMap` rather than an
inverted index that would have to be built, versioned, invalidated and debugged. If a future
corpus makes that false, this test says so.

Ranking is the same shape as the grob/property/context catalogue's: an index term the manual's
author wrote outranks a term matched by prefix, which outranks a section title, which outranks the
body text. A hit carries the term that matched, so a result list can say *why* a section is in it.

### 2.4 Finding a section by its address, and within one page

`DocumentationIndex::locate(page, anchor)` is how a hit, a history entry or a link becomes a section
again: the exact `page#anchor`; the page's first section when the anchor is empty or names no section
(an index anchor, say); and, for a redirect stub's page, the section the stub points at — so
`notation/accidentals.html` answers as `notation/writing-pitches.html#accidentals`. A page the index
does not cover, an Internals Reference page among them, locates nothing rather than something near.

`DocQuery::page` confines a search to one page's sections. That is in-page find, and the section is
its granularity on purpose: the page is framed from another origin under a policy that runs no
script (§4.2), so the panel cannot search the rendered document itself — it asks the index which
sections of that page match and jumps to one.

A manual's table of contents is not rebuilt from the index. The index holds sections in the order a
directory lists its files, which is not reading order; `texi2any` already writes the table as
`<manual>/<manual>_toc.html` for eight of the nine manuals, and the Music Glossary's `index.html`
top node is the nearest it has. `index::contents_page` names whichever exists.

### 2.5 LilyForge's own manual, as a second corpus

LilyForge's own documentation is a separately labelled corpus, and **Open LilyForge Manual** opens
it. Both are `lilytool::docs::manual`, behind the crate's `manual` feature.

It is **embedded**, not discovered. LilyPond's manuals belong to an installation and are usually
absent; this manual describes the running build and is present on every machine — including the
one with no LilyPond documentation at all. The chapters `docs/book/src/SUMMARY.md` lists are
compiled into the binary; a test fails when the summary and the embedded list disagree.

It is **rendered here**, not framed from `mdbook build`. That output is a website whose sidebar,
theme and search are scripts, and every documentation page is served under `default-src 'none'`.
The chapters are rendered with `pulldown-cmark` — the parser `mdbook` uses — into pages whose
navigation is plain links: a table of contents grouped by the summary's parts, and previous/next.
Three things change on the way:

| | |
|---|---|
| Heading anchors | generated as `mdbook` generates them — lower-cased, spaces as hyphens, punctuation dropped, repeats numbered — so a link the authors wrote against the published book lands. Compared page by page against `mdbook` 0.5.4's output for all 42 chapters: no difference. |
| Links | `snippets.md#quick-insert` becomes `snippets.html#quick-insert`. A link to a website, or out of the book's sources to a repository file such as `docs/SNIPPETS.md`, is **shown with its address rather than followed**, so nothing navigates the IDE's frame off the manual. A test walks every link of every page and fails on one that names a missing page or anchor. |
| Raw HTML | shown as the text it is. |

Each heading starts one `DocEntry` labelled `lilyforge`, with a fenced `lilypond` code block as its
example. Search uses the same ranking function as LilyPond's index, not a second one. Measured in a
release build: 42 pages, 250 sections, 324 KiB of rendered HTML, rendered in **6.1 ms** on first use
and then held for the process.

**How the two corpora meet.** Every hit carries `corpus`. A search naming no manual answers from both,
LilyPond's first at equal match strength — a documentation search in a LilyPond IDE is most often a
LilyPond question. Naming a manual, or passing `corpus`, confines it; *Show Documentation for
Symbol* resolves through LilyPond's index terms only, and its ranked fallback is confined to
LilyPond's manuals, since LilyForge's manual is not a candidate for what `\partCombine` means. The
CLI keeps a search that names no manual on LilyPond's manuals, so its exit `9` still means that this
machine has none; `--manual lilyforge` reads the embedded one with no installation.

---

## 3. The cache

Rebuilding costs 1.02 s and reads 985 files, which is not a price to pay every time an editor
starts. A built index is written beside the capability cache — `serde_json`, atomic, versioned,
keyed by a hash of the root path, the same arrangement `lilytool::cache` already uses, so this
crate has one cache format rather than two.

Measured on the real tree:

| | Measured |
|---|---:|
| fingerprint (is the cache still valid?) | **0.86 ms** |
| build from source | 1.02 s |
| write the entry | 82 ms |
| restore the entry | **6.3 ms** |
| entry on disk | 2,974 KiB |

Restoring is 160× cheaper than rebuilding, and deciding whether to is 1,200× cheaper again.

### 3.1 What the fingerprint sees, and what it does not

Ten `metadata` calls: the `VERSION` file's size, the release the root states, and each indexed
manual directory's modification time. Adding or removing a page updates that time on every
supported platform.

It does **not** see a page edited in place with no file added or removed. That is written down
rather than hidden: a documentation tree is produced by unpacking an archive or by a package
manager, not by editing, and the alternatives — stat-ing 1,390 files, or hashing 53 MB — cost more
than they can save. Listing the eight manual directories to count pages was the first design and
was measured at 99 ms, most of a cold start's documentation budget spent to learn what the
directory's modification time already said; the count survives only as the fallback for a platform
that reports no modification time at all.

An entry that does not parse, one from another format version and one whose stored fingerprint
disagrees are all misses, and all three are **removed** rather than left to be met again on every
start.

### 3.2 The format version covers the extractor, not only the format

An entry is a cached **extraction**, not a cached file. When what the reader extracts changes, every
existing entry is wrong even though the tree it describes has not changed and its fingerprint still
matches — so `CACHE_FORMAT_VERSION` is bumped for a change to the *content* of an entry as well as
to its shape, and it carries a note per version saying what changed. Both extraction fixes above
were first observed as a search that kept returning the old, wrong results after the fix had
landed; the cache is why.

---

## 4. Serving a page to the browser

There are two ways to render the manuals: local HTML under a restrictive CSP, or a structured
renderer. LilyForge renders the HTML, and the reason is what the manuals are made of — a page of the
Notation Reference is short prose plus `<img src="../8c/lily-e8ec9c7f.png">`, the *engraved*
example. A structured renderer still has to serve those images, so it does not avoid the protocol:
it pays for it and reimplements Texinfo as well. The contextual surfaces — hover, completion detail,
a link from a diagnostic — cannot show a frame anyway, and they are served by the index's extracted
text, which already exists.

### 4.1 A second scheme, addressed by path

`lilyforge-artifact://` takes an **opaque handle**, because the frontend must never name a path to
a native action. A manual cannot work that way: its pages link to each other and to their images
with ordinary relative URLs, which a webview resolves itself before asking for them.

`lilyforge-docs://` therefore takes a path — and keeps the invariant by never letting the webview
name the **root**. The root is whichever tree the session has open, chosen by the backend and
recorded by `ShellState::set_documentation_root`. Every request is resolved inside it by
`lilytool::docs::serve::resolve`, which refuses in three ways before any file is read:

| Refusal | What it stops |
|---|---|
| `NotARelativeLink` | a `..` component, a Windows drive letter, a UNC prefix |
| `OutsideTheRoot` | a symbolic link inside the tree pointing out of it — checked after resolution, against the *canonical* root |
| `NotServable` | anything that is not `.html`, `.css`, `.png`, `.jpg`, `.svg`, `.woff` or `.woff2` |

The third rule is what makes the first two worth having: without it, "inside the root" would still
hand a webview whatever the user happened to unpack there. The PDFs beside each manual are
deliberately out.

A leading `/` is stripped, so an absolute-looking request such as `/etc/hosts.html` resolves
*inside the documentation root* — where there is no such file — rather than at the machine's own
`/etc`. Every refusal and every read failure is the same 404: a webview learning which of its
guesses was closer is a webview being told about a filesystem it cannot see.

### 4.2 The policy the page itself is served under

The manuals are a separate origin from the shell, so the application's own CSP does not constrain
them. Each response carries its own:

```text
default-src 'none'; img-src 'self'; style-src 'self' 'unsafe-inline'; font-src 'self';
form-action 'none'; base-uri 'none'; frame-ancestors *
```

Three narrow additions to nothing: the manual's stylesheets, its engraved images, and the inline
`<style>` block `texi2any` writes into every page. Everything else is refused — including the one
executable thing the manuals contain, a small syntax-highlighting `<script>` that reads
`localStorage`. Losing it costs the highlighting toggle and nothing else, and no script from a
directory the user chose runs inside the application. `X-Content-Type-Options: nosniff` accompanies
it, because the media type is decided by this application from the file's extension and must not be
re-guessed by the engine.

---

### 4.3 LilyForge's manual on the same scheme

A request under `/LilyForge/` is answered from the embedded manual, from memory: the rendered page,
its contents page, or its one stylesheet, and `None` — the same empty 404 — for anything else. There
is no path to resolve and nothing a request could climb out of; `/LilyForge/../Documentation/…`,
a `.md` name and `/LilyForgeX/` are all 404s, pinned by the desktop crate's protocol test. It needs no
documentation root, and it is served under exactly the policy of §4.2: the embedded manual is no more
trusted than a directory on disk, and needs nothing that policy refuses.

---

## 5. Contextual authoring help

Contextual help does not add a second documentation API. `lilyls` classifies the parsed token
against the builtin database selected for the document's declared `\\version`, then emits one opaque
local target:

```text
lilyforge-help://docs/symbol/<command>
lilyforge-help://catalog/<grob|property|interface|context>/<name>
```

The URI contains no filesystem path, HTML and no remote origin. It is a routing contract: the
desktop client resolves a documentation symbol through the installed manual index, or opens an
exact entry through the existing version-labelled catalogue. Other LSP clients may register the
same scheme or ignore the link without losing the underlying hover, completion or diagnostic.

The same target is represented as validated JSON in `Diagnostic.data` and as the argument to the
client command `lilyforge.openHelp`. That gives the Problems panel and code actions a structured
destination without parsing diagnostic prose. The frontend accepts only the two shapes above and
the four closed catalogue kinds; malformed percent escapes, incomplete paths, arbitrary schemes
and unknown kinds are refused before a store sees them.

The surfaces deliberately divide responsibility:

| Surface | Contextual content |
|---|---|
| Hover | Existing concise builtin description, full-reference link, database release |
| Completion | Signature/type, database release, full-reference link; no copied manual passage |
| Signature help | Argument predicates, active argument, database release, full-reference link |
| Problems / code action | Structured target for the diagnostic token; no guessed generic page |
| Grob Inspector / Property Viewer | Exact catalogue kind and canonical name |

An unknown backslash command may be sent to manual search, but that target does not claim the
command exists. Exact symbol resolution runs first; if the manuals have no authored anchor, the
documentation store uses ranked local search and opens only a single unambiguous result. Zero or
several results stay visible for the reader to decide.

---

## 6. The browser

The browser's surface, and what it is built from. Each control is a projection of something above;
none reads the framed page.

| Control | Built on |
|---|---|
| Search, with a **Manual** selector that includes LilyForge's manual | `docs/search` over both corpora (§2.5) |
| **Show Documentation for Symbol** (`F1`), from the word under the caret or a one-line selection | `docs/symbol`; several places are listed as candidates, never opened as a guess |
| **Contents** | `docs/status`' `manuals`, each with its `contents-page` (§2.4) |
| Release chip, and a **root selector** when more than one HTML tree was found | `docs/status`' `open-root`; `docs/select-root` answers with the root actually opened, so a choice that is no longer found is not shown as open |
| **Find in this page** | `docs/search` with `page` and `corpus` (§2.4) |
| **Examples** — Copy, and **Insert at cursor** | `docs/section`' `examples` (§1.7). Insertion replaces the selection with one `executeEdits` between two undo stops, so one undo removes it; it deliberately bypasses Monaco's snippet controller, which would read a literal `$` in LilyPond source as a placeholder. Offered only while an editable editor is active. |
| **Internals Reference** links | `docs/section`' `references`, each resolved against the catalogue **for the release the manual describes** into every kind holding exactly that name. One the catalogue holds opens its entry; one it does not — `Accidental_engraver` — opens its Internals Reference page in the frame. When the build embeds no catalogue for that release, the nearest is used and the panel says so. |
| **Open Grob/Property/Context Reference** | the catalogue panel, which is that reference, version-matched |
| **Search the manuals**, on a catalogue entry | a ranked `docs/search` for the entry's name. Not a resolved page: the manuals index commands, not grob or property names, so choosing one section that mentions `NoteHead` would be a guess |
| **Open LilyForge Manual** | the embedded manual's contents page (§2.5) |

Back and Forward move between the places the panel opened, not between links followed inside the
frame, which is another origin the panel cannot observe. When the reader moves on, whatever was
fetched about the previous place — its section, its find results — is dropped if it arrives late,
rather than shown against the wrong page.

What no automated test proves, and a person sees: that WebKit, WebKitGTK and WebView2 render a
framed page with its engraved example and its stylesheet. Desktop qualification proved that
each engine frames the scheme and loads the page; rendering is the public beta's pass.