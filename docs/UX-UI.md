# UX/UI

> **Written 18–19 August 2026.** Figures and findings are those of that date.

> **Purpose**: the normative record of the workbench consolidation — what the running
> application looked like before this work, what was found wrong with it, and the information
> architecture, design-token, and semantic-vocabulary rules the consolidated workbench now follows.
> **Audience**: anyone changing `apps/lilyforge`'s shell, design system, or panel set.

---

## 1. Audit — the running application before the consolidation

Conducted against the real dev server (`npm run dev`, Vite on `:1420`) across `1280×800`,
`1440×900` and `1920×1080`, all three themes, and — for states unreachable without a real
project/build — the Playwright harness fixtures §7 describes. Findings are recorded with the exact
file/line evidence found; none is an aesthetic opinion.

### 1.1 No discovery/focus mechanism beyond Dockview's own tabs

`shell/panels/PanelHost.tsx` had no panel-metadata registry at all: titles, positions and
components were inlined imperatively in a 96-line `defaultLayout()`, one `api.addPanel(...)` call
per panel. Panel discovery was Command Palette (which had no "open panel X" commands) + the native
File menu (project-lifecycle commands only) + Dockview's own tab strip. **A user who closed a
Dockview tab had no way to reopen it except restarting the whole application.** Confirmed live:
closing the Search tab left no path back to it.

**Resolved**: `shell/workbench/registry.ts`'s `WORKBENCH_PANELS` is now the one source of truth for
every panel's id/title/group/default-location/icon, read by `PanelHost.tsx`'s `defaultLayout()`,
the new `NavRail`, and `registerWorkbenchCommands.ts`'s "Focus: …" commands — the same table,
never three hand-kept lists. `focusWorkbenchPanel(id)` (`shell/workbench/actions.ts`) activates an
open panel or reopens a closed one at its default placement, idempotently.

### 1.2 Five independent, drifting badge implementations

Every evidence/status surface re-derived its own `{block}__badge--{tone}` CSS pattern against the
same design tokens, with real, observable drift between them:

- `property-viewer/provenance/ProvenanceChainView.tsx` — 9 disposition variants, own CSS.
- `build/manager/BuildManagerPanel.tsx` — reused `build/statusPresentation.ts`'s tone logic but
  reimplemented the badge markup/CSS itself.
- `override-generator/verify/VerificationStatus.tsx` — 5 verification-state blocks, own CSS.
- `explorer/tree/decorations.tsx` — a VCS-status dot, own CSS.
- `debugger/spacing/SpacingPanel.tsx` / `debugger/explanation/explanationReport.ts` — rendered
  `AnalysisCompletenessDto` as **hardcoded, untranslated English strings**
  (`` `unsupported: ${completeness.capability}` ``) — a genuine i18n-extraction gap, not styled as
  a badge at all.

Real, measurable consequence of the drift: `BuildManagerPanel.css`/`VerificationStatus.css` both
read `var(--color-success-surface, var(--color-surface-sunken))` — a token that **did not exist**
— so every "success" badge silently fell back to the same grey as "neutral." A successful build and
an idle queue entry were visually indistinguishable except by their text.

**Resolved**: `design-system/composites/StatusChip.tsx` is now the one chip primitive; the
`--color-success-surface`/`--color-success-text`/`--color-warning-surface`/`--color-danger-surface`/
`--color-accent-surface` tokens now exist for real, in all three themes, contrast-tested
(`tokens/contrast.test.ts`). §4 records the evidence vocabulary these compose into.

### 1.3 Debugger "Rebuild with Inspection" triplicated

`CollisionsPanel.tsx`, `SpacingPanel.tsx`, `ExplanationPanel.tsx` each carried an identical
`rebuilding` state, `handleRebuild` async function, and a pair of `Button`s (empty-state +
main-view) calling `withTrustConfirmation(t('debugger.<panel>.rebuild'), ...)` — the same English
text ("Rebuild with Inspection" / "Rebuilding…") under three separate i18n key namespaces.

**Resolved**: `debugger/shared/useRebuildWithInspection.ts` + `RebuildWithInspectionAction.tsx` is
the one implementation all three panels now render; the three duplicated i18n key triples collapsed
into one shared `debugger.rebuild`/`debugger.rebuilding` pair.

### 1.4 `CollisionsPanel` never rendered its own completeness signal

