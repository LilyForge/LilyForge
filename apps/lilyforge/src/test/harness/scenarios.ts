// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Named, deterministic states the
 * Playwright visual-regression suite (`tests/visual/*.spec.ts`) screenshots. Every scenario here
 * is reached by mocking bridge responses (`test/mockBridgeClient.ts`) and, where a scenario needs
 * a workbench arrangement rather than a single panel, invoking the exact same
 * `shell/workbench/presets.ts` actions a real user's click would — never a fixture that reaches
 * into a store a real user interaction could not itself reach.
 *
 * **Honest scope note** (the design system's own Testing section: fixtures are presentation-only, never proof
 * of domain correctness): `inspection`/`debugging` below apply the real Inspection/Debugging
 * layout presets, so the *panel arrangement* they screenshot is real — but neither seeds an actual
 * selected grob, provenance chain or collision finding, so both render their panels' own honest
 * empty states rather than populated data. Extending them with real
 * `trace/provenance`/`trace/collisions` fixture responses is the next step, not
 * done here.
 */

import { PROJECT, FILES, HISTORY, SOURCE, GLOBAL_LAYOUT_SOURCE } from './projectFixture.js';
import {
  COLLISIONS,
  EXPLANATION,
  GROBS,
  METADATA,
  PLATFORM_CAPABILITY,
  SPACING,
} from './debuggerFixture.js';
import { INSTRUMENTATION_CATALOG, QUARTET_PREVIEW, TEMPLATES } from './wizardFixture.js';

import type { BridgeClient } from '@lilyforge/lilybridge-client';

export type ScenarioId =
  | 'authoring'
  | 'inspection'
  | 'debugging'
  | 'dialogs'
  | 'project'
  | 'diagnostics'
  | 'instrumented'
  | 'playback'
  | 'settings'
  | 'wizard';

export interface Scenario {
  id: ScenarioId;
  /** Bridge responses this scenario's startup sequence needs — see `app.tsx`'s own startup
   * effect for the exact three calls every scenario must answer to reach a settled, non-loading
   * shell: `project/restore-session`, `build/toolchain`, and (only where a scenario opens
   * Settings) `settings/get`/`settings/schema`. */
  handlers: Record<string, unknown>;
  /** Run once, after the shell has mounted with a live `DockviewApi` — a workbench preset
   * application, opening a dialog, anything a real user action would also trigger. Receives the
   * scenario's own mock bridge client, so a scenario can drive a real store action
   * (`ProjectStore.restoreSession`) rather than writing the state that action would have produced. */
  afterMount?: (client: BridgeClient) => void | Promise<void>;
}

/** The Settings dialog's bridge answers: the values in a real user configuration, who set them, when
 * each applies, and the fonts of a Mac with two code fonts installed. */
