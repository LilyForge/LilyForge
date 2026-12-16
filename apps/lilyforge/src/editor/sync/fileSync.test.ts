// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Guards the one property of reloading a file that is invisible in its own result and easy to
 * regress: it must reach the new content **without** destroying the decorations attached to the
 * buffer.
 *
 * `ITextModel.setValue` is the obvious way to write this and the wrong one — `monaco-editor`'s own
 * `TextModel._setValueFromTextBuffer` drops the entire decoration tree ("Destroy all my
 * decorations"), and `InlayHintsController` does not recover from that: it keeps its own
 * `_decorationsMetadata` map keyed by decoration id and only evicts entries whose id still
 * resolves to a range, so every id `setValue` killed leaks there permanently and its hover gesture
 * re-renders each leaked generation. The user-visible symptom was one extra stacked copy of every
 * inlay hint per reload — and because a save makes the file watcher report our own write back to
 * us, that was once per save.
 */

import { beforeEach, describe, expect, it, vi } from 'vitest';
import * as monaco from 'monaco-editor';
import type { BridgeClient } from '../../bridge/client.js';
import { useTabsStore } from '../tabs/tabsStore.js';
import { reloadFile } from './fileSync.js';

const PATH = 'scr/music.ily';

/** A `BridgeClient` stand-in that answers `project/read-file` with `content`. */
function clientReturning(content: string): BridgeClient {
  return {
    request: vi.fn(() =>
      Promise.resolve({ path: PATH, content, 'line-ending': 'lf', 'has-bom': false }),
    ),
  } as unknown as BridgeClient;
}

/** Open one document backed by a real Monaco model — the decoration behaviour under test belongs
 * to the real `TextModel`, so a hand-rolled fake would assert nothing. */
function openDocument(initial: string): monaco.editor.ITextModel {
  const model = monaco.editor.createModel(initial, undefined, monaco.Uri.file(`/${PATH}`));
  useTabsStore.getState().openInGroup('primary', {
    path: PATH,
    model,
    savedVersionId: model.getAlternativeVersionId(),
    lineEnding: 'lf',
    hasBom: false,
  });
  return model;
}

describe('reloading a file from disk', () => {
  beforeEach(() => {
    useTabsStore.getState().closeAll();
    for (const model of monaco.editor.getModels()) {
      model.dispose();
    }
  });

  it('keeps the buffer’s decorations alive across the reload', async () => {
    const model = openDocument('{ c4 d e f }\n');
    const decorationIds = model.deltaDecorations(
      [],
      [{ range: new monaco.Range(1, 3, 1, 5), options: { className: 'test-decoration' } }],
    );
    const decorationId = decorationIds[0];
    if (decorationId === undefined) {
      throw new Error('the decoration under test was never created');
    }

    await reloadFile(PATH, clientReturning('{ c4 d e g }\n'));

    expect(model.getValue()).toBe('{ c4 d e g }\n');
    // The decoration must still resolve. `setValue` would have destroyed the whole tree, leaving
    // this `null` — which is exactly the state `InlayHintsController` leaks rather than cleans up.
    expect(model.getDecorationRange(decorationId)).not.toBeNull();
  });

  it('still reaches the new content when it differs', async () => {
    const model = openDocument('{ c4 }\n');

    await reloadFile(PATH, clientReturning('{ c4 d4 }\n'));

    expect(model.getValue()).toBe('{ c4 d4 }\n');
  });

  it('marks the document clean again, so the reload is not itself a pending edit', async () => {
    const model = openDocument('{ c4 }\n');
    model.applyEdits([{ range: new monaco.Range(1, 1, 1, 1), text: 'x' }]);

    await reloadFile(PATH, clientReturning('{ c4 d4 }\n'));

    expect(useTabsStore.getState().isDirty(PATH)).toBe(false);
  });
});
