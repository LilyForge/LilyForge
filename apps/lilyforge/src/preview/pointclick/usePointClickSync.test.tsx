// SPDX-License-Identifier: GPL-3.0-or-later

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { renderHook, waitFor } from '@testing-library/react';
import type { ReactNode } from 'react';
import type * as monaco from 'monaco-editor';
import { BridgeClientProvider } from '../../bridge/BridgeClientProvider.js';
import { createMockBridgeClient } from '../../test/mockBridgeClient.js';
import { useActiveEditorStore } from '../../editor/tabs/activeEditorStore.js';
import { useTabsStore } from '../../editor/tabs/tabsStore.js';
import { useProjectStore } from '../../stores/projectStore.js';
import { usePreviewStore } from '../previewStore.js';
import { usePointClickSync } from './usePointClickSync.js';

interface SimpleRange {
  startLineNumber: number;
  startColumn: number;
  endLineNumber: number;
  endColumn: number;
}

/** A `Selection` dragged forward (anchor at `start`, caret at `end`) — the only direction
 * `usePointClickSync.ts` itself cares about, since `toLspRange`/`IRange` only ever reads the
 * already-normalised `start*`/`end*` fields, never `selectionStart*`/`position*`, and its own
 * `getPosition()` call (for a collapsed selection's word lookup) is exactly the caret, `end`.
 * Filling the `selectionStart*`/`position*` fields in here is only to satisfy `ISelection`'s full
 * shape, not because the hook reads them directly. */
function forwardSelection(range: SimpleRange): monaco.Selection {
  return {
    ...range,
    selectionStartLineNumber: range.startLineNumber,
    selectionStartColumn: range.startColumn,
    positionLineNumber: range.endLineNumber,
    positionColumn: range.endColumn,
    getPosition: () => ({ lineNumber: range.endLineNumber, column: range.endColumn }),
  } as unknown as monaco.Selection;
}

/** Monaco's own separator set (`wordHelper.js`'s `USUAL_WORD_SEPARATORS`) — `\` is one of them,
 * which is exactly the gap `usePointClickSync.ts`'s own backslash lookback exists to close. */
const WORD_SEPARATORS = "`~!@#$%^&*()-=+[{]}\\|;:'\",.<>/?";

function isWordChar(char: string): boolean {
  return char !== '' && !WORD_SEPARATORS.includes(char) && !/\s/.test(char);
}

/** A minimal re-implementation of Monaco's own `getWordAtText`, real enough for these tests: the
 * run of non-separator, non-whitespace characters touching `column` (1-based, "cursor before the
 * column-th character"), or `null` if neither the character at nor just before the cursor is a
 * word character. */
function wordAt(
  lineText: string,
  column: number,
): { word: string; startColumn: number; endColumn: number } | null {
  const index = column - 1;
  if (!isWordChar(lineText[index] ?? '') && !isWordChar(lineText[index - 1] ?? '')) {
    return null;
  }
  let start = index;
  let end = index;
  while (start > 0 && isWordChar(lineText[start - 1] ?? '')) {
    start -= 1;
  }
  while (end < lineText.length && isWordChar(lineText[end] ?? '')) {
    end += 1;
  }
  return { word: lineText.slice(start, end), startColumn: start + 1, endColumn: end + 1 };
}

/** A stand-in `IStandaloneCodeEditor` exposing only what this hook reads: a way to fire a
 * selection-change event, a disposable subscription, and (when `lineText` is given) a model whose
 * `getWordAtPosition`/`getLineContent` behave like Monaco's real defaults for that one line —
 * matching `pointClickActions.test.ts`'s own structural-cast convention for mocking the bridge. */
