# LilyPond, build targets and project settings

Which LilyPond engraves your score, what "build" means when a project has a full score and eight
parts, and where the answers to both are written down.

## The Toolchain Manager

LilyForge engraves with a LilyPond you already have. It never downloads, installs, updates or
removes one — the Toolchain Manager manages *references* to installations, and that is the whole of
what it does.

Open it with `Toolchain: Manage LilyPond Installations…`, from the LilyPond indicator in the status
bar, from the Build panel's toolchain control, from the empty state you get with no LilyPond, or
from the first-run route. All five open the same dialog; there is no partial version of it.

It shows:

- **what was found**, with each installation's version, its executable, the label you gave it, when
  it was last validated and whether its capabilities are complete;
- **what was refused, and why** — the answer to *why isn't my LilyPond detected?* A binary that is
  not LilyPond, a directory with nothing inside it, a version below the minimum: each is listed with
  the reason, rather than silently absent;
- **bindings that resolved to nothing** — a path you named that is not there any more. This is a
  different thing from having no LilyPond, and it is shown as a different thing.

You can **add** an installation by pointing at it, **label** it, and **forget** it. Forgetting is
forgetting: nothing on disk is touched. A registration outlives its binary, so an installation you
have since moved or uninstalled stays in the list — with the name you gave it — until you remove it.

Registration recognises aliases. If you point at `/usr/local/bin/lilypond` and that is a symlink to
an installation you already registered, it is the same installation, not a second one; the dialog
still shows the path you actually typed.

### Why this LilyPond?

The one question a machine with two or three LilyPonds actually raises. `Toolchain: Why This
LilyPond?` shows every layer that could have decided, in precedence order, what each one asked for,
and which one won:

1. a per-build override, if the current build set one;
2. the session's own choice;
3. the build target's binding;
4. the workspace's binding (`lilyforge.toml`'s directory);
5. your user-level binding.

Layers that said nothing are listed too, saying so. A layer that named something unresolvable is
listed as unresolvable rather than skipped — that is the difference between "you have no LilyPond"
and "the one you pinned is not there", and it is the whole reason the layer list is shown.

Below the layers, the version verdict and any capability shortfall are kept as **two separate
facts**: an installation older or newer than your manifest asks for is a version question, and a
missing capability is a different one. Only the version decides which installation is used.

The headless equivalent is `lilyforge toolchain resolve`, which reports the same chain.

## Build targets

A **build target** is an entry point plus a profile, and — where your manifest says so — an output
role. `score.ly::draft` is a target; so is `parts/cello.ly::print`.

The status bar names the active target and its build state. The Build panel selects it, and
`Build: Build Current Target` builds it. `Build: Build All Targets` builds every available one; the
existing scheduler bounds the concurrency, so this is not a second way of running builds, only a way
of asking for several.

The preview follows the active target. **Pin** it (`Preview: Pin to Current Target`) to keep the
full score on screen while you build a part — without pinning, whichever build finished last would
replace what you are looking at.

A target that cannot be built says why — a missing entry file, a profile the project does not
declare — rather than failing when you press Start.

`lilyforge target list` prints the same set, and `lilyforge build --target <ID>` builds one.

## Project settings

`Project: Edit lilyforge.toml…` opens a form over your manifest: the project's name and metadata,
its entry points with their display names and output roles, which one is the default, the LilyPond
requirement, include paths, build profiles with their formats and `-d` options, and what to exclude.

**The form never rewrites your file.** It edits the values it read and merges them back through a
TOML editor that preserves your document: comments, key order and keys a newer LilyForge might have
written all survive. Reading a manifest and saving it without changing anything produces the same
file, byte for byte.

Before you save, the form tells you:

- whether there is a `lilyforge.toml` at all yet, or whether these are LilyForge's defaults for the
  directory;
- whether the file was written by a newer LilyForge, in which case keys this build does not
  understand are preserved rather than interpreted;
- whether something you changed needs a newer manifest format, and which — older LilyForge builds
  would stop reading the file after such a save;
- any problem the manifest already has;
- whether the LilyPond requirement you typed is satisfied by the installation this project actually
  resolves to.

**Edit as TOML** opens `lilyforge.toml` in the editor. It is an ordinary file, so the file watcher,
the external-change conflict prompt and undo are the ones you already know. If the file changes on
disk while the form is open, saving is refused and you re-read — the same rule, from the other side.

## The first-run route

With no LilyPond and no project, LilyForge offers a short guided route once: find LilyPond, open or
create a project, check the entry points, choose what to build with, run the first build. Each step
is an ordinary command, so nothing there is a place you can only get to through the route, and
dismissing it is permanent. `Help: Getting Started` brings it back, at the step you left it on.

You can decline the LilyPond step and continue anyway. Editing, navigation, the outline, the
include tree and search all work without one; only building does not.

**Inspect a slur** opens an offline [worked example](inspection-tour.md): select a slur, trace its
thickness, verify a scoped override and undo it. **Help: Inspect a Slur** opens the same chapter
from the Command Palette at any time.
