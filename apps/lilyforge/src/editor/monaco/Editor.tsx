// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useRef } from 'react';
import * as monaco from 'monaco-editor/editor/editor.api';
import './hover.css';

import { getCommand } from '../../commands/registry/index.js';
import { openTransformDialog } from '../../commands/registerTransformCommands.js';
import { BRACKET_PAIR_COLORIZATION_OFF } from './bracketColorization.js';
import i18next from '../../i18n/index.js';
import {
  DEFAULT_EDITOR_SETTINGS,
  editorOptionsFor,
  modelOptionsFor,
  type EditorSettings,
} from './editorSettings.js';

/** The design system's `--font-family-mono` token, resolved to its actual value — see this
 * module's own note on why Monaco's `fontFamily` option cannot be handed the live CSS variable
 * reference. `'monospace'` is the fallback a missing/unresolved property gets, matching
 * `theme.ts`'s own `token()` helper's "never leave Monaco with nothing usable" reasoning. */
function resolveFontFamilyMono(): string {
  const value = getComputedStyle(document.documentElement)
    .getPropertyValue('--font-family-mono')
    .trim();
  return value === '' ? 'monospace' : value;
}

export interface EditorProps {
  model: monaco.editor.ITextModel;
  /** Format-on-save/format-on-type reads this from the shell's settings storage; passed in
   * rather than read here, so this component stays a pure view over whichever model it is given. */
  formatOnType: boolean;
  /** Ctrl/Cmd+S (the save keybinding) — called with no arguments; which document to save is
   * this editor's own current model, decided by the caller that built this callback. */
  onSave: () => void;
  /** Called once with the live editor instance right after it is created, and again with `null`
   * right before it is disposed — the build panels' Output/Problems panels use
   * this (via `activeEditorStore.ts`) to reveal a position in a specific pane's editor instance,
   * which the shared `model` alone cannot address. Optional: nothing in the editor needs it. */
  onInstance?: (editor: monaco.editor.IStandaloneCodeEditor | null) => void;
  /** The `editor.*` settings (`editorSettings.ts`), applied at creation and whenever they change. */
  settings?: EditorSettings;
}

/** One Monaco editor instance bound to `model` (split panes are independent editor
 * instances sharing the same document model when the same file is open in both — this component
 * is that one instance; `EditorGroup`/`SplitPane` are what mount more than one of it). */