function settingsHandlers(): Record<string, unknown> {
  const applies = [
    ['appearance.locale', 'immediate'],
    ['appearance.theme', 'immediate'],
    ['build.auto-build-on-save', 'immediate'],
    ['build.profile', 'next-build'],
    ['documentation.root', 'immediate'],
    ['editor.font-family', 'immediate'],
    ['editor.font-ligatures', 'immediate'],
    ['editor.font-size', 'immediate'],
    ['editor.inlay-hints', 'immediate'],
    ['editor.minimap', 'immediate'],
    ['editor.render-whitespace', 'immediate'],
    ['editor.tab-size', 'immediate'],
    ['editor.word-wrap', 'immediate'],
    ['log.file', 'restart-application'],
    ['log.format', 'restart-application'],
    ['log.level', 'restart-application'],
    ['playback.backend', 'immediate'],
    ['playback.device', 'immediate'],
    ['playback.soundfont', 'immediate'],
    ['playback.speed', 'immediate'],
    ['playback.volume', 'immediate'],
    ['position_encoding', 'restart-project'],
    ['toolchain.binary', 'next-build'],
    ['toolchain.targets', 'next-build'],
    ['watcher.debounce_ms', 'restart-project'],
    ['watcher.queue_capacity', 'restart-project'],
  ].map(([key, when]) => ({ key, applies: when }));
  const value = {
    appearance: { theme: 'light', locale: 'en' },
    editor: {
      'font-size': 14,
      'font-family': 'JetBrains Mono',
      'font-ligatures': true,
      'tab-size': 2,
      'word-wrap': 'off',
      minimap: false,
      'render-whitespace': false,
      'inlay-hints': 'on',
    },
    build: { 'auto-build-on-save': true },
    toolchain: { binary: '/opt/homebrew/bin/lilypond', targets: { 'parts/violin.ly@release': '/opt/lilypond-2.24.4/bin/lilypond' } },
    documentation: { root: '/Users/composer/Downloads/share' },
    playback: { backend: 'synthesizer', speed: 80, volume: -6 },
    log: { level: 'info', format: 'compact' },
    watcher: { debounce_ms: 204, queue_capacity: 64 },
    position_encoding: 'utf-8',
  };
  const origins = [
    ['appearance.theme', 'user'],
    ['appearance.locale', 'user'],
    ['editor.font-size', 'user'],
    ['editor.font-family', 'user'],
    ['editor.font-ligatures', 'user'],
    ['build.auto-build-on-save', 'workspace'],
    ['toolchain.binary', 'workspace'],
    ['toolchain.targets.parts/violin.ly@release', 'workspace'],
    ['documentation.root', 'user'],
    ['playback.speed', 'user'],
    ['playback.volume', 'user'],
    ['watcher.debounce_ms', 'user'],
    ['position_encoding', 'user'],
  ].map(([key, layer]) => ({ key, layer }));
  return {
    'settings/get': { value, origins },
    'settings/schema': { schema: { type: 'object', properties: {} }, applies, scopes: ['user', 'workspace'] },
    'settings/set': { value, origins },
    'settings/fonts': {
      families: [
        { name: 'Andale Mono', monospaced: true, ligatures: false },
        { name: 'Courier New', monospaced: true, ligatures: false },
        { name: 'Fira Code', monospaced: true, ligatures: true },
        { name: 'Helvetica Neue', monospaced: false, ligatures: false },
        { name: 'JetBrains Mono', monospaced: true, ligatures: true },
        { name: 'Menlo', monospaced: true, ligatures: false },
        { name: 'Monaco', monospaced: true, ligatures: false },
        { name: 'PT Mono', monospaced: true, ligatures: false },
      ],
    },
    // One installed family of two variants, so the Appearance category shows installed themes
    // beside the built-in ones (`docs/THEMES.md`).
    'themes/list': {
      directory: '/Users/composer/Library/Application Support/LilyForge/themes',
      themes: [
        {
          id: 'nord/dark',
          family: 'nord',
          'family-name': 'Nord',
          name: 'Nord Dark',
          author: 'Arctic Ice Studio',
          base: 'dark',
          properties: {
            '--color-surface-content': '#2e3440',
            '--color-surface-panel': '#3b4252',
            '--color-surface-app': '#434c5e',
            '--color-border': '#4c566a',
            '--color-accent': '#88c0d0',
          },
        },
        {
          id: 'nord/light',
          family: 'nord',
          'family-name': 'Nord',
          name: 'Nord Light',
          author: 'Arctic Ice Studio',
          base: 'light',
          properties: {
            '--color-surface-content': '#eceff4',
            '--color-surface-panel': '#e5e9f0',
            '--color-surface-app': '#d8dee9',
            '--color-border': '#c2cad8',
            '--color-accent': '#5e81ac',
          },
        },
      ],
      problems: [],
    },
  };
}

/**
 * A proofreading session for the `playback` scenario: a string quartet paused in bar 23, the
 * second violin muted and the cello soloed. `playback/control` answers like the bridge — after a
 * short delay, with the state the transport then reports — so dragging the position slider in the
 * harness exercises the same request coalescing the IDE relies on.
 */