function fakeEditor(lineText?: string): {
  editor: monaco.editor.IStandaloneCodeEditor;
  fireSelection: (range: SimpleRange) => void;
} {
  let listener: ((event: monaco.editor.ICursorSelectionChangedEvent) => void) | undefined;
  const model =
    lineText === undefined
      ? undefined
      : ({
          getWordAtPosition: (position: monaco.IPosition) => wordAt(lineText, position.column),
          getLineContent: () => lineText,
        } as unknown as monaco.editor.ITextModel);
  const editor = {
    getModel: () => model,
    onDidChangeCursorSelection: (
      callback: (event: monaco.editor.ICursorSelectionChangedEvent) => void,
    ) => {
      listener = callback;
      return { dispose: () => (listener = undefined) };
    },
  } as unknown as monaco.editor.IStandaloneCodeEditor;
  return {
    editor,
    fireSelection: (range) => {
      listener?.({
        selection: forwardSelection(range),
      } as monaco.editor.ICursorSelectionChangedEvent);
    },
  };
}

const GROUP_ID = 'group-1';
const PROJECT_ROOT = '/scores';
const ACTIVE_TAB = 'score.ly';

describe('usePointClickSync', () => {
  beforeEach(() => {
    useProjectStore.setState({
      status: 'idle',
      project: { root: PROJECT_ROOT } as unknown as ReturnType<
        typeof useProjectStore.getState
      >['project'],
      layout: null,
      error: null,
      pendingActiveFile: null,
    });
    useTabsStore.setState({
      documents: {},
      groups: [{ id: GROUP_ID, tabs: [ACTIVE_TAB], activeTab: ACTIVE_TAB }],
      activeGroupId: GROUP_ID,
      closedTabs: [],
    });
    usePreviewStore.setState({ highlightedRegions: [] });
  });

  afterEach(() => {
    useActiveEditorStore.setState({ editors: {} });
  });

  function renderWithClient(
    buildId: string | undefined,
    request: ReturnType<typeof vi.fn>,
  ): void {
    const client = createMockBridgeClient({ 'pointclick/at-source': request });
    const wrapper = ({ children }: { children: ReactNode }): React.JSX.Element => (
      <BridgeClientProvider client={client}>{children}</BridgeClientProvider>
    );
    renderHook(() => {
      usePointClickSync(buildId);
    }, { wrapper });
  }

  it('queries a plain point, with no `end`, for a collapsed selection (the ordinary moving cursor)', async () => {
    const { editor, fireSelection } = fakeEditor();
    useActiveEditorStore.setState({ editors: { [GROUP_ID]: editor } });
    const request = vi.fn().mockResolvedValue({
      regions: [{ 'artifact-index': 0, 'element-index': 2 }],
    });
    renderWithClient('build-1', request);

    fireSelection({
      startLineNumber: 3,
      startColumn: 5,
      endLineNumber: 3,
      endColumn: 5,
    });

    await waitFor(() => {
      expect(request).toHaveBeenCalledTimes(1);
    });
    const [params] = request.mock.calls[0] as [Record<string, unknown>];
    expect(params).toEqual({
      build: 'build-1',
      position: {
        uri: expect.stringContaining('score.ly') as string,
        position: { line: 2, character: 4 },
      },
    });
    expect('end' in params).toBe(false);

    await waitFor(() => {
      expect(usePreviewStore.getState().highlightedRegions).toEqual([
        { 'artifact-index': 0, 'element-index': 2 },
      ]);
    });
  });

  it('widens a collapsed cursor to its enclosing word — "c4" stays one token even mid-duration', async () => {
    const { editor, fireSelection } = fakeEditor('  c4');
    useActiveEditorStore.setState({ editors: { [GROUP_ID]: editor } });
    const request = vi.fn().mockResolvedValue({ regions: [] });
    renderWithClient('build-1', request);

    // Column 4: the caret sits between "c" and "4" — exactly the case a plain point query
    // (LilyPond's own anchor sits on "c" alone) would otherwise miss.
    fireSelection({ startLineNumber: 3, startColumn: 4, endLineNumber: 3, endColumn: 4 });

    await waitFor(() => {
      expect(request).toHaveBeenCalledTimes(1);
    });
    const [params] = request.mock.calls[0] as [Record<string, unknown>];
    expect(params).toMatchObject({
      position: { position: { line: 2, character: 2 } },
      end: { line: 2, character: 4 },
    });
  });

  it('extends the queried range past a touched word to cover the raw cursor column — a slur\'s own anchor sits right there', async () => {
    const { editor, fireSelection } = fakeEditor('  c4( d4)');
    useActiveEditorStore.setState({ editors: { [GROUP_ID]: editor } });
    const request = vi.fn().mockResolvedValue({ regions: [] });
    renderWithClient('build-1', request);

    // Column 5: the caret sits immediately before "(" — touching "c4" from the right (Monaco's
    // own word detection matches a position whose *either* adjacent character is a word
    // character, and "4" is right there), but LilyPond anchors the slur itself to this exact
    // column (measured directly against real `{ c4( d4) }` output: `(` at char 4, distinct from
    // `c`'s own char 2). Querying only "c4"'s own span (columns [3, 5)) would silently drop it —
    // the regression this test guards against.
    fireSelection({ startLineNumber: 3, startColumn: 5, endLineNumber: 3, endColumn: 5 });

    await waitFor(() => {
      expect(request).toHaveBeenCalledTimes(1);
    });
    const [params] = request.mock.calls[0] as [Record<string, unknown>];
    expect(params).toMatchObject({
      position: { position: { line: 2, character: 2 } }, // "c4"'s own start, unchanged
      end: { line: 2, character: 5 }, // one past the cursor itself — covers "(" at char 4
    });
  });

  it('widens a collapsed cursor to include a leading `\\`, which Monaco\'s own word boundary excludes', async () => {
    const { editor, fireSelection } = fakeEditor('  c4\\sustainOn');
    useActiveEditorStore.setState({ editors: { [GROUP_ID]: editor } });
    const request = vi.fn().mockResolvedValue({ regions: [] });
    renderWithClient('build-1', request);

    // Column 9 sits inside "sustainOn", well past the leading "\" LilyPond actually anchors the
    // command to (measured directly against real `{ c4\sustainOn }` output: the `\` itself, not
    // the letter after it).
    fireSelection({ startLineNumber: 3, startColumn: 9, endLineNumber: 3, endColumn: 9 });

    await waitFor(() => {
      expect(request).toHaveBeenCalledTimes(1);
    });
    const [params] = request.mock.calls[0] as [Record<string, unknown>];
    expect(params).toMatchObject({
      position: { position: { line: 2, character: 4 } }, // the "\" itself, not "sustainOn"'s "s"
      end: { line: 2, character: 14 },
    });
  });

  it('queries the whole range, with `end` set, for a real (non-collapsed) selection', async () => {
    const { editor, fireSelection } = fakeEditor();
    useActiveEditorStore.setState({ editors: { [GROUP_ID]: editor } });
    const request = vi.fn().mockResolvedValue({ regions: [] });
    renderWithClient('build-1', request);

    fireSelection({
      startLineNumber: 3,
      startColumn: 5,
      endLineNumber: 3,
      endColumn: 11,
    });

    await waitFor(() => {
      expect(request).toHaveBeenCalledTimes(1);
    });
    const [params] = request.mock.calls[0] as [Record<string, unknown>];
    expect(params).toMatchObject({
      build: 'build-1',
      position: { position: { line: 2, character: 4 } },
      end: { line: 2, character: 10 },
    });
  });

  it('does nothing (no request, no stale highlight) while no build is indexed yet', () => {
    const { editor, fireSelection } = fakeEditor();
    useActiveEditorStore.setState({ editors: { [GROUP_ID]: editor } });
    const request = vi.fn();
    renderWithClient(undefined, request);

    fireSelection({
      startLineNumber: 1,
      startColumn: 1,
      endLineNumber: 1,
      endColumn: 1,
    });

    expect(request).not.toHaveBeenCalled();
    expect(usePreviewStore.getState().highlightedRegions).toEqual([]);
  });
});
