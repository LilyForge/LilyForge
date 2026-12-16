# Themes

> **Purpose**: define the portable theme file, how an installed theme is layered over a built-in
> one, where installed themes live, and the rules a theme builder must follow to produce a file
> LilyForge accepts.
> **Audience**: users installing themes, authors writing them by hand or with a builder, and
> contributors adding a colour token to the design system.

## 1. Model

Every colour the workbench draws is one of a fixed set of CSS custom properties, declared by the
three built-in themes in `apps/lilyforge/src/design-system/themes/*.css`. Monaco's theme is derived
from the same properties at runtime, so the editor needs nothing of its own.

An installed theme is therefore **data, not code**: values for some of those properties, layered
over one of the built-in themes, its **base**. A key a theme leaves out keeps its base's value. So:

- a theme that changes only the accent is a few lines long;
- a theme written against schema version 1 keeps working when LilyForge adds a token later: the new
  token takes the base's value;
- the base also decides everything a theme cannot set: the editor's built-in defaults, the
  operating system's form controls (`color-scheme`), and any rule the high-contrast theme applies
  beyond colour.

One file is a **family** of one or more **variants**. Pickers offer each variant separately, and
the `appearance.theme` setting names one as `family/variant`, for example `nord/dark`.

## 2. The file

A theme is a JSON document. The machine-readable contract is
[`crates/lilybridge/schemas/theme-file.json`](../crates/lilybridge/schemas/theme-file.json),
generated from the Rust type LilyForge parses with (`lilybridge::theme::ThemeFile`) by
`cargo xtask gen-schema`, so the schema and the parser cannot drift apart.

```json
{
  "schema-version": 1,
  "id": "nord",
  "name": "Nord",
  "author": "Arctic Ice Studio",
  "themes": [
    {
      "id": "dark",
      "name": "Nord Dark",
      "base": "dark",
      "colors": {
        "surface-content": "#2e3440",
        "surface-panel": "#3b4252",
        "surface-app": "#434c5e",
        "border": "#4c566a",
        "accent": "#88c0d0",
        "element-hover": "#eceff40f"
      }
    }
  ]
}
```

| Field | Rule |
|---|---|
| `$schema` | Optional. For editors' completion — a path or URL to the schema above; LilyForge ignores it and reads `schema-version`. |
| `schema-version` | `1`. Any other value is refused with the version this build reads. |
| `id` | The family id: lowercase letters and digits in runs joined by single hyphens, at most 64 characters. It is also the installed file's name. |
| `name` | The family's name. Not empty, at most 128 characters, no control characters. |
| `author` | Optional, same rule as `name`. |
| `themes` | 1 to 16 variants. |
| `themes[].id` | Same rule as the family id, unique within the file. |
| `themes[].name` | What pickers show. Unique within the file. |
| `themes[].base` | `light`, `dark` or `high-contrast`. |
| `themes[].colors` | Optional. Any of the keys below; an unknown key is refused, not ignored, so a misspelling is found at once. |

A file is at most 256 KiB. The first rule it breaks is reported with a dotted path to the field, for
example ``themes[0].colors.accent: `teal` must be a colour written `#rrggbb` ``.

### 2.1 Colours

Every value is a hex literal: `#rrggbb`, or `#rrggbbaa` for the keys marked in the table. Two
reasons, either of which would be enough:

- **Nothing but a colour can reach the document's style.** A free-form CSS value could carry a
  `url(...)` that fetches from the network, or a `var()` that reads another property; a hex literal
  cannot. The frontend checks the shape again before writing each value, and once more for a copy
  restored from the session file.
- **Monaco accepts nothing else.** Its theme API throws on any other colour syntax, and some of these
  properties are handed to it with an alpha byte *appended* (selection and highlight overlays) —
  which is why only the keys the built-in themes themselves make translucent may carry an alpha byte
  of their own.

| Key | Colours | Alpha |
|---|---|---|
| `surface-content` | The editor's and the score's own ground: the surface the eye rests on longest. |  |
| `surface-panel` | Panels beside the content: the explorer, the problems list, the inspector. |  |
| `surface-app` | The window chrome: the activity rail, the tab strips, the status bar. |  |
| `surface-raised` | Floating surfaces: menus, popovers, dialogs, the editor's hover cards. |  |
| `surface-sunken` | A recessed well: an input's field, a code sample. |  |
| `surface-overlay` | The scrim behind a modal dialog. Usually translucent. | yes |
| `element-hover` | A hovered row or button. Translucent, so one value suits every surface. | yes |
| `element-active` | A pressed row or button. | yes |
| `element-selected` | A selected row. | yes |
| `text-primary` | Body text. |  |
| `text-secondary` | Supporting text: descriptions, secondary columns. |  |
| `text-tertiary` | The quietest text still meant to be read: section headers, column heads. |  |
| `text-disabled` | Disabled text, and the editor's line numbers. |  |
| `text-on-accent` | Text drawn on the accent colour, such as a primary button's label. |  |
| `border` | The line between regions. |  |
| `border-variant` | The quieter line between rows of a dense table. |  |
| `border-strong` | The outline of a control that is a UI element in its own right, such as a checkbox. |  |
| `accent` | The accent: selection, primary actions, the editor's cursor. |  |
| `accent-hover` | The accent, hovered. |  |
| `accent-active` | The accent, pressed. |  |
| `focus-ring` | The keyboard focus ring. |  |
| `danger` | Errors: icons, the editor's squiggles. |  |
| `danger-text` | Error text. |  |
| `danger-surface` | The ground behind an error message. |  |
| `warning` | Warnings: icons, the editor's squiggles, find matches. |  |
| `warning-text` | Warning text. |  |
| `warning-surface` | The ground behind a warning. |  |
| `success` | Success. |  |
| `success-text` | Success text. |  |
| `success-surface` | The ground behind a success message. |  |
| `accent-surface` | The ground behind an informational message. |  |
| `evidence-inferred` | Layout evidence LilyForge inferred. |  |
| `evidence-inferred-text` | Inferred-evidence text. |  |
| `evidence-inferred-surface` | The ground behind inferred evidence. |  |
| `evidence-unresolved` | Layout evidence LilyForge could not resolve. |  |
| `evidence-unresolved-text` | Unresolved-evidence text. |  |
| `evidence-unresolved-surface` | The ground behind unresolved evidence. |  |
| `evidence-proposed` | A proposed change. |  |
| `evidence-proposed-text` | Proposed-change text. |  |
| `evidence-proposed-surface` | The ground behind a proposed change. |  |
| `syntax-comment` | Comments in LilyPond source. |  |
| `syntax-string` | Strings. |  |
| `syntax-number` | Numbers and durations. |  |
| `syntax-keyword` | Commands such as `\relative`. |  |
| `syntax-variable` | Everything else in the source, including notes; also the editor's default text. |  |
| `syntax-punctuation` | Braces, brackets and other delimiters. |  |
| `scrollbar-thumb` | A scrollbar's thumb. | yes |
| `scrollbar-thumb-hover` | A scrollbar's thumb, hovered. | yes |
| `shadow-color` | The colour of drop shadows under floating surfaces. | yes |

