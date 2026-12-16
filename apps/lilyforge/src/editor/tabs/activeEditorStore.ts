// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Which live Monaco editor instance backs each group (the build panels'
 * "clickable links" and the "click-to-navigate" both need to reveal a position in a *specific
 * editor instance*, which `tabsStore.ts` deliberately does not hold — that store's own doc says
 * its `documents` map is "the live `monaco.editor.ITextModel` per document," not the editor
 * instance rendering it, since a model can exist with no editor showing it at all. This is the
 * small, additive registry the navigation helpers in `sync/fileSync.ts` need on top of that.
 */

import { create } from 'zustand';
import type * as monaco from 'monaco-editor';

interface ActiveEditorStore {
  editors: Record<string, monaco.editor.IStandaloneCodeEditor>;
  register: (groupId: string, editor: monaco.editor.IStandaloneCodeEditor) => void;
  unregister: (groupId: string) => void;
}

export const useActiveEditorStore = create<ActiveEditorStore>((set) => ({
  editors: {},
  register: (groupId, editor) => {
    set((state) => ({ editors: { ...state.editors, [groupId]: editor } }));
  },
  unregister: (groupId) => {
    set((state) => {
      const { [groupId]: _removed, ...rest } = state.editors;
      return { editors: rest };
    });
  },
}));