export function Editor({
  model,
  formatOnType,
  onSave,
  onInstance,
  settings = DEFAULT_EDITOR_SETTINGS,
}: EditorProps): React.JSX.Element {
  const containerRef = useRef<HTMLDivElement>(null);
  const editorRef = useRef<monaco.editor.IStandaloneCodeEditor | null>(null);
  // `addCommand`'s callback is bound once; a ref keeps it calling the *current* `onSave` without
  // re-registering the command (and its keybinding) on every render. Updated in an effect, not
  // during render — a ref is an escape hatch for outside-of-render mutation, not a value React
  // expects to change while rendering.
  const onSaveRef = useRef(onSave);
  useEffect(() => {
    onSaveRef.current = onSave;
  }, [onSave]);
  // Read once at creation; later changes arrive through the effect below.
  const initialSettings = useRef(settings);
  const onInstanceRef = useRef(onInstance);
  useEffect(() => {
    onInstanceRef.current = onInstance;
  }, [onInstance]);

  useEffect(() => {
    if (!containerRef.current) {
      return;
    }
    // Dockview clips each panel, including fixed descendants. Monaco's supported overflow
    // host keeps its widgets outside that clipping boundary while retaining its focus tracking.
    const overflowHost = document.createElement('div');
    document.body.appendChild(overflowHost);
    const instance = monaco.editor.create(containerRef.current, {
      overflowWidgetsDomNode: overflowHost,
      // Monaco's own `ElementSizeObserver` (`monaco-editor/esm/vs/editor/browser/config/
      // elementSizeObserver.js`) already wraps a real `ResizeObserver` around this container, not
      // a polling interval — no extra relayout wiring belongs here on top of it.
      automaticLayout: true,
      // Docked panels clip their contents. Let Monaco position hover/suggestion widgets in
      // viewport coordinates so documentation remains readable beside a narrow editor pane.
      fixedOverflowWidgets: true,
      // Conformance fix: Monaco's `fontFamily` option is not just applied as a CSS value on the
      // editor's own DOM — it also drives Monaco's *own* character-width measurement (a detached
      // canvas/DOM node it manages itself, per its own font-measurement code), which does not sit
      // in this document's cascade the way the visible editor does. Handing it the live,
      // unresolved `var(--font-family-mono)` string (as this line used to) let that measurement
      // resolve to a fallback font while the visible text kept rendering in the real one — a
      // narrower *measured* width than the *rendered* width is exactly what garbled the display
      // down to a sliver per line. `theme.ts`'s own `token()` helper already documents this same
      // rule for Monaco's colour API ("a live CSS custom property is not enough on its own"); this
      // resolves the property the same way, once, before Monaco ever sees it.
      // Font family, size, line height, ligatures, wrapping, minimap and whitespace come from the
      // `editor.*` settings. The line height keeps the chrome's own 13/20 ratio
      // (`--font-size-md`/`--line-height-normal`) at every size, so a line of LilyPond and a line
      // of panel text sit on the same vertical rhythm.
      ...editorOptionsFor(initialSettings.current, resolveFontFamilyMono()),
      // Code should not begin flush against the tab strip above it or the panel below it.
      padding: { top: 8, bottom: 12 },
      // A `\score` block is nested three or four levels deep by the time it reaches a `\new
      // Staff`, and indentation is the only structure LilyPond gives the reader — guides are worth
      // more here than in most languages, not less.
      guides: { indentation: true, highlightActiveIndentation: true, bracketPairs: false },
      // Not rainbow brackets: `theme.ts` highlights the *matching* bracket instead, which answers
      // the question actually being asked ("where does this one close?") without recolouring every
      // delimiter in the file to do it. Both forms: the nested one is the editor's own option, the
      // dotted one the only form that reaches the models, which are what draw the colours.
      bracketPairColorization: { enabled: false },
      ...BRACKET_PAIR_COLORIZATION_OFF,
      // `lilyls`'s semantic tokens are the real highlighting; the Monarch grammar only covers the
      // moment before the server answers. Standalone Monaco's themes leave semantic highlighting
      // off (`'configuredByTheme'` resolves to false for every theme `defineTheme` makes), and
      // with it off Monaco never even requests the tokens — so it is switched on here, not in the
      // theme. The colours are `theme.ts`'s `semanticTokenRules`.
      'semanticHighlighting.enabled': true,
      renderLineHighlight: 'line',
      renderLineHighlightOnlyWhenFocus: true,
      // Line numbers need three columns before they need four; the default reserves five.
      lineNumbersMinChars: 3,
      overviewRulerBorder: false,
      scrollbar: {
        verticalScrollbarSize: 10,
        horizontalScrollbarSize: 10,
        useShadows: false,
      },
    });
    // A *shortcut to a command*, not the command's only existence. `editor.save`
    // is a registered command with a stable id, in the Command Palette, in the native File menu
    // and rebindable from Keybindings settings; this binding exists so that ⌘S with focus inside
    // Monaco does not fall through to Monaco's own (absent) handler, and it runs the same action
    // the other three routes run. The `onSave` prop stays the fallback for a host that mounts an
    // editor outside the command registry — the test harness does.
    instance.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.KeyS, () => {
      const command = getCommand('editor.save');
      if (command) {
        void command.run();
        return;
      }
      onSaveRef.current();
    });
    // The editor context menu's route to the transformation dialog, on the
    // selection the menu was opened over. The palette's `Transform:` commands are the other route.
    instance.addAction({
      id: 'lilyforge.transform',
      label: i18next.t('editor.transformAction'),
      contextMenuGroupId: '1_modification',
      contextMenuOrder: 9,
      run: () => { openTransformDialog(); },
    });
    const editorNode = instance.getDomNode();
    const syncOverflowClass = () => {
      overflowHost.className = `${editorNode?.className ?? 'monaco-editor'} lf-editor-overflow`;
    };
    syncOverflowClass();
    const themeObserver = new MutationObserver(syncOverflowClass);
    if (editorNode) themeObserver.observe(editorNode, { attributes: true, attributeFilter: ['class'] });
    editorRef.current = instance;
    onInstanceRef.current?.(instance);

    return () => {
      onInstanceRef.current?.(null);
      themeObserver.disconnect();
      instance.dispose();
      overflowHost.remove();
      editorRef.current = null;
    };
    // Intentionally empty: the editor instance itself is created once per mounted `<Editor>`; a
    // model change is handled by the effect below via `setModel`, not by recreating the editor.
     
  }, []);

  useEffect(() => {
    editorRef.current?.setModel(model);
  }, [model]);

  // The model's indentation follows `editor.tab-size`. Every editor showing a model sets the same
  // value, so two panes on one file never disagree.
  useEffect(() => {
    if (!model.isDisposed()) {
      model.updateOptions(modelOptionsFor(settings));
    }
  }, [model, settings]);

  useEffect(() => {
    const instance = editorRef.current;
    if (!instance) {
      return;
    }
    instance.updateOptions(editorOptionsFor(settings, resolveFontFamilyMono()));
    if (settings.fontFamily === null || typeof document.fonts === 'undefined') {
      return;
    }
    // Monaco measured the previous face; measure again once the new one can actually render.
    let cancelled = false;
    void document.fonts
      .load(`${String(settings.fontSize)}px "${settings.fontFamily.replace(/[\\"]/g, '')}"`)
      .catch(() => [])
      .then(() => {
        if (!cancelled) {
          monaco.editor.remeasureFonts();
        }
      });
    return () => {
      cancelled = true;
    };
  }, [settings]);

  useEffect(() => {
    editorRef.current?.updateOptions({
      formatOnType,
    });
  }, [formatOnType]);

  return <div ref={containerRef} className="lf-editor" />;
}
