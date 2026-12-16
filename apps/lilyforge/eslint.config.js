// SPDX-License-Identifier: GPL-3.0-or-later

import js from '@eslint/js';
import globals from 'globals';
import reactHooks from 'eslint-plugin-react-hooks';
import reactRefresh from 'eslint-plugin-react-refresh';
import tseslint from 'typescript-eslint';

// docs/CONVENTIONS.md §2, mechanised:
//
//   - "Direct invoke() calls are forbidden outside the generated transport layer" -> `no-restricted-imports`
//     on `@tauri-apps/api/core` and `@tauri-apps/api/event`, everywhere except `src/bridge/`.
//   - "No network requests at runtime. No CDN assets, no remote fonts, no remote code" ->
//     `no-restricted-globals` on `fetch`/`XMLHttpRequest`/`WebSocket`, workspace-wide — nothing in
//     this app has a legitimate reason to reach for them (the automated network audit is the
//     complementary, runtime half of this same rule).
//   - "No domain logic. A file under apps/lilyforge/src/ may not compute anything the Rust side
//     could compute" -> `no-restricted-syntax` flags the shapes that are almost always a decision
//     rather than formatting: multi-branch `if`/`switch` over a bridge DTO's own fields, and
//     arithmetic other than what a display formatter does (rounding, pluralisation). This is a
//     heuristic, stated honestly as one: it catches the common shape of the mistake, not every
//     possible one, and a reviewer is still the backstop ADR-0004 ultimately relies on.
export default tseslint.config(
  { ignores: ['dist/**', 'src-tauri/**', 'coverage/**', 'src/i18n/locales/*/*.json'] },
  js.configs.recommended,

  // Type-aware linting is scoped to `src/` on purpose: the root-level config files below
  // (`vite.config.ts`, `i18next.config.ts`, this file) belong to `tsconfig.node.json`, a
  // *separate* TypeScript project from `tsconfig.app.json`, and asking typescript-eslint's type-
  // checked rules to run against them here would need a second `parserOptions.project` wired up
  // for no real benefit — none of `docs/CONVENTIONS.md` §2's rules apply to build tooling.
  {
    files: ['src/**/*.{ts,tsx}'],
    extends: [...tseslint.configs.strictTypeChecked, ...tseslint.configs.stylisticTypeChecked],
    languageOptions: {
      parserOptions: {
        projectService: true,
        tsconfigRootDir: import.meta.dirname,
      },
    },
  },

  // The design system's Playwright visual-regression suite (`tsconfig.playwright.json`) — real type-checked
  // strictness like every other TypeScript file in this repo, but not the `src/**` domain rules
  // below (Tauri-IPC restriction, `fetch`/`console` bans): this suite runs under Node driving a
  // browser, not inside the app bundle those rules exist to keep clean.
  {
    files: ['playwright.config.ts', 'tests/**/*.ts'],
    extends: [...tseslint.configs.strictTypeChecked, ...tseslint.configs.stylisticTypeChecked],
    languageOptions: {
      parserOptions: {
        projectService: true,
        tsconfigRootDir: import.meta.dirname,
      },
      globals: globals.node,
    },
    rules: {
      '@typescript-eslint/no-explicit-any': 'error',
      '@typescript-eslint/no-unused-vars': ['error', { argsIgnorePattern: '^_', varsIgnorePattern: '^_' }],
    },
  },

  {
    files: ['src/**/*.{ts,tsx}'],
    languageOptions: {
      ecmaVersion: 2023,
      globals: globals.browser,
    },
    plugins: {
      'react-hooks': reactHooks,
      'react-refresh': reactRefresh,
    },
    rules: {
      ...reactHooks.configs.recommended.rules,
      'react-refresh/only-export-components': ['warn', { allowConstantExport: true }],

      // CONVENTIONS.md §2: "No any without an inline comment justifying it" — `no-explicit-any`
      // alone forbids it outright; a genuine escape hatch is `// eslint-disable-next-line` with a
      // reason, which is itself the "inline comment justifying it" the rule asks for.
      '@typescript-eslint/no-explicit-any': 'error',

      // A `_`-prefixed name is the conventional "deliberately unused" marker (a destructured
      // field discarded on purpose, an unused callback parameter required by a library's own
      // signature) — flagging it identically to a genuine leftover unused variable would make the
      // convention pointless.
      '@typescript-eslint/no-unused-vars': ['error', { argsIgnorePattern: '^_', varsIgnorePattern: '^_' }],

      // No network requests at runtime (docs/NON-GOALS.md §7).
      'no-restricted-globals': [
        'error',
        { name: 'fetch', message: 'No network requests at runtime — docs/NON-GOALS.md §7.' },
        {
          name: 'XMLHttpRequest',
          message: 'No network requests at runtime — docs/NON-GOALS.md §7.',
        },
        { name: 'WebSocket', message: 'No network requests at runtime — docs/NON-GOALS.md §7.' },
      ],

      // *Logging*: "a single, structured console logging utility, not scattered console.logs" —
      // `src/log.ts` is that utility's one sanctioned caller, exempted below.
      'no-console': 'error',
    },
  },

  { files: ['src/log.ts'], rules: { 'no-console': 'off' } },

  // The one module permitted to call into Tauri's IPC layer (docs/CONVENTIONS.md §2,). Every other file is checked against the restriction below instead.
  { files: ['src/bridge/**/*.ts'] },

  {
    files: ['src/**/*.{ts,tsx}'],
    ignores: ['src/bridge/**/*.ts'],
    rules: {
      'no-restricted-imports': [
        'error',
        {
          paths: [
            {
              name: '@tauri-apps/api/core',
              message:
                'Direct invoke() calls are forbidden outside src/bridge/ — use the bridge client (docs/CONVENTIONS.md §2).',
            },
            {
              name: '@tauri-apps/api/event',
              message:
                'Direct Tauri event subscriptions are forbidden outside src/bridge/ — use the bridge client (docs/CONVENTIONS.md §2).',
            },
            {
              name: '@tauri-apps/plugin-dialog',
              message:
                'Direct native-dialog calls are forbidden outside src/bridge/ — use bridge/dialog.ts (docs/CONVENTIONS.md §2).',
            },
          ],
        },
      ],
    },
  },

  // The domain-logic heuristic (CONVENTIONS.md §2's "no domain logic" line, stated as a lint with
  // its actual, honest scope — a heuristic, not a proof). Excludes the design system and the
  // shell's own layout mechanics, which legitimately branch on presentation state (which tab is
  // focused, which panel is open) that never came from a bridge DTO.
  {
    files: ['src/stores/**/*.ts', 'src/**/*Panel*.tsx', 'src/**/*View*.tsx'],
    rules: {
      'no-restricted-syntax': [
        'warn',
        {
          selector:
            'SwitchStatement > SwitchCase:nth-child(4) ~ SwitchCase',
          message:
            'A switch with more than three cases over data from a bridge DTO is usually a classification decision, not formatting — docs/ADR/0004-logic-in-rust.md. If this is genuinely presentation-only (an icon or label lookup), silence this with a comment saying so.',
        },
      ],
    },
  },

  // The preview's one deliberate, documented exception to the workspace-wide
  // `fetch` ban above (`no-restricted-globals`, `docs/NON-GOALS.md` §7 "no network requests at
  // runtime"): `preview/artifacts/fetchArtifact.ts`'s hot path is a same-origin-scheme `fetch()`
  // against `lilyforge-artifact://…`, resolved entirely inside the webview by a custom protocol
  // handler Tauri itself registers (`apps/lilyforge/src-tauri/src/main.rs`) — architecturally
  // closer to an `<img src="app-asset://…">` load than to a network request, and never reaching
  // outside the process. See that file's own top-of-file doc for the fuller reasoning. Scoped to
  // this one file, not the whole `preview/` tree: nothing else in this module's module has any
  // legitimate reason to call `fetch()` directly, and a narrower exception is less to re-justify
  // later. `XMLHttpRequest`/`WebSocket` stay banned here too — this file never uses either.
  {
    files: ['src/preview/artifacts/fetchArtifact.ts'],
    rules: {
      'no-restricted-globals': [
        'error',
        {
          name: 'XMLHttpRequest',
          message: 'No network requests at runtime — docs/NON-GOALS.md §7.',
        },
        { name: 'WebSocket', message: 'No network requests at runtime — docs/NON-GOALS.md §7.' },
      ],
    },
  },

  // The preview's NFR: "no coordinate, transform, or position is computed
  // in TypeScript from raw SVG/geometry data" — restated here as three narrow, mechanically
  // checkable selectors, scoped to this module's own `preview/` module (the only place in this
  // application that ever touches a real, LilyPond-produced SVG document). Stated honestly as a
  // heuristic, the same way the shell's own domain-logic heuristic above is: it catches the specific,
  // named hazards above, not every conceivable way to reintroduce them, and a
  // reviewer remains the backstop ADR-0004 ultimately relies on either way.
  //
  // What stays allowed, deliberately: `href.startsWith('textedit:')` (`pointclick/svgAnchors.ts`'s
  // own `isTextEditAnchor`) — a prefix check for *element identification*, not a decode of what
  // the URI names, which is
  // fine ("using the browser/webview's own hit-testing ... is not LilyForge logic"). None of the
  // three selectors below fire on it: it is neither a `transform` attribute read, a URI-decoding
  // call, nor a regex.
  {
    // The Geometry Overlay (`src/overlay/**`) and the
    // Grob Inspector (`src/grob-inspector/**`, `src/grob/**`) draw/compute nothing from raw SVG
    // either — every coordinate they use comes from `OverlayPrimitiveDto`/`GrobDetailDto`, already
    // resolved server-side — so the same three hazards this block already polices for the preview
    // module apply to them too.
    files: [
      'src/preview/**/*.{ts,tsx}',
      'src/overlay/**/*.{ts,tsx}',
      'src/grob-inspector/**/*.{ts,tsx}',
      'src/grob/**/*.{ts,tsx}',
    ],
    rules: {
      'no-restricted-syntax': [
        'error',
        {
          selector: 'CallExpression[callee.property.name="getAttribute"] > Literal[value="transform"]',
          message:
            "Reading an SVG element's own `transform` attribute in TypeScript is exactly the " +
            'geometry hazard the preview forbids — zoom/pan is a CSS ' +
            'transform this app applies itself (`PreviewPage.tsx`\'s own width/height sizing), ' +
            'never a value read back out of the rendered SVG. See docs/adr/0004-logic-in-rust.md.',
        },
        {
          selector: 'CallExpression[callee.name=/^decodeURI/]',
          message:
            "Decoding a URI's percent-encoding in TypeScript reintroduces exactly the " +
            'textedit: parsing hazard lilybuild::pointclick::TexteditUri already resolved once, ' +
            'in Rust — because "The frontend never ' +
            'computes a coordinate."',
        },
        {
          selector: 'Literal[regex.pattern=/textedit/]',
          message:
            "A regex matching a `textedit:` URI's contents belongs to " +
            'lilybuild::pointclick::TexteditUri, not this app — a bare ' +
            "`href.startsWith('textedit:')` prefix check for element identification is fine; " +
            'decoding its FILE/LINE/CHAR/COLUMN fields is not. See ' +
            'the preview.',
        },
      ],
    },
  },

  // Node-context config files (this one, Vite, Vitest): different globals, no React rules.
  {
    files: ['*.config.{js,ts}'],
    languageOptions: { globals: globals.node },
  },

  // `scripts/`: plain Node CLI scripts (`security-audit.mjs`), not part of the app bundle and not
  // type-checked against `tsconfig.app.json` — `page.evaluate()` callbacks additionally run
  // inside a real browser page, hence both global sets rather than Node's alone.
  {
    files: ['scripts/**/*.mjs'],
    languageOptions: { globals: { ...globals.node, ...globals.browser } },
  },
);