function playbackHandlers(): Record<string, unknown> {
  const tracks = [
    { index: 0, name: null, instrument: null, channels: [], notes: 0 },
    { index: 1, name: 'violinI:', instrument: 'violin', channels: [0], notes: 412 },
    { index: 2, name: 'violinII:', instrument: 'violin', channels: [1], notes: 388 },
    { index: 3, name: 'viola:', instrument: 'viola', channels: [2], notes: 301 },
    { index: 4, name: 'cello:', instrument: 'cello', channels: [3], notes: 276 },
  ];
  const state = {
    'session-id': '1',
    transport: 'paused' as string,
    micros: 83_450_000,
    'duration-micros': 214_800_000,
    bar: 23,
    beat: 3,
    signature: [3, 4],
    'tempo-bpm': 72,
    'speed-percent': 100,
    'volume-db': 0,
    muted: [2],
    soloed: [4],
    'late-blocks': 0,
    following: {
      state: 'exact',
      origins: [],
      unmapped: 0,
    },
  };
  const beatMicros = 60_000_000 / 72;
  const settle = () => {
    const beats = Math.floor(state.micros / beatMicros);
    state.bar = Math.floor(beats / 3) + 1;
    state.beat = (beats % 3) + 1;
    return { ...state };
  };
  return {
    'playback/open': {
      status: 'opened',
      session: {
        'session-id': '1',
        'build-id': '7',
        'target-id': 'intermezzo-a.ly@preview',
        'artifact-id': 'midi-7',
        score: 0,
        scores: 1,
        tracks,
        following: { state: 'exact', mapped: 1377, total: 1377 },
        // `crates/lilybridge/src/domain/playback.rs::interpretation_dto`'s own as-written notice.
        interpretation: {
          mode: 'as-written',
          notice:
            'Playing the MIDI LilyPond writes as the score is written. Articulations sound; slurs, ornaments, tremolos, glissandi and fermatas do not.',
        },
        output: {
          backend: 'synthesizer',
          'device-id': 'default',
          'device-name': 'MacBook Pro Speakers',
          voice: { kind: 'proofreading' },
        },
        state: settle(),
      },
    },
    'playback/control': async (params: { action: string; micros?: number; percent?: number; db?: number }) => {
      await new Promise((resolve) => {
        setTimeout(resolve, 15);
      });
      if (params.action === 'seek' && params.micros !== undefined) state.micros = params.micros;
      if (params.action === 'speed' && params.percent !== undefined) state['speed-percent'] = params.percent;
      if (params.action === 'volume' && params.db !== undefined) state['volume-db'] = params.db;
      if (params.action === 'play') state.transport = 'playing';
      if (params.action === 'pause') state.transport = 'paused';
      if (params.action === 'stop') {
        state.transport = 'stopped';
        state.micros = 0;
      }
      return settle();
    },
    'playback/close': {},
    'pointclick/at-source': { regions: [] },
  };
}

const BASE_HANDLERS: Record<string, unknown> = {
  'project/read-file': (params: { path: string }) => ({
    content: params.path === 'include/global-layout.ily' ? GLOBAL_LAYOUT_SOURCE : SOURCE,
    'line-ending': 'lf', 'has-bom': false,
  }),
  'ls/reset-workspace': { capabilities: {} },
  'ls/initialized': null,
  'ls/textDocument/didOpen': null,
  'ls/textDocument/didChange': null,
  'ls/textDocument/didClose': null,
  'ls/textDocument/documentSymbol': [],
  'ls/textDocument/foldingRange': [],
  'ls/textDocument/inlayHint': [],
  'ls/textDocument/semanticTokens/full': { data: [] },
  'ls/textDocument/codeLens': [],
  'ls/textDocument/codeAction': [],
  'recovery/record': {},
  'ls/textDocument/documentLink': [],
  'recovery/status': {
    entries: [], 'previous-exit': 'clean', 'consecutive-unclean-starts': 0,
    'safe-mode': false, 'suggest-safe-mode': false,
  },
  'project/restore-session': { project: null, layout: null },
  'build/toolchain': { toolchain: null },
  // `stores/buildStore.ts::init` (called unconditionally from `Shell.tsx` on mount) loads the
  // toolchain list and the queue/history snapshot regardless of whether a project is open.
  'build/toolchain-list': { toolchains: [] },
  'build/queue': { queue: [], history: [] },
  // `explorer/tree/ProjectExplorer.tsx` refreshes unconditionally whenever a bridge client
  // exists, regardless of whether a project is open — real behaviour every scenario's mock
  // client must answer the same way a real, project-less backend would.
  'project/list-files': { files: [] },
};

