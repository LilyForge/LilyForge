# Accessibility

> **Purpose**: state exactly what has been verified about `apps/lilyforge`'s accessibility, how, and
> — just as importantly — what has not been verified and why. **Audience**: anyone using LilyForge
> with a keyboard alone, a screen reader, or a reduced-motion/high-contrast preference; anyone
> reviewing this application's WCAG posture before relying on it. **Scope**: a full manual audit,
> built on the automated checks as its floor rather than substituted by them.

---

## 1. The target

WCAG 2.1 AA, for every screen of the IDE. Automated tooling proves what it can prove; the rest is
disclosed honestly below rather than silently assumed.

---

## 2. Automated checks — what exists, where, and what each one actually catches

### 2.1 Colour contrast — real maths, all three themes

[`src/design-system/tokens/contrast.test.ts`](../apps/lilyforge/src/design-system/tokens/contrast.test.ts)
parses `light.css`/`dark.css`/`high-contrast.css` themselves (the files a browser actually loads,
not a hand-kept mirror of them) and computes real WCAG contrast ratios for every foreground/
background token pair this design system renders, against all three themes. Every debugger panel
(Collisions, Spacing, Scheme Console, Explanation, Metadata Explorer, Search) uses only existing,
already-checked design-system tokens (`--color-text-primary`, `--color-text-secondary`,
`--color-border`, `--color-danger-text`, …) — none introduces a new colour of its own, so no new
pairs were needed.

jsdom has no layout engine, so this is the only reliable place contrast is checked; `axe-core`'s
own `color-contrast` rule is explicitly disabled everywhere below for the same reason (it would
silently report nothing useful without real computed styles).

### 2.2 ARIA roles, labelling, landmark structure — `axe-core`

- [`src/shell/Shell.axe.test.tsx`](../apps/lilyforge/src/shell/Shell.axe.test.tsx) — the whole
  assembled shell, as `dockview`'s default layout renders it.
- [`src/shell/panels/debuggerPanels.axe.test.tsx`](../apps/lilyforge/src/shell/panels/debuggerPanels.axe.test.tsx)
  — the gap the shell-level check alone leaves: `dockview` only mounts a tabbed group's *active*
  tab, so `Shell.axe.test.tsx` never actually renders the Collisions/Spacing/ Scheme
  Console/Explanation/Metadata Explorer/Search panels or the Trust Confirmation/New Project Wizard
  dialogs. Each is rendered directly here (its own honest "no client yet" empty state, or — for the
  two dialogs — forced open) and checked for zero `axe-core` violations. All eight pass.

### 2.3 Keyboard reachability and focus management

Per-primitive tests, each proving a specific, real behaviour rather than asserting "it has
`tabIndex`":