Each `CollisionDto` carries its own `completeness` (`Collision::completeness` — partial/unsupported/
unavailable states are real, not hypothetical), but `CollisionsPanel.tsx`'s results table had no
column for it at all — a silent, complete drop of a real evidence-honesty signal the design exists to
prevent. **Resolved**: a `Completeness` column, `StatusChip`-rendered, added (§4).

### 1.5 `SettingsDialog` duplicated the shared dialog chrome, and dropped a hover state doing it

`SettingsDialog.tsx`/`.css` hand-rolled its own `lf-settings-dialog__{overlay,modal,header,title,
close}` classes — a near-byte-for-byte copy of `design-system/primitives/Dialog.css`'s
`lf-dialog__*` set, differing only in `z-index` (150 vs. the shared 100, unexplained by any
comment) and **missing the shared close button's `[data-hovered='true']` background** — the one
dialog in the app whose close button gave no visible hover feedback.

**Resolved**: `SettingsDialog.tsx` now renders with the shared `lf-dialog__*` classes;
`SettingsDialog.css` keeps only its own width/max-height override.

### 1.6 Inconsistent dialog action ordering and an unstyled primary action

`OverrideDialog.tsx`'s first action row was `Propose` (no `variant`, so the *default* — secondary
— style) then `Close` (`variant="secondary"`) — both visually secondary, and in **primary-first**
order. Every other confirm/cancel pair in the app (`design-system/primitives`'s shared
`ConfirmDialog.tsx`, used by both `ProjectSwitchDialog` and `TrustConfirmationDialog`, and
`NewProjectWizardDialog.tsx`'s own footer) puts the dismiss action first and gives the primary
action `variant="primary"`, last. **Resolved**: `OverrideDialog.tsx`'s first action row now matches
the established order and both action buttons carry the correct variant.

### 1.7 Not found to be a problem, checked and confirmed clean

- **Shortcut hints**: no component hardcodes a `"Cmd+…"`/`"Ctrl+…"` string; every real occurrence of
  those substrings in `src/` is either a code comment or `commands/keybindings/format.ts`'s own
  `mod: { mac: '⌘', other: 'Ctrl' }` — the one correct, platform-aware place this lives.
- **Preview toolbar** (`preview/PreviewPanel.tsx`): fit-mode group, conditional zoom controls,
  layout-mode group and a sync toggle, each already grouped with `role="group"`/`aria-label`, the
  active mode already legible via `variant="primary"` highlighting. The "compact, predictable
  toolbar" bar was already met; no rewrite attempted, per the "refine... without changing
  backend geometry."

---

## 2. Workbench information architecture

### 2.1 `WorkbenchPanelDescriptor` — one source of truth

```ts
// shell/workbench/registry.ts
export type WorkbenchGroup = 'project' | 'authoring' | 'inspection' | 'debugging';

export interface WorkbenchPanelDescriptor {
  id: WorkbenchPanelId;      // the 12 real Dockview panel ids, unchanged by the consolidation
  titleKey: string;           // the exact i18n key already used as the panel's Dockview tab title
  commandId: string;           // `workbench.focusPanel.<id>`
  group: WorkbenchGroup;
  defaultLocation: 'left' | 'main' | 'right' | 'bottom';
  icon?: IconName;
}
```

`WORKBENCH_PANELS` is the array; `shell/workbench/layout.ts`'s `DEFAULT_PANEL_LAYOUT` is its
Dockview-typed sibling (`id` + `AddPanelPositionOptions`), kept separate so a plain action module
never has to import Dockview types to know where a panel normally docks. `PanelHost.tsx`'s
`PANEL_COMPONENTS` (the React component map) is asserted, at module load in dev, to have exactly
the same key set as `WORKBENCH_PANELS` — the two cannot silently drift (`registry.test.ts`,
`PanelHost.tsx`'s own dev-time throw).

Groups, per the minimum:

| Group | Panels |
|---|---|
| `project` | Explorer (sidebar), Metadata Explorer, Search |
| `authoring` | Editor, Preview, Output (bottomPanel), Build Manager |
| `inspection` | Grob Inspector |
| `debugging` | Collisions, Spacing, Scheme Console, Explanation |

### 2.2 `NavRail` — the discovery/focus mechanism

`design-system/primitives/NavRail.tsx`: a fixed 2.5rem icon rail, left edge of the workbench,
grouped by `WorkbenchGroup` with a visible separator between groups, each item a tooltipped,
translated-accessible-name icon button calling `focusWorkbenchPanel`. Domain-agnostic (it takes a
generic `{groups, items}` shape, not `WorkbenchPanelDescriptor` directly) — `PanelHost.tsx` is what
adapts the registry into it. The currently active Dockview panel is tracked
(`onDidActivePanelChange`) and highlighted; this is presentation only, never read by anything that
decides layout or focus behaviour.

Not a VS Code clone: no secondary sidebar-switching behaviour, no drag-to-reorder, no badge counts
— the smallest mechanism that makes this app's real 12-panel, 4-group set legible, per the
instruction not to "clone VS Code mechanically."

### 2.3 Layout presets

Three presets (`shell/workbench/presets.ts`), each an explicit user action (Command Palette or the
status bar's `WorkbenchLayoutMenu`), never automatic:

| Preset | Activates | Shared bottom-group height |
|---|---|---|
| Authoring | Build Manager | 220px (the original default) |
| Inspection | Grob Inspector | 320px |
| Debugging | Collisions | 360px |

**Implementation choice, recorded per the permission to choose one**: presets are a short
sequence of live Dockview API calls (`focusWorkbenchPanel` to activate/reopen the target tab,
`group.api.setSize` to resize the one dock group that actually holds more than one panel — see
§2.1's table, only the `authoring` group's `bottomPanel` leaf does) — not a hand-built
`IDockviewSerializedLayout` fed to `fromJSON`. The real default layout has exactly one dock group
with more than one panel in it, so "which preset is active" only ever needs to decide which tab in
that one group is visible and how tall it is; hand-building Dockview's serialized grid/branch/leaf
JSON to express that would have been strictly more code and strictly more fragile than the two API
calls it takes to say the same thing directly.

`restoreUserWorkbenchLayout()` snapshots the live layout (`api.toJSON()`) the first time a preset is
applied in a session and restores it exactly; `resetDefaultWorkbenchLayout()` is the same
`api.clear()` + rebuild-from-`DEFAULT_PANEL_LAYOUT` path `PanelHost.tsx`'s own corrupt-layout
fallback already used, now also reachable as an explicit user action. Neither ever touches open
files, dirty buffers, undo/redo, build history, source cursor or grob selection — verified directly
(`presets.test.ts`) and live (§7's real-desktop pass).

`lastWorkbenchPresetId` (`stores/layoutStore.ts`) is the one new persisted field — additive,
optional, defensively parsed exactly like every other `LayoutState` field.

---

## 3. Design-token rules

Unchanged split: geometry/spacing/typography/motion/icon-size stay in `tokens/tokens.css`;
colour stays in `themes/{light,dark,high-contrast}.css`. The consolidation added, to every theme file
identically:

- `--color-{success,warning,danger,accent}-surface` and `--color-success-text` — the tinted-surface
  companions §1.2 found genuinely missing (only `-text` existed for warning/danger; none existed for
  success or accent).
- `--color-evidence-{inferred,unresolved,proposed}` (+ `-text`/`-surface`) — the three
  `EvidencePresentation` tones with no existing colour to reuse (`observed`/`verified`/`warning`/
  `error` reuse `accent`/`success`/`warning`/`danger`).
- `--icon-size-sm` (14px) / `--icon-size-md` (16px) in `tokens.css` — the one new non-colour token,
  for `lucide-react`'s two consumption sizes (`design-system/icons.ts`).

All 14 new colour tokens are covered by `tokens/contrast.test.ts`'s real WCAG-contrast maths
(against their own paired surface, threshold `4.5:1`), in all three themes — 66 total assertions,
all passing.

---

## 4. Semantic evidence vocabulary

```ts
// design-system/composites/evidencePresentation.ts
export type EvidencePresentation =
  | 'observed' | 'inferred' | 'unresolved' | 'proposed' | 'verified' | 'warning' | 'error';
```

Never colour alone: `StatusChip` always renders a visible text label plus, by default, a distinct
icon per tone (`observed`→eye, `inferred`→lightbulb, `unresolved`→help-circle, `proposed`→pen-line,
`verified`→badge-check, `warning`→alert-triangle, `error`→circle-x).

| Adapter | Maps from | Rule |
|---|---|---|
| `analysisCompletenessToEvidence` | Any `AnalysisCompletenessDto`-shaped `{kind}` (collisions/spacing/explanation/eval/break-analysis results, `ProvenanceChainDto.completeness` — structurally identical 4-arm `kind` discriminant even though `crates/lilybridge` keeps them separate Rust types on purpose) | `complete`→`observed`; `partial`\|`unsupported`\|`unavailable`→`unresolved` |
| `dispositionToEvidence` | `ContributionDispositionDto` (9 variants) | `applied`→`observed` (`crates/grobtrace/src/provenance/chain.rs`'s own doc: "this contribution is the chain's winner" — disposition alone already encodes winner status, no separate `chain.winner` index lookup needed); `unresolved`→`unresolved`; every other variant (superseded/reverted/expired/out-of-scope/wrong-context/different-target/observed-but-non-causal)→`inferred` (considered, not the answer) |
| `verificationStateToEvidence` | `VerificationStateDto['kind']`, excluding `not-run` | `passed`→`verified`; `failed`→`error`; `inconclusive`\|`unavailable`→`unresolved` |

`not-run` (a proposal never yet verified — the "proposed" state) is deliberately **excluded** from
`verificationStateToEvidence`'s input type: `VerificationStatus.tsx` renders it as plain empty-state
text ("Not verified yet"), not a chip — matching every other empty state in the app, and avoiding a
chip that would falsely suggest something had been evaluated.

**Never promoted**: every adapter is an exhaustive `switch` ending in `satisfies never` — a new
backend variant fails the build, not silently inherits a colour (`evidencePresentation.test.ts`
covers every current variant of all three DTOs by name).

**The one explicit non-`EvidencePresentation` consumer**: `explorer/tree/decorations.tsx`'s VCS
status dot renders through `StatusChip`'s `variant="dot"` too (the same primitive, for the same
"never colour alone" reason — the dot's accessible name still carries the full label), but maps
through its own `VCS_TONE` table (`modified`/`conflicted`→`warning`, `untracked`→`success`,
`staged`→`info`) — source-control state is a different vocabulary from evidence about a build, and
is documented here as exactly that distinction, not folded into `EvidencePresentation`.

---

## 5. Panel/dialog consistency rules

- Every dialog not built on the `Dialog` primitive directly still renders through its shared
  `design-system/primitives/Dialog.css` classes (`lf-dialog__{overlay,modal,header,title,close}`) —
  §1.5's fix is also the rule going forward: a new imperatively-mounted dialog extends this shared
  chrome with, at most, a `lf-<feature>-dialog__modal` sizing override, never a parallel copy.
- Confirm/cancel dialog footers put the dismiss/secondary action first, the primary action last,
  with an explicit `variant="primary"` — §1.6's fix is the rule; `ConfirmDialog.tsx`,
  `NewProjectWizardDialog.tsx` and `OverrideDialog.tsx` are now consistent with each other.
- The debugger's "no instrumented build yet" empty state and its main-view "get a fresh one"
  affordance are the same component (`RebuildWithInspectionAction`) in all three debugger panels —
  never a different visual treatment for the same condition.
- **Dense tables are laid out by column, never by equal shares.** A `Table` column whose values
  have a bounded shape (a severity, a contact kind, a number) gets a fixed width; the ones holding
  arbitrarily long identifiers (grob labels, context paths) get an `fr` share with a `minWidth`
  floor; once those floors no longer fit the panel the table scrolls sideways instead of squeezing
  every column at once. Nothing inside a virtualised row may grow it — the row is positioned at
  exactly one `rowHeight`, so content that does not fit is clipped with its full value on `title`,
  per-row actions stay on a single line (icon + ordinal, the translated label serving as both
  accessible name and tooltip), and `StatusChip`'s inline expandable detail is not used inside a
  row: in a fixed-height row it has nowhere to expand but over its neighbour, so the same detail
  rides along as the cell's own tooltip.

---

## 6. Preview/inspection interaction rules

No change to `preview/`'s geometry, hit-testing, WebKit gesture handling, or virtualization — all
confirmed still working in the real desktop pass (§7). The one real, found-and-fixed regression risk
this module's own refactor touched was orthogonal to the preview: `editor/monaco/theme.ts` (§7.3).
§6.1 adds one new interaction *on top of* that machinery, changing none of it.

Score selection, point-and-click highlight and Grob Inspector selection continue to use the stores
already established by the preview and grob tools — no second selection model was introduced.

### 6.1 Preview → Grob Inspector, from the pointer

the first workflow starts "preview → select grob → see selection in Grob Inspector", and that
first arrow had no pointer entry point at all: a left click jumped to source, and the
only way to reach a grob was to find it again by hand in the Inspector's own query table. A right
click on the score now opens a context menu that offers exactly that step.

- **What is under the pointer is answered by `grob/hit-test`, not by the `textedit:` anchor the
  left click already resolves.** An anchor names *source*: one anchor covers every grob a note
  produced, and a barline or a system has none at all. `grob/hit-test` answers over `groblens`'
  own spatial index and ranks the hits nearest-first; the menu offers that ranking unchanged
  (ADR-0004 — no re-sorting, re-filtering or re-classifying in TypeScript) and caps how many it
  lists, which is presentation: a press near a note legitimately lands inside every enclosing
  grob's extents. Both entry kinds are shown when both exist — "go to source" *and* the hits.
- **The one coordinate the frontend produces.** `preview/contextmenu/svgUserPoint.ts` turns the
  press's client coordinates into the page's own SVG user units by asking the browser for the
  element's `getScreenCTM()` — the same engine machinery that hit-tested the click in the first
  place, and the same category of presentation-only measurement `PreviewPage.tsx` already takes
  when it reads `viewBox.baseVal` for an aspect ratio. It computes no transform of its own, reads
  no `transform` attribute, and never places anything: the value leaves as one request parameter,
  and the hit-testing happens in Rust. Page user units and `groblens`' staff-space coordinates
  coincide 1:1 including the Y-down orientation, which is the same correspondence the Geometry
  Overlay already draws every primitive under.
- **Selection stays single.** The chosen grob is revealed through the Grob Inspector's *own*
  store (`grobInspectorStore.revealGrob`), and the panel is focused first
  (`revealGrobInInspector`) so the result is visible rather than landing in a hidden panel —
  the rule.
- **A build with no instrumented manifest says so.** `grob/hit-test` answers empty for one by
  design, so the menu says there is no grob data and offers "Open Grob Inspector", the one panel
  that owns "Rebuild with Inspection" — not a fourth presentation of that condition.
- **Honest limit.** This is a pointer gesture, like the left-click jump-to-source it sits beside;
  there is no keyboard equivalent, because the preview has no keyboard-navigable notion of "the
  current grob" to invoke one against. Reaching the Inspector itself remains keyboard/Command
  Palette reachable (`workbench.focusPanel.grobInspector`). It is covered by unit and component
  tests, including a real right-click through a real inlined page's DOM
  (`preview/pages/PreviewPages.test.tsx`); it has **not** yet been through a real-desktop pass
  like §7's.

---

## 7. Real-desktop validation summary

Headline: a real `npm run tauri
build -- --debug` bundle, launched and driven on macOS against a real user project
(`~/Desktop/test-simple-ly/new-test`, LilyPond 2.26.0), exercised a real build, real Grob Inspector
selection, real Collisions/Spacing analysis with the new `Completeness` `StatusChip` column, every
new `NavRail`/layout-preset/reset action, and a full theme + locale round-trip
(Light/Dark/High-Contrast × English/Italian) — and **found a real, pre-existing (not
consolidation-introduced) crash**: switching to the high-contrast theme threw out of
`monaco.editor.defineTheme` ("Illegal value for token color: #fff"), because WebKit's
`getComputedStyle` serialises a declared 6-digit hex custom property (`--color-text-primary:
#ffffff` in `themes/high-contrast.css`) back out as 3-digit shorthand, which Monaco's own
`ColorMap` regex (`^#?([0-9A-Fa-f]{6})([0-9A-Fa-f]{2})?$`) rejects. Fixed in
`editor/monaco/theme.ts` (`expandShorthandHex`, regression-tested), rebuilt, and re-verified live —
the editor now survives a High Contrast switch and continued typing.

---

## 8. Browser visual-regression harness vs. real Tauri workflow pass — the difference

`tests/visual/*.spec.ts` (Playwright, driving `harness.html` with a fully mocked `BridgeClient`)
proves **presentation**: a given theme/locale/scenario renders
pixel-stable, deterministically, with no network and no real backend. It never proves a real
`lilybuild`/`groblens`/`grobtrace` call succeeds, that a real LilyPond binary produces the SVG a
fixture merely stands in for, or that Tauri's real IPC transport round-trips correctly — those are
exactly what §7's real-desktop pass exists to prove, and what the harness's own fixture DTOs are
never allowed to be cited as evidence for (`test/harness/scenarios.ts`'s own doc comment states
this explicitly). A change that only passes the visual-regression suite is not validated against
real backend behaviour; a change validated live is not, on its own, a deterministic regression
guard for the next contributor's refactor. The project keeps both, deliberately, for what each one alone
cannot prove.
