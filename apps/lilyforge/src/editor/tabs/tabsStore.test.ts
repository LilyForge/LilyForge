// SPDX-License-Identifier: GPL-3.0-or-later

import { beforeEach, describe, expect, it } from 'vitest';
import type { editor } from 'monaco-editor';
import { useTabsStore, type OpenDocument } from './tabsStore.js';

/** A minimal stand-in for `monaco.editor.ITextModel` — just enough surface for the store's own
 * logic (`getAlternativeVersionId`, `setEOL`, `dispose`), never a real DOM-attached editor. */
function fakeModel(path: string): editor.ITextModel {
  let versionId = 1;
  let disposed = false;
  return {
    uri: { toString: () => `file:///${path}` },
    getAlternativeVersionId: () => versionId,
    setEOL: () => {
      versionId += 1;
    },
    dispose: () => {
      disposed = true;
    },
    isDisposed: () => disposed,
    // A test-only escape hatch, not part of `ITextModel` — lets a test bump the version to
    // simulate an edit without needing a real Monaco content-change event.
    _bumpVersion: () => {
      versionId += 1;
    },
  } as unknown as editor.ITextModel & { _bumpVersion: () => void };
}

function document(path: string): OpenDocument {
  const model = fakeModel(path);
  return {
    path,
    model,
    savedVersionId: model.getAlternativeVersionId(),
    lineEnding: 'lf',
    hasBom: false,
  };
}

beforeEach(() => {
  useTabsStore.setState({
    documents: {},
    groups: [{ id: 'primary', tabs: [], activeTab: null }],
    activeGroupId: 'primary',
  });
});

describe('tabsStore', () => {
  it('opens a document into a group and activates it', () => {
    useTabsStore.getState().openInGroup('primary', document('score.ly'));
    const state = useTabsStore.getState();
    expect(state.groups[0]?.tabs).toEqual(['score.ly']);
    expect(state.groups[0]?.activeTab).toBe('score.ly');
    expect(state.documents['score.ly']).toBeDefined();
  });

  it('does not duplicate a document already open in another group', () => {
    const doc = document('score.ly');
    useTabsStore.getState().openInGroup('primary', doc);
    const secondGroupId = useTabsStore.getState().splitActiveGroup();
    useTabsStore.getState().openInGroup(secondGroupId, doc);

    const state = useTabsStore.getState();
    expect(Object.keys(state.documents)).toEqual(['score.ly']);
    expect(state.documents['score.ly']?.model).toBe(doc.model);
    expect(state.groups[0]?.tabs).toContain('score.ly');
    expect(state.groups[1]?.tabs).toContain('score.ly');
  });

  it('reports a document dirty once its buffer diverges from the last saved version', () => {
    const doc = document('score.ly');
    useTabsStore.getState().openInGroup('primary', doc);
    expect(useTabsStore.getState().isDirty('score.ly')).toBe(false);

    (doc.model as unknown as { _bumpVersion: () => void })._bumpVersion();
    expect(useTabsStore.getState().isDirty('score.ly')).toBe(true);

    useTabsStore.getState().markSaved('score.ly', 'lf', false);
    expect(useTabsStore.getState().isDirty('score.ly')).toBe(false);
  });

  it('disposes a document model once it is closed from every group', () => {
    const doc = document('score.ly');
    useTabsStore.getState().openInGroup('primary', doc);
    useTabsStore.getState().closeTab('primary', 'score.ly');

    expect(useTabsStore.getState().documents['score.ly']).toBeUndefined();
    expect((doc.model as unknown as { isDisposed: () => boolean }).isDisposed()).toBe(true);
  });

  it('keeps a document alive if it is still open in another group when one closes it', () => {
    const doc = document('score.ly');
    useTabsStore.getState().openInGroup('primary', doc);
    const secondGroupId = useTabsStore.getState().splitActiveGroup();
    useTabsStore.getState().openInGroup(secondGroupId, doc);

    useTabsStore.getState().closeTab('primary', 'score.ly');

    expect(useTabsStore.getState().documents['score.ly']).toBeDefined();
    expect((doc.model as unknown as { isDisposed: () => boolean }).isDisposed()).toBe(false);
  });

  it('never closes the last remaining group', () => {
    useTabsStore.getState().closeGroup('primary');
    expect(useTabsStore.getState().groups).toHaveLength(1);
  });

  it('disposes every model across 1,000 open and close cycles', () => {
    const models = Array.from({ length: 1_000 }, (_, index) => document(`part-${String(index)}.ly`));

    for (const openDocument of models) {
      useTabsStore.getState().openInGroup('primary', openDocument);
      useTabsStore.getState().closeTab('primary', openDocument.path);
    }

    expect(Object.keys(useTabsStore.getState().documents)).toHaveLength(0);
    expect(useTabsStore.getState().closedTabs).toHaveLength(20);
    expect(models.every((openDocument) => openDocument.model.isDisposed())).toBe(true);
  });

  it('splits a group, carrying its active tab into the new one', () => {
    const doc = document('score.ly');
    useTabsStore.getState().openInGroup('primary', doc);
    const newGroupId = useTabsStore.getState().splitActiveGroup();

    const newGroup = useTabsStore.getState().groups.find((group) => group.id === newGroupId);
    expect(newGroup?.tabs).toEqual(['score.ly']);
    expect(newGroup?.activeTab).toBe('score.ly');
  });
});
