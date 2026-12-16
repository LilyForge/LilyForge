// SPDX-License-Identifier: MIT OR Apache-2.0

/**
 * Canonical real-desktop WebdriverIO harness. Tauri 2.11's official documentation (consulted
 * 2026-08-21) recommends `@wdio/tauri-service`; its embedded provider drives WKWebView,
 * WebView2 and WebKitGTK without a platform-specific external driver. The application binary
 * must be built with Cargo feature `e2e`, the only build that contains the embedded endpoint.
 */

import { mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
const executable = process.platform === 'win32' ? 'lilyforge-desktop.exe' : 'lilyforge-desktop';
const appBinaryPath = process.env.LILYFORGE_E2E_BINARY ?? resolve('../target/debug', executable);
const resultsDirectory = resolve(process.env.LILYFORGE_E2E_RESULTS ?? './results');
const suiteArgument = process.argv.indexOf('--suite');
const suite = process.env.LILYFORGE_E2E_SUITE
  ?? (suiteArgument >= 0 ? process.argv[suiteArgument + 1] : undefined)
  ?? 'smoke';
const reportSuite = process.env.LILYFORGE_E2E_REPORT_SUITE ?? suite;
const stateDirectory = resolve(resultsDirectory, 'state', suite);
const recoveryPhase = process.env.LILYFORGE_E2E_RECOVERY_PHASE;
const startedAt = new Date().toISOString();

export const config: WebdriverIO.Config = {
  runner: 'local',
  specs: ['./specs/**/*.spec.ts'],
  suites: {
    smoke: [
      './specs/app-launch.spec.ts',
      './specs/command-palette.spec.ts',
      './specs/search-panel.spec.ts',
      './specs/theme-and-locale.spec.ts',
      // Whether a real webview engine will frame a custom scheme at all. In
      // `smoke` because it needs neither a project nor a build — it writes its own documentation
      // tree — and because the answer must be known before a documentation panel is built on it.
      './specs/documentation-protocol.spec.ts',
    ],
    recovery: ['./specs/recovery/**/*.spec.ts'],
    // Real-project/real-build/real-protocol platform-boundary coverage — a separate
    // suite/launch from `recovery` so the two onPrepare seeds (a normal open
    // project vs. an unclean-exit marker that pulls up the Recovery Centre) never collide in one
    // launch. See `e2e/README.md` for why these three, not one-spec-per-IDE-feature.
    // `artifact-platform-actions.spec.ts` to this same suite rather than a
    // suite of its own: it needs exactly what the other two need — one real project, one real
    // build, real artifacts on disk — and a second launch would pay for that setup twice.
    project: [
      './specs/project/build-preview.spec.ts',
      './specs/project/artifact-platform-actions.spec.ts',
      './specs/project/external-change.spec.ts',
    ],
    'safe-mode': ['./specs/safe-mode/**/*.spec.ts'],
    // The authoring and proofreading workflows whose platform boundary only the real
    // application crosses — native audio opened inside the Tauri process, a performance trace
    // written by a real LilyPond through the real build scheduler at a Unicode path and read back
    // into real Monaco decorations, and a snippet inserted through Monaco's own snippet controller
    // under each engine. Listed in order: playback builds the untouched seed before Quick Insert
    // edits it. `e2e/README.md` says what is deliberately left to the Rust suites.
    authoring: ['./specs/authoring/playback.spec.ts', './specs/authoring/snippets.spec.ts'],
    full: ['./specs/**/*.spec.ts'],
  },
  maxInstances: 1,
  capabilities: [
    {
      browserName: 'tauri',
      'tauri:options': {
        application: appBinaryPath,
      },
    } as unknown as WebdriverIO.Capabilities,
  ],
  services: [
    [
      '@wdio/tauri-service',
      {
        appBinaryPath,
        driverProvider: 'embedded',
        env: {
          LILYFORGE_CONFIG_DIR: resolve(stateDirectory, 'config'),
          LILYFORGE_CACHE_DIR: resolve(stateDirectory, 'cache'),
          LILYFORGE_DATA_DIR: resolve(stateDirectory, 'data'),
        },
        logDir: resolve(resultsDirectory, 'logs'),
        startTimeout: 60_000,
        commandTimeout: 30_000,
      },
    ],
  ],
  logLevel: 'info',
  bail: 0,
  waitforTimeout: 15_000,
  connectionRetryTimeout: 90_000,
  connectionRetryCount: 1,
  framework: 'mocha',
  reporters: ['spec'],
  mochaOpts: {
    ui: 'bdd',
    timeout: 90_000,
  },
  onPrepare: () => {
    if (process.env.LILYFORGE_E2E_KEEP_STATE !== '1') {
      rmSync(stateDirectory, { recursive: true, force: true });
    }
    mkdirSync(resolve(resultsDirectory, 'screenshots'), { recursive: true });
    mkdirSync(resolve(resultsDirectory, 'logs'), { recursive: true });
    if (suite === 'recovery' && recoveryPhase === 'dirty') {
      const project = resolve(stateDirectory, 'project');
      mkdirSync(resolve(project, '.lilyforge'), { recursive: true });
      mkdirSync(resolve(stateDirectory, 'data'), { recursive: true });
      writeFileSync(resolve(project, 'score.ly'), '', 'utf8');
      writeFileSync(resolve(project, 'second.ly'), '', 'utf8');
      writeFileSync(
        resolve(project, '.lilyforge', 'session.json'),
        `${JSON.stringify({
          open_files: [{ path: 'score.ly', cursor: { line: 0, column: 0 }, scroll_line: 0 }],
          active_file: 'score.ly',
          trust: 'untrusted',
        })}\n`,
        'utf8',
      );
      writeFileSync(
        resolve(stateDirectory, 'data', 'recent-projects.json'),
        `${JSON.stringify({ entries: [{ root: project, last_opened_unix_ms: Date.now() }] })}\n`,
        'utf8',
      );
    }
    if (suite === 'project') {
      // Deliberately the same Unicode + em dash + spaced name 252's own manual macOS pass used
      // — one real path exercised the same way on every platform.
      const project = resolve(stateDirectory, 'Prova Progetto — 测试');
      mkdirSync(resolve(project, '.lilyforge'), { recursive: true });
      // `build/run`'s UI trigger has no per-call `entry` override — it always builds the
      // project's default entry point (`crates/lilyproject/src/model.rs`'s
      // `default_entry_point`), independent of which editor tab is active. A single root `.ly`
      // file avoids any ambiguity in which one that is. It's also deliberately large — many
      // voices, each individually sizeable, so page-breaking and collision avoidance (not just
      // note count) cost real engraving time — so a scripted "start, then immediately cancel"
      // has a genuine multi-second window on its first (necessarily uncached) build, regardless
      // of how fast the host machine is; the point-and-click/preview test runs a second,
      // uncancelled build of the same file afterward.
      // Calibrated directly against a real `lilypond` invocation (not guessed): 3 voices of 120
      // notes each compiles in ~2.6s on ordinary developer hardware — enough of a window for a
      // scripted cancel, not so much that a slower CI runner makes the suite painfully slow. An
      // earlier, far larger fixture (2000 notes × 6 voices) measured minutes, not seconds.
      const pitches = ["c'", "d'", "e'", "f'", "g'", "a'", "b'"] as const;
      const voice = (seed: number): string => Array.from({ length: 120 }, (_, index) =>
        `${pitches[(index + seed) % pitches.length]}32`).join(' ');
      const voices = Array.from({ length: 3 }, (_, index) => `{ ${voice(index)} }`).join('\n  ');
      writeFileSync(
        resolve(project, 'score.ly'),
        `\\version "2.26.0"\n<<\n  ${voices}\n>>\n`,
        'utf8',
      );
      // A second file purely so "clicking a file in the tree opens it" stays real coverage now
      // that `score.ly` is restored already-open (below). Deliberately `.ily`, not `.ly`:
      // `crates/lilyproject/src/include.rs`'s entry-point inference only ever considers
      // `extension() == Some("ly")`, so this cannot become a second candidate and re-introduce
      // the entry-point ambiguity the single-root fixture above exists to avoid.
      writeFileSync(
        resolve(project, 'notes.ily'),
        "% opened from the file tree by the E2E suite\nnotesA = { c'4 d'4 }\n",
        'utf8',
      );
      // Restore `score.ly` as the open, active file at launch rather than leaving the window
      // empty and making each spec click it out of the file tree. Real Windows evidence made this
      // load-bearing, not cosmetic: on Chromium/WebView2 the editor's input surface is a
      // `native-edit-context` div, and a WebDriver click — on the tree row *or* on the visible
      // `.view-lines` — never left Monaco actually focused, so neither a synthetic paste (even
      // with an explicit `el.focus()`) nor a typed character reached the document in
      // four separate runs. The same helpers work in the
      // `recovery` suite, whose seed (above) restores its file this way — and `build-preview`'s
      // point-and-click assertion proves the editor *does* take focus here once the app itself
      // focuses it. So the difference was never the editor: it was depending on WebDriver
      // click-to-focus, which is not what any of these specs set out to prove. Restoring the
      // session is also the more realistic launch state — it is what a returning user gets.
      writeFileSync(
        resolve(project, '.lilyforge', 'session.json'),
        `${JSON.stringify({
          open_files: [{ path: 'score.ly', cursor: { line: 0, column: 0 }, scroll_line: 0 }],
          active_file: 'score.ly',
          trust: 'untrusted',
        })}\n`,
        'utf8',
      );
      mkdirSync(resolve(stateDirectory, 'data'), { recursive: true });
      writeFileSync(
        resolve(stateDirectory, 'data', 'recent-projects.json'),
        `${JSON.stringify({ entries: [{ root: project, last_opened_unix_ms: Date.now() }] })}\n`,
        'utf8',
      );
    }
    if (suite === 'authoring') {
      // The same kind of path as the `project` suite, and the score the bridge's own end-to-end
      // proofreading test uses (named staves, a grace note, a quintuplet, a chord, a tie and a
      // transposing instrument), read from that fixture rather than copied, so there is one.
      const project = resolve(stateDirectory, 'Prova Autoriale — 测试');
      mkdirSync(resolve(project, '.lilyforge'), { recursive: true });
      writeFileSync(
        resolve(project, 'score.ly'),
        readFileSync(resolve('../crates/lilyplay/tests/fixtures/following.ly'), 'utf8'),
        'utf8',
      );
      // Restored open and active, for the reason the `project` seed gives above.
      writeFileSync(
        resolve(project, '.lilyforge', 'session.json'),
        `${JSON.stringify({
          open_files: [{ path: 'score.ly', cursor: { line: 0, column: 0 }, scroll_line: 0 }],
          active_file: 'score.ly',
          trust: 'untrusted',
        })}\n`,
        'utf8',
      );
      mkdirSync(resolve(stateDirectory, 'data'), { recursive: true });
      writeFileSync(
        resolve(stateDirectory, 'data', 'recent-projects.json'),
        `${JSON.stringify({ entries: [{ root: project, last_opened_unix_ms: Date.now() }] })}\n`,
        'utf8',
      );
    }
    if (suite === 'safe-mode') {
      // A seeded unclean-exit marker with `consecutive_unclean_starts` already at the suggestion
      // threshold (crates/lilyproject/src/recovery.rs's `SessionMarker` — plain snake_case field
      // names on the wire, `#[serde(deny_unknown_fields)]` with no `rename_all` on the struct
      // itself, confirmed by reading the struct directly rather than assumed) — one real launch
      // is enough to exercise both the ordinary Recovery Centre open and the Start-in-Safe-Mode
      // banner, instead of three real forced kills.
      const recoveryDir = resolve(stateDirectory, 'data', 'recovery');
      mkdirSync(recoveryDir, { recursive: true });
      writeFileSync(
        resolve(recoveryDir, 'session.json'),
        `${JSON.stringify({
          schema_version: 1,
          session_id: 'seeded',
          state: 'running',
          started_unix_ms: 0,
          application_version: '0.0.0',
          consecutive_unclean_starts: 2,
        })}\n`,
        'utf8',
      );
    }
  },
  before: async () => {
    // The embedded provider uses Tauri window labels as WebDriver handles. Selecting the one
    // application window explicitly prevents the service from probing its optional advanced
    // IPC plugin before every ordinary element command.
    await browser.switchToWindow('main');
  },
  afterTest: async (test, _context, result) => {
    if (result.error) {
      const name = test.title.replaceAll(/[^a-z0-9]+/gi, '-').toLowerCase();
      await browser.saveScreenshot(resolve(resultsDirectory, 'screenshots', `${name}.png`));
    }
  },
  onComplete: (exitCode) => {
    writeFileSync(
      resolve(resultsDirectory, 'desktop-validation-report.json'),
      `${JSON.stringify(
        {
          schemaVersion: 1,
          platform: process.platform,
          architecture: process.arch,
          suite: reportSuite,
          startedAt,
          finishedAt: new Date().toISOString(),
          status: exitCode === 0 ? 'pass' : 'fail',
          exitCode,
          applicationBinary: executable,
          driverProvider: 'embedded',
        },
        null,
        2,
      )}\n`,
      'utf8',
    );
  },
};