- [`Dialog.test.tsx`](../apps/lilyforge/src/design-system/primitives/Dialog.test.tsx) — a dialog
  opens on trigger press, traps focus inside (`Tab` never reaches the page behind it), Escape and
  the close button both close it, **and focus returns to the trigger element on both close paths**
  (the second half of "traps focus and returns it correctly on close" once had no test coverage; it
  is covered now, and verified to work, asynchronously, via react-aria's own scheduled restoration).
- [`Button.test.tsx`](../apps/lilyforge/src/design-system/primitives/Button.test.tsx),
  [`Tabs.test.tsx`](../apps/lilyforge/src/design-system/primitives/Tabs.test.tsx),
  [`Select.test.tsx`](../apps/lilyforge/src/design-system/primitives/Select.test.tsx),
  [`Tooltip.test.tsx`](../apps/lilyforge/src/design-system/primitives/Tooltip.test.tsx) — reachable
  and operable by keyboard alone (`Tab`/`Space`/`Enter`/arrow keys/`Escape`, per each control's own
  ARIA authoring-practice pattern).
- [`commands/palette/CommandPalette.test.tsx`](../apps/lilyforge/src/commands/palette/CommandPalette.test.tsx)
  — the Command Palette's own keyboard-only flow (open, filter, navigate, select).

Every debugger panel is built entirely from these same primitives (`Input`, `Select`, `Button`,
`Tree`, `Table`, `Tabs`) — no panel introduces a bespoke focusable control of its own — so keyboard
reachability inside a panel reduces to "does this primitive work," proven once per primitive above,
rather than needing a duplicate per-panel keyboard walkthrough test.

### 2.4 Reduced motion

[`src/design-system/tokens/reducedMotion.test.ts`](../apps/lilyforge/src/design-system/tokens/reducedMotion.test.ts)
proves `tokens.css` has a real `@media (prefers-reduced-motion: reduce)` block that collapses both
motion-duration tokens (`--duration-fast`, `--duration-normal`) to near-zero — and that these two
are the *only* duration tokens declared, so a third one added later without also being added to that
block fails the test rather than silently shipping unguarded. **No `prefers-reduced-motion` query
existed anywhere in the codebase** before this block — a real, disclosed gap, now closed. The two
things that actually transition (the body's theme-switch colour fade in `tokens.css`, and
`Button.css`'s hover/press transition) both read these tokens, so the one global rule covers both;
nothing else in the application animates (`notifications/NotificationsHost.css` has no transition or
animation of its own at all, so there was nothing to guard there).

### 2.5 Locale completeness

`npm run i18n:status` (`i18next-cli status`,
[`apps/lilyforge/package.json`](../apps/lilyforge/package.json)) reports **100% (1370/1370 keys)**
translated for `it` against the `en` primary locale — every string extracted, has a real Italian
translation, not a machine-translated stub. `apps/lilyforge/i18next.config.ts`'s own
`locales: ['en', 'it']`. A `LocaleSwitcher` in the status bar (next to the existing theme switcher)
is the first UI this application has ever had for choosing a language at runtime; the choice
persists to `localStorage`, degrading gracefully (in-session only, no crash) if `localStorage` is
unavailable.

### 2.6 The workbench primitives — `NavRail` and `StatusChip`

The workbench consolidation added exactly two reusable primitives (`docs/UX-UI.md`), each with its
own `axe-core` check (zero violations) alongside the same kind of behavioural test as §2.3's
existing primitives, not a visual-only assertion:

- [`NavRail.test.tsx`](../apps/lilyforge/src/design-system/primitives/NavRail.test.tsx) — every
  item renders as a labelled, keyboard-reachable button grouped under its heading; selecting an
  item invokes its handler and marks it `aria-pressed`; an empty group is omitted entirely rather
  than rendering a heading with nothing under it (a screen-reader user would otherwise land on a
  landmark that announces content and finds none).
- [`StatusChip.test.tsx`](../apps/lilyforge/src/design-system/composites/StatusChip.test.tsx) —
  every tone renders text (not colour alone, per WCAG 1.4.1); the `dot` variant used for the VCS
  decoration (§ below) still carries an accessible name, since a bare coloured dot has none.

Migrating the five pre-existing ad hoc badge implementations (`ProvenanceChainView.tsx`,
`BuildManagerPanel.tsx`, `VerificationStatus.tsx`, `explorer/tree/decorations.tsx`,
`SpacingPanel.tsx`) onto `StatusChip` is a real accessibility fix, not just deduplication: two of
the five (`SpacingPanel.tsx`'s and `explanationReport.ts`'s completeness labels) previously
hardcoded English text regardless of the active locale — an Italian-locale user reading "partial"
or "unavailable" untranslated. Both now go through `debugger.completeness.*` i18n keys like every
other string in the application, closing that gap for real rather than papering over it.

---

### 2.7 Project Explorer expansion and keyboard dragging

`Tree.test.tsx` exercises the shared primitive with the same drag MIME type and folder-only drop
policy as the Project Explorer. Six behavioral tests cover initial rendering, pointer expansion
without triggering file opening, keyboard expansion/navigation/file opening/collapse, Italian
expand/collapse labels, a complete keyboard move into an accepted folder, and cancellation with
focus restoration. Expansion exposes the changing `aria-expanded` state; drag handles carry a
distinct translated name for each row. The test also checks that react-aria emits no missing
expand/drag-affordance warning.

This verifies the keyboard interactions and accessible metadata. It does not establish how a real
screen reader speaks them. The spoken-announcement procedure in §4 remains required.

## 3. What was verified, and how

For every debugger panel and dialog: the automated checks in §2 above, plus interactive verification
in a real Chromium-based browser preview — clicking through each panel's own controls, reading its
live accessibility tree (role, name, state per element, not just visual appearance), and switching
theme/language/viewport size to confirm nothing breaks. This is not a pass by a person who uses
assistive technology, and does not stand in for one: see §4.

## 4. What was **not** verified, disclosed rather than silently skipped

On 21 August 2026 the native macOS accessibility hierarchy of a real LilyForge window was inspected
and exposed the expected labelled workbench, editor, window controls and menu bar. The native File
menu was opened through its accessibility action and exposed New Project, Open Folder, Open File,
Open Recent, Close Project, Close Window and Close All; it was then dismissed without changing the
open project. VoiceOver speech and focus announcements were not captured. A real VoiceOver, NVDA,
JAWS, or Orca pass — the manual, human, assistive-technology verification the audit calls for — a
real screen reader on at least one platform per OS family, not only automated tooling — has **not**
been performed and cannot be performed here. This is a genuine, material gap, not a formality:

- `axe-core`'s static analysis catches structural ARIA defects (a missing label, a role used where
  the design forbids it, an unreachable interactive element) but says nothing about how a real screen
  reader actually *announces* something — verbosity, timing, whether a live region's update is
  read at all, whether a custom widget's role is spoken the way its ARIA pattern intends across
  VoiceOver/NVDA/JAWS/Orca's own real, sometimes divergent, interpretations of the same markup.
- A panel "gaining content announces appropriately" is exactly the kind of claim that needs a real
  screen reader listening, not a DOM assertion — none of the tests in §2 make this claim, because
  none of them can back it.

Anyone with access to the relevant hardware/OS combination (macOS+VoiceOver, Windows+NVDA or JAWS,
Linux+Orca) doing that pass should start from the automated coverage in §2 as a floor — every
structural defect that coverage could catch has already been caught — and focus specifically on:
live-region announcements (build status changes, search result counts, notification toasts), custom
widget verbosity (the `Tree`/`Table` primitives' own virtualised rows), and dialog-open
announcements. The Recovery Centre and safe-mode startup belong to this required pass too; its state
is *not performed*: no VoiceOver pass has been completed for macOS, and none with NVDA or Orca. The
procedure is ready below, and 1.0 waits for it. A report from anyone who follows it is welcome
through the **Accessibility** form ([SUPPORT.md](SUPPORT.md)).

### 4.1 Why the macOS qualification did not attempt this itself

Two independent reasons, not one convenience: first, VoiceOver's spoken output can
only be judged by listening to it, and VoiceOver correctness is never inferred from an accessibility
tree, which is all an automated check can read. Second, turning VoiceOver on is a system-wide
macOS accessibility-settings change, which an automated suite should not make on a machine in use.
Both reasons hold even though the qualification otherwise ran extensive
real, hands-on verification of the built application — VoiceOver
specifically needs a human.

### 4.2 The exact manual procedure

A human operator with a real Mac and VoiceOver access can close this gap with the following
deterministic pass. Each step names the action, the expected result, what to record as evidence,
and the pass/fail criterion.

**Setup**: build a debug `.app` (`cd apps/lilyforge && npx tauri build --debug`), open a real
project, and have at least one dirty (unsaved) buffer ready to trigger Recovery Centre on the next
launch. Enable VoiceOver (`Cmd+F5`), and optionally its Caption Panel (VoiceOver Utility → General
→ show captions) so spoken text can also be read visually for the recorded evidence.

| # | Action | Expected result | Evidence to record | Pass/fail criterion |
|---|---|---|---|---|
| 1 | Launch the app fresh (no unclean state) | VoiceOver announces the main window's title/role on activation | Exact announced text | Announces a recognisable window title, not silence or "unlabeled window" |
| 2 | Tab into Project Explorer, arrow through the file tree | Each file/folder announces its name and role (`file`/`disclosure triangle` or equivalent) | Announced text for 2–3 items | Every item has a real, non-empty name |
| 3 | Open a file, move focus into the Monaco editor, type a character | VoiceOver announces entering the editor region and echoes typed text per its normal text-editing behavior | What was announced on focus-enter and on typing | Editor region is announced as an editable text area, not silent or generic |
| 4 | Trigger a diagnostic (introduce a syntax error) and navigate to the Problems panel | The panel's live region announces the new problem count/content when it changes | Exact announced text at the moment the count changes | A real announcement occurs without requiring the item to already have focus |
| 5 | Start a build via the Build Manager, let it complete | Build status change (queued → running → succeeded) is announced at least once | Exact announced text | At least the terminal state (succeeded/failed) is announced |
| 6 | Force-quit the app with the dirty buffer from Setup still open, relaunch | Recovery Centre opens as a modal; VoiceOver announces the dialog and its title on open | Exact announced text on dialog open | Announces this is a dialog with a real title, not silent |
| 7 | Tab through Recovery Centre's entry list and its Restore/Export/Compare/Defer/Discard controls | Each control announces a real, distinct name and role (button) | Announced text per control | No control is silent, generic ("button"), or duplicated across controls |
| 8 | Launch with `--safe-mode` | VoiceOver announces the "Safe Mode is active" status banner | Exact announced text | The banner's live-region content is actually spoken, not only visually shown |
| 9 | Open the native File menu via keyboard (`Cmd+Shift+/` or VoiceOver's own menu navigation) | Each item (New Project…, Open Folder…, Open File…, Open Recent, Close Project, Close Window) is announced | Announced text per item | Every item is announced with its real label |
| 10 | Quit via `Cmd+Q` | VoiceOver (if still active at that instant) does not announce anything misleading; the app quits normally | Whether anything was announced | No requirement beyond "nothing incorrect was announced" — `Cmd+Q`'s own behavior is covered in [DESKTOP-SUPPORT.md](DESKTOP-SUPPORT.md), not here |

Record the macOS version, VoiceOver version (`System Settings → Accessibility → VoiceOver`), and
the pass/fail outcome of each row in a new subsection here, replacing this procedure once
performed. Do not mark any row passed without the exact announced text recorded — a description
of what *should* have been announced is not evidence.

---

## 5. Related documents

- [CONVENTIONS.md](CONVENTIONS.md) — the design-system-wide rules (`react-aria-components` for every
  interactive primitive, no bespoke focus/ARIA handling) that make §2.3's "prove it once per
  primitive" argument valid.
