# User guide

What LilyForge does, feature by feature, as it behaves today. Everything here is real: if a
capability is limited by what LilyPond can be made to report, the chapter says where the limit is
rather than describing the feature it would like to be.

There is no installed application yet — [Getting started](../getting-started.md) explains how to
run the IDE, the command line and the language server from a source checkout.

| Chapter | What it covers |
|---|---|
| [Editing](editing.md) | Opening a project, the workbench, completion, diagnostics, navigation, refactoring, snippets |
| [Building and preview](building.md) | Compiling, the queue, Output and Problems, the score preview, point-and-click |
| [LilyPond, build targets and project settings](toolchains-and-targets.md) | The Toolchain Manager, *Why this LilyPond?*, build targets and profiles, the manifest editor, the first-run route |
| [Artifacts](artifacts.md) | What your builds produced, its provenance, and what you can do with it |
| [Finding your way around](navigating.md) | Quick Open, workspace symbols, the outline, the include tree, breadcrumbs, back/forward, the catalog |
| [Grob Inspector](grob-inspector.md) | Selecting a graphical object, its detail view, the geometry overlay |
| [Inspect a slur](inspection-tour.md) | A small project, from grob selection and provenance to a verified scoped change and one undo |
| [Property Provenance](property-provenance.md) | Which override, tweak, set or callback produced a value, with its evidence |
| [Override Generator](override-generator.md) | Turning a wanted change into minimal, scoped, verified LilyPond |
| [Collision and spacing debugger](debugger.md) | Collisions, spacing and breaks, the Scheme console, explanations |
| [Search, metadata and project tools](search-and-metadata.md) | Workspace search and replace, the Metadata Explorer, the new-project wizard |
| [Accessibility, themes and languages](accessibility.md) | Keyboard use, screen readers, contrast, reduced motion, `en`/`it` |
| [Themes and the theme builder](themes.md) | Making a theme in the browser, installing it, updating it |
| [The command line](command-line.md) | Every capability, headless, with `--json` and real exit codes |
| [Using LilyForge from another editor](editors.md) | `lilyls-server` in Neovim, Helix, Emacs, VS Code, Kate |

## Two things worth knowing before anything else

**Nothing is computed in the interface.** Every value the IDE shows — a geometry overlay, a
provenance chain, a collision, a proposed override — was computed in Rust and handed to the
frontend as data. The consequence for you is that the IDE and the `lilyforge` command can never
disagree about your score, and that anything you can do in one you can do in the other.

**An unknown answer is shown as unknown.** LilyPond does not expose everything about its own
layout, and where the collected evidence does not support a conclusion, LilyForge labels the result
*unresolved*, *partial*, *unsupported* or *unavailable* — with whatever partial evidence exists —
instead of guessing. A plausible-sounding invented cause would be the most damaging thing this
software could do, so it does not do it. The vocabulary is consistent everywhere it appears, and
[Accessibility, themes and languages](accessibility.md) describes how it is presented without
relying on colour.