export const SCENARIOS: Readonly<Record<ScenarioId, Scenario>> = {
  authoring: {
    id: 'authoring',
    handlers: BASE_HANDLERS,
  },
  inspection: {
    id: 'inspection',
    handlers: BASE_HANDLERS,
    afterMount: async () => {
      const { applyWorkbenchPreset } = await import('../../shell/workbench/presets.js');
      applyWorkbenchPreset('inspection');
    },
  },
  debugging: {
    id: 'debugging',
    handlers: BASE_HANDLERS,
    afterMount: async () => {
      const { applyWorkbenchPreset } = await import('../../shell/workbench/presets.js');
      applyWorkbenchPreset('debugging');
    },
  },
  /**
   * The populated workbench: a project open, a file tree, two editor tabs on real Monaco models,
   * and a finished build with diagnostics. Every other scenario here screenshots an application
   * with nothing in it, which left the surfaces a user actually spends the day in — the tree, the
   * editor chrome, the problems list, the build log — outside visual regression entirely.
   */
  project: {
    id: 'project',
    handlers: {
      ...BASE_HANDLERS,
      'project/restore-session': { project: PROJECT, layout: null },
      'project/list-files': { files: FILES },
      'build/queue': { queue: [], history: HISTORY },
    },
    afterMount: async (client) => {
      // Through the store's own `restoreSession`, not by writing `project` into the store: the
      // shell mounts `Shell` directly here, and it is `app.tsx` — not `Shell` — that runs the
      // startup sequence, so without this the mocked `project/restore-session` response is never
      // requested by anything and every project-aware panel renders its project-less state.
      const { useProjectStore } = await import('../../stores/projectStore.js');
      await useProjectStore.getState().restoreSession(client);

      const monaco = await import('monaco-editor');
      const { useTabsStore } = await import('../../editor/tabs/tabsStore.js');
      const groupId = useTabsStore.getState().groups[0]?.id;
      if (!groupId) {
        throw new Error('harness: the editor area has no group to open a document in');
      }
      // Opened through the store's own `openInGroup`, on real `ITextModel`s, because the point is
      // to screenshot the editor as it actually renders — a fake tab with no model would prove
      // the tab strip and nothing about Monaco's own theming, which is most of what an editor
      // looks like.
      for (const [path, source] of [
        ['intermezzo-a.ly', SOURCE],
        ['include/global-layout.ily', GLOBAL_LAYOUT_SOURCE],
      ] as const) {
        const uri = monaco.Uri.file(`${PROJECT.root}/${path}`);
        const model = monaco.editor.getModel(uri) ?? monaco.editor.createModel(source, 'lilypond', uri);
        useTabsStore.getState().openInGroup(groupId, {
          path,
          model,
          savedVersionId: model.getAlternativeVersionId(),
          lineEnding: 'lf',
          hasBom: false,
        });
      }
      // The *active* tab carries the unsaved edits, deliberately: that is the combination the tab
      // strip got wrong (it drew the dirty dot and the close cross stacked on top of each other),
      // so it is the one worth having in a screenshot. The clean, inactive tab beside it covers
      // the other state.
      const dirty = useTabsStore.getState().documents['intermezzo-a.ly'];
      dirty?.model.applyEdits([
        {
          range: new monaco.Range(1, 1, 1, 1),
          text: '% edited, not yet saved\n',
        },
      ]);
      useTabsStore.getState().setActiveTab(groupId, 'intermezzo-a.ly');
    },
  },
  /**
   * The same populated project, with the bottom dock in front and its Problems tab showing. The
   * build log and the problems list are the two densest surfaces this application has and neither
   * had ever been screenshotted with anything in it — which is how the Output panel came to render
   * 246px of log inside a 189px group, with the overflow neither scrollable nor reachable.
   */
  diagnostics: {
    id: 'diagnostics',
    handlers: {
      ...BASE_HANDLERS,
      'project/restore-session': { project: PROJECT, layout: null },
      'project/list-files': { files: FILES },
      'build/queue': { queue: [], history: HISTORY },
    },
    afterMount: async (client) => {
      const { useProjectStore } = await import('../../stores/projectStore.js');
      await useProjectStore.getState().restoreSession(client);
      const { focusWorkbenchPanel } = await import('../../shell/workbench/actions.js');
      focusWorkbenchPanel('bottomPanel');
    },
  },
  /**
   * A project with an *instrumented* build behind it, so every diagnostic panel gets past its
   * "no instrumented build yet" gate and renders its actual interior. Which panel is in front is
   * chosen by the design, not here (`tests/visual/debugger-panels.spec.ts` walks all six).
   */
  instrumented: {
    id: 'instrumented',
    handlers: {
      ...BASE_HANDLERS,
      'project/restore-session': { project: PROJECT, layout: null },
      'project/list-files': { files: FILES },
      'build/queue': { queue: [], history: HISTORY },
      'trace/collisions': COLLISIONS,
      'trace/spacing': SPACING,
      'trace/explain': EXPLANATION,
      'trace/platform-capability': PLATFORM_CAPABILITY,
      'grob/query': GROBS,
      'project/metadata': METADATA,
    },
    afterMount: async (client) => {
      const { useProjectStore } = await import('../../stores/projectStore.js');
      await useProjectStore.getState().restoreSession(client);

      // A file has to be open: the Metadata Explorer takes its source from the active editor tab,
      // so with no tab it renders "no file open" no matter how much instrumented data is behind
      // it — which is what the first screenshot of it showed.
      const monaco = await import('monaco-editor');
      const { useTabsStore } = await import('../../editor/tabs/tabsStore.js');
      const groupId = useTabsStore.getState().groups[0]?.id;
      if (!groupId) {
        throw new Error('harness: the editor area has no group to open a document in');
      }
      const model = monaco.editor.createModel(SOURCE, 'lilypond');
      useTabsStore.getState().openInGroup(groupId, {
        path: 'intermezzo-a.ly',
        model,
        savedVersionId: model.getAlternativeVersionId(),
        lineEnding: 'lf',
        hasBom: false,
      });

      // The debugging preset's own dock height (`shell/workbench/presets.ts`). These panels are
      // tables and evidence lists; at the authoring preset's 220px a screenshot of one shows three
      // rows and proves nothing about how the rest of it lays out.
      const { applyWorkbenchPreset } = await import('../../shell/workbench/presets.js');
      applyWorkbenchPreset('debugging');
    },
  },
  /** The Playback panel with a session open (`playbackHandlers` above). */
  playback: {
    id: 'playback',
    handlers: {
      ...BASE_HANDLERS,
      'project/restore-session': { project: PROJECT, layout: null },
      'project/list-files': { files: FILES },
      'build/queue': { queue: [], history: HISTORY },
      ...playbackHandlers(),
    },
    afterMount: async (client) => {
      const { useProjectStore } = await import('../../stores/projectStore.js');
      await useProjectStore.getState().restoreSession(client);
      const { usePlaybackStore } = await import('../../playback/playbackStore.js');
      await usePlaybackStore.getState().open(client, '7', 0);
      const { focusWorkbenchPanel } = await import('../../shell/workbench/actions.js');
      focusWorkbenchPanel('playback');
    },
  },
  /** The Settings dialog with a project open, on its Editor category. */
  settings: {
    id: 'settings',
    handlers: {
      ...BASE_HANDLERS,
      'project/restore-session': { project: PROJECT, layout: null },
      'project/list-files': { files: FILES },
      'build/queue': { queue: [], history: HISTORY },
      ...settingsHandlers(),
    },
    afterMount: async (client) => {
      const { useProjectStore } = await import('../../stores/projectStore.js');
      await useProjectStore.getState().restoreSession(client);
      const { useSettingsStore } = await import('../../stores/settingsStore.js');
      await useSettingsStore.getState().load(client);
      const { useSettingsUiStore } = await import('../../stores/settingsUiStore.js');
      useSettingsUiStore.getState().open();
    },
  },
  /** The new-project wizard as File > New Project opens it, over an empty workbench, answered with
   * the real templates, instrument catalogue and string quartet preview (`wizardFixture.ts`). */
  wizard: {
    id: 'wizard',
    handlers: {
      ...BASE_HANDLERS,
      'project/templates': TEMPLATES,
      'project/instrumentation-catalog': INSTRUMENTATION_CATALOG,
      'project/generate-preview': QUARTET_PREVIEW,
    },
    afterMount: async (client) => {
      const { useNewProjectWizardStore } = await import('../../new-project-wizard/newProjectWizardStore.js');
      await useNewProjectWizardStore.getState().open(client);
    },
  },
  dialogs: {
    id: 'dialogs',
    // `settings/get`/`settings/schema` deliberately left unmocked — `SettingsDialog` renders its
    // real, permanent "Loading settings…" text for any request that never resolves, exactly the
    // honest loading state the design asks visual regression to cover.
    handlers: BASE_HANDLERS,
    afterMount: async () => {
      const { useSettingsUiStore } = await import('../../stores/settingsUiStore.js');
      useSettingsUiStore.getState().open();
      const { useNotificationsStore } = await import('../../stores/notificationsStore.js');
      useNotificationsStore.getState().push({
        level: 'error',
        title: 'Could not start the build',
        message: 'internal: a representative error toast for error-state coverage.',
      });
    },
  },
};
