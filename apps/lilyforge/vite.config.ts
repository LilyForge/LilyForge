/// <reference types="vitest/config" />
// SPDX-License-Identifier: GPL-3.0-or-later

import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

// docs/NON-GOALS.md §7 / docs/ARCHITECTURE.md §11: no CDN assets, no remote fonts, no remote
// code. Every dependency below is bundled from `node_modules`; nothing here fetches from a
// network origin, in dev or in the production build. the editor:
// Monaco is bundled the same way — its one worker (`src/editor/monaco/setup.ts`) is imported via
// Vite's native `?worker` module query, which Vite recognises and bundles as a local build asset,
// no third-party plugin involved. That plugin
// route was tried first and dropped: every `vite-plugin-monaco-editor-*` package on the registry
// assumes `esbuild` is always resolvable from a Vite install (true through Vite 7, false since
// Vite 8 moved to Rolldown) and, once that was worked around, still mis-resolved this
// `monaco-editor` version's own `package.json` `exports` map, doubling the worker's path
// (`esm/vs/esm/vs/editor/editor.worker.js`) — two real incompatibilities, not configuration
// mistakes, and Vite's native worker support needs neither fix. Verified CDN-free by
// `scripts/security-audit.mjs` with an active editor session, not merely asserted here.
export default defineConfig({
  plugins: [react()],

  // This app is browser code, full stop — the Tauri webview, never Node — but Vite/Vitest's
  // default export-condition resolution otherwise depends on which command is running (`vite
  // build`/`vite dev` prefer `browser`; `vitest` prefers `node`), which is exactly what made
  // `vscode-jsonrpc/browser` fail to resolve under `vitest` alone: its own `package.json` only
  // declares a `browser` condition for that subpath. Pinning the condition here makes every
  // command resolve the same graph, not just production.
  resolve: {
    conditions: ['browser'],
    // Monaco carries its own copy of DOMPurify, older than the one it declares, so updating the
    // package alone fixes nothing that ships. This is how Monaco names that copy; the bundle then
    // holds the `dompurify` in `package.json`, which `scripts/check-bundle-budget.mjs` verifies.
    alias: [{ find: /^\.\/dompurify\/dompurify\.js$/, replacement: 'dompurify' }],
  },

  // Tauri expects a fixed, predictable dev server port (tauri.conf.json's `build.devUrl`); it
  // fails fast rather than silently picking another one if 1420 is already in use.
  server: {
    port: 1420,
    strictPort: true,
    headers: { 'Content-Security-Policy': "frame-ancestors 'none'" },
  },
  // Tauri needs the value of its own environment variables to be inlined during the build for
  // some platform-specific asset handling; `envPrefix` restricts *this app's own* `import.meta.env`
  // exposure to variables explicitly namespaced `VITE_` or `TAURI_`, never the whole process
  // environment.
  envPrefix: ['VITE_', 'TAURI_'],

  build: {
    // Tauri's own minimum-supported webview versions (per `docs/DEPENDENCIES.md`'s frontend
    // section): WKWebView, WebView2 and WebKitGTK all understand `es2021` natively, so targeting
    // it avoids down-levelling syntax three current engines already support.
    target: ['es2021', 'chrome105', 'safari13'],
    // Debug symbols in dev builds only; a release build ships no source maps, matching the
    // restrictive posture the rest of the design asks for.
    sourcemap: !!process.env.TAURI_DEBUG,
    outDir: 'dist',
    emptyOutDir: true,
  },

  test: {
    environment: 'jsdom',
    globals: false,
    setupFiles: ['./src/test/setup.ts'],
    css: true,
    // `tests/visual/**` is the design system's Playwright suite (`playwright.config.ts`) — `*.spec.ts`
    // would otherwise also match Vitest's own default `include` glob, and Playwright's `test`/
    // `expect` are not Vitest's.
    exclude: ['node_modules/**', 'tests/visual/**'],
    coverage: {
      provider: 'v8',
      reporter: ['text', 'html'],
      include: ['src/**/*.{ts,tsx}'],
      exclude: ['src/**/*.d.ts', 'src/i18n/locales/**', 'src/test/**'],
    },
  },
});