The key is the CSS property without its `--color-` prefix; `shadow-color` is `--shadow-color`.
`apps/lilyforge/src/design-system/themes/applyTheme.test.ts` fails if a built-in theme declares a
colour token this table has no key for, or if a key names a token that no longer exists: adding a
token to the design system means adding its key to `crates/lilybridge/src/theme.rs` and
regenerating the schema.

## 3. Installing, updating and removing

**Settings → Appearance → Install theme…**, or **Theme: Install from File…** in the command palette,
validates the chosen file and copies it to the configuration directory's `themes/<id>.json`. Nothing
is written unless the whole file is valid, and the write is atomic.

- Installing a family whose id is already installed **replaces** it. This is how a theme being
  built is updated: export it again, install it again. If that family is on screen, the new colours
  apply at once and the variant stays.
- A newly installed family is applied at once, choosing the variant whose base matches the theme
  on screen when there is one.
- **Remove** deletes LilyForge's copy only; the file it was installed from is not touched. If the
  removed family was on screen, the workbench returns to its base and the setting records the base.

A file in the themes directory that does not parse or validate — one copied in by hand, say — is
listed under the installed themes with the reason, and the others still load. When two files
declare the same family id, the first by file name wins and the second is reported.

## 4. The setting

`appearance.theme` takes `system`, `light`, `dark`, `high-contrast`, or an installed theme as
`family/variant`. A value that is neither — `drak`, `nord` — is reported against the key, like any
other invalid setting.

Whether the named theme is installed is not a configuration question. Until the installed themes
have been listed, the session layout's cached copy of the theme is what is on screen, so it paints
correctly from the first frame. If it turns out to have been removed, its base theme stays on screen
and the Settings dialog says the theme is not installed.

## 5. Bridge methods

| Method | Params | Result |
|---|---|---|
| `themes/list` | none | `ThemeListResultDto`: every installed variant with the custom properties it sets, the files that could not be used, and the directory |
| `themes/install` | `{ "source": "<absolute path>" }` | `ThemeInstallResultDto`: the list after the install, the family's name, the variant ids installed, and whether it replaced one |
| `themes/uninstall` | `{ "id": "<family id>" }` | `ThemeUninstallResultDto`: the list after the removal, and whether anything was removed |

`themes/uninstall` also accepts a problem file's id — its file name without `.json`, when that is a
valid id — so a broken file can be removed from the same place it is reported.

## 6. The theme builder

The manual carries a theme builder, `docs/book/src/theme-builder/`, built with the book: a static
page that edits a family of variants over their bases, previews a workbench painted only with the
theme's custom properties, measures every contrast pair, and downloads a file in this format. The
user-facing description is the manual's *Themes and the theme builder* chapter.

It has no build step, and knows nothing it was not given:

- **`theme-data.js`** — the colour keys and their descriptions, each built-in theme's values, and the
  contrast pairs — is generated by `apps/lilyforge/src/design-system/themes/themeBuilder.test.ts`
  from the theme CSS, `crates/lilybridge/schemas/theme-file.json` and
  `apps/lilyforge/src/design-system/tokens/contrastPairs.ts` (the pairs `tokens/contrast.test.ts`
  checks the built-in themes against). The test fails when the committed file differs; regenerate
  it from `apps/lilyforge` with
  `npx vitest run src/design-system/themes/themeBuilder.test.ts --update`.
- **`theme-core.js`** holds every rule, mirroring §2. The same test exports a document with it into
  `crates/lilybridge/tests/fixtures/theme-builder-export.json`, and
  `crates/lilybridge/tests/theme_builder.rs` parses that with the real parser, so the builder cannot
  offer a download LilyForge would refuse.
- Both are classic scripts rather than modules, so the builder also works in a manual opened from
  local files.

## 7. Not yet done

- **Contrast is not checked on install.** The built-in themes are verified against WCAG AA on every
  change (`tokens/contrast.test.ts`), and the builder measures a theme against the same pairs, but
  LilyForge installs a theme that fails them: it is its author's decision.
- **The schema has no public URL**, so the builder does not write `$schema`. When the manual is
  published, `theme-file.json` should be published beside it and the builder should write that URL.
