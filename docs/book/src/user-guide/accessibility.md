# Accessibility, themes and languages

The target is **WCAG 2.1 AA** across every screen. What has been verified, and what has not, is
recorded honestly in
[`docs/ACCESSIBILITY.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/ACCESSIBILITY.md); this
chapter is the user-facing summary.

## Keyboard

**Every action is reachable without a pointing device.** Nothing important lives only on hover, on
right-click, or behind a drag gesture — where a pointer gesture exists, an equivalent command or
form field exists beside it.

The one thing a keyboard cannot do is *point*: locating a note or a grob by where it sits on the
rendered page is inherently a pointer gesture, so the preview's click-to-source and its
right-click grob menu have no keystroke equivalent. What they lead to does: the editor's cursor
drives the same source↔score correspondence in the other direction, and the [Grob
Inspector](grob-inspector.md)'s own query list reaches any grob by type, interface or page,
entirely from the keyboard.

- **Ctrl/Cmd+Shift+P** opens the Command Palette, which is the entry point to everything: building,
  focusing a panel, switching layout, opening Settings. Each entry shows its current keybinding.
- **Focus commands** (`Focus: …`) bring any panel forward, so a panel whose tab you closed is one
  keystroke away rather than lost.
- Dialogs trap focus while they are open and return it where it came from when they close.
- **Delete** or **Backspace** on an editor tab closes it, asking first if it has unsaved changes.
- The preview takes the focus, and the arrow and page keys scroll it and, in single-page layout,
  turn its pages.
- In the Grob Inspector, each property name is a button that opens its provenance chain.
- Keybindings are remappable in **Settings → Keyboard shortcuts**, and a conflict is reported and
  confirmed rather than silently reassigned.

Shortcut hints are shown in the platform's own notation, so what you read is what your keyboard
actually has.

## Themes and contrast

Three themes — **light**, **dark** and **high-contrast** — switchable from the status bar. Contrast
ratios are not a matter of opinion here: a test parses the theme files a browser actually loads and
computes real WCAG ratios for every foreground/background pair the design system renders, in all
three themes, on every change.

Other themes can be installed, and made in the manual's own theme builder: see
[Themes and the theme builder](themes.md). The contrast checks above cover the built-in themes; the
builder measures an installed theme against the same pairs, but it is its author who decides.

**Colour is never the only signal.** The evidence vocabulary the whole IDE shares — *observed*,
*inferred*, *unresolved*, *verified*, *proposed*, *warning*, *error* — is always carried by text as
well, and a screen reader's accessible name includes the state, not only the value. A result that
is uncertain is labelled uncertain regardless of how you perceive colour.

## Reduced motion

Panel transitions and notification toasts respect the platform's reduced-motion preference.

## Languages

The interface ships complete in **English** and **Italian**, switchable from the status bar. That
completeness is enforced rather than asserted: a check fails the build if any locale has fewer
translated strings than the primary one, so a partially translated release is not something that
can quietly happen.

## What has not been verified

**No pass with a real screen reader has been done.** Automated tooling (`axe-core`, contrast maths,
tab-order and focus tests) covers structural defects, and an interactive pass has been made through
a browser's accessibility tree — but VoiceOver, NVDA, JAWS and Orca each announce real markup in
their own way, and no claim is made here about how any of them sounds. That gap is stated plainly
in `docs/ACCESSIBILITY.md`, which also lists exactly where someone with that hardware should start.

If you use LilyForge with assistive technology, that report is where a contribution would be worth
the most.
