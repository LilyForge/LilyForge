// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Tab/group model: which files are open, in which group,
 * and whether each has unsaved changes. Holds exactly the bridge-DTO-shaped facts and Monaco's
 * own model handle per document — matching the shell's own store convention ("stores hold exactly
 * bridge-DTO shapes; no selector computes a decision"), extended here only by the one thing that
 * has no DTO because it never crosses the bridge: the live `monaco.editor.ITextModel`.
 *
 * One `documents` map, shared by every group: split editing means the same file open in
 * two panes is the same Monaco model in both, never two independent copies that could drift.
 */

import { create } from 'zustand';
import * as monaco from 'monaco-editor/editor/editor.api';
import type { projectReadFileResult } from '@lilyforge/lilybridge-client';

export type LineEnding = projectReadFileResult.LineEndingDto;

export interface OpenDocument {
  path: string;
  model: monaco.editor.ITextModel;
  /** The model's own `getAlternativeVersionId()` at the last successful save/load — comparing
   * against the model's current value is how Monaco itself recommends detecting "really dirty"
   * (survives undo back to the saved state, unlike a plain edit counter). */
  savedVersionId: number;
  lineEnding: LineEnding;
  hasBom: boolean;
}

export interface EditorGroupState {
  id: string;
  tabs: string[]; // paths, open order
  activeTab: string | null;
}

function isDirty(document: OpenDocument): boolean {
  return document.model.getAlternativeVersionId() !== document.savedVersionId;
}

/** A closed tab, remembered just long enough to be reopened (`editor.reopenClosedTab`) — the
 * group it closes from no longer existing (e.g. a split closed since) falls back to whichever
 * group is active when it is popped, same as a fresh "open file" would target. */
export interface ClosedTabEntry {
  groupId: string;
  path: string;
}

const MAX_CLOSED_TABS = 20;

export interface TabsStore {
  epoch: number;
  documents: Record<string, OpenDocument>;
  groups: EditorGroupState[];
  activeGroupId: string;
  closedTabs: ClosedTabEntry[];
  /** How `SplitPane` arranges its groups. Lifted out of that component's own `useState` so the
   * control that changes it no longer has to sit inside the editor area: it now lives in the dock
   * tab strip the editor area already has (`shell/panels/EditorAreaHeaderActions.tsx`), which
   * removed a permanent 32px toolbar band from above every open file. */
  splitDirection: 'horizontal' | 'vertical';

  isDirty: (path: string) => boolean;
  /** Register a freshly opened document (its Monaco model already created) and activate it in
   * `groupId`. A document already open elsewhere is not recreated — only added to this group's
   * tabs, matching the "sharing the same document model where the same file is open in both". */
  openInGroup: (groupId: string, document: OpenDocument) => void;
  closeTab: (groupId: string, path: string) => void;
  /** Pops and returns the most recently closed tab, or `undefined` if none remain — the caller
   * (`editor.reopenClosedTab`) is responsible for actually reopening it (a bridge round-trip this
   * store, like every other action here, does not perform itself). */
  popClosedTab: () => ClosedTabEntry | undefined;
  setActiveTab: (groupId: string, path: string) => void;
  markSaved: (path: string, lineEnding: LineEnding, hasBom: boolean, savedVersionId?: number) => void;
  /** Change `path`'s target line ending: converts the live buffer's own EOL sequence via
   * Monaco's own `setEOL` — a real, tested conversion, not a hand-rolled string replace — so the
   * change is visible immediately; the next save writes it through `lilycore::text::
   * convert_line_endings` on the backend, the same way every save already does. */
  setLineEnding: (path: string, lineEnding: LineEnding) => void;
  setSplitDirection: (direction: 'horizontal' | 'vertical') => void;
  splitActiveGroup: () => string;
  closeGroup: (groupId: string) => void;
  /** Dispose every open Monaco model and reset to a single, empty primary group
   * (a project switch must not leave a tab open
   * on a file from the *previous* project's root). Callers are responsible for confirming unsaved
   * changes first (`isDirty`) — this itself discards unconditionally, matching `Monaco.editor.
   * ITextModel.dispose()`'s own "no going back" contract. */
  closeAll: () => void;
}

const PRIMARY_GROUP_ID = 'primary';

function disposeIfUnused(state: Pick<TabsStore, 'documents' | 'groups'>, path: string): Record<string, OpenDocument> {
  const stillOpen = state.groups.some((group) => group.tabs.includes(path));
  if (stillOpen) {
    return state.documents;
  }
  const { [path]: document, ...rest } = state.documents;
  document?.model.dispose();
  return rest;
}

export const useTabsStore = create<TabsStore>((set, get) => ({
  epoch: 0,
  documents: {},
  groups: [{ id: PRIMARY_GROUP_ID, tabs: [], activeTab: null }],
  activeGroupId: PRIMARY_GROUP_ID,
  closedTabs: [],
  splitDirection: 'horizontal',

  setSplitDirection: (direction) => { set({ splitDirection: direction }); },

  isDirty: (path) => {
    const document = get().documents[path];
    return document ? isDirty(document) : false;
  },

  openInGroup: (groupId, document) => {
    set((state) => {
      const documents = state.documents[document.path]
        ? state.documents
        : { ...state.documents, [document.path]: document };
      const groups = state.groups.map((group) =>
        group.id === groupId
          ? {
              ...group,
              tabs: group.tabs.includes(document.path) ? group.tabs : [...group.tabs, document.path],
              activeTab: document.path,
            }
          : group,
      );
      return { documents, groups, activeGroupId: groupId };
    });
  },

  closeTab: (groupId, path) => {
    set((state) => {
      const groups = state.groups.map((group) => {
        if (group.id !== groupId) {
          return group;
        }
        const tabs = group.tabs.filter((tab) => tab !== path);
        const activeTab =
          group.activeTab === path ? (tabs[tabs.length - 1] ?? null) : group.activeTab;
        return { ...group, tabs, activeTab };
      });
      const documents = disposeIfUnused({ documents: state.documents, groups }, path);
      const closedTabs = [...state.closedTabs, { groupId, path }].slice(-MAX_CLOSED_TABS);
      return { groups, documents, closedTabs };
    });
  },

  popClosedTab: () => {
    let popped: ClosedTabEntry | undefined;
    set((state) => {
      if (state.closedTabs.length === 0) {
        return state;
      }
      popped = state.closedTabs[state.closedTabs.length - 1];
      return { closedTabs: state.closedTabs.slice(0, -1) };
    });
    return popped;
  },

  setActiveTab: (groupId, path) => {
    set((state) => ({
      groups: state.groups.map((group) => (group.id === groupId ? { ...group, activeTab: path } : group)),
      activeGroupId: groupId,
    }));
  },

  markSaved: (path, lineEnding, hasBom, savedVersionId) => {
    set((state) => {
      const document = state.documents[path];
      if (!document) {
        return state;
      }
      return {
        documents: {
          ...state.documents,
          [path]: {
            ...document,
            lineEnding,
            hasBom,
            savedVersionId: savedVersionId ?? document.model.getAlternativeVersionId(),
          },
        },
      };
    });
  },

  setLineEnding: (path, lineEnding) => {
    const document = get().documents[path];
    if (!document) {
      return;
    }
    document.model.setEOL(
      lineEnding === 'cr-lf' ? monaco.editor.EndOfLineSequence.CRLF : monaco.editor.EndOfLineSequence.LF,
    );
    set((state) => ({
      documents: { ...state.documents, [path]: { ...document, lineEnding } },
    }));
  },

  splitActiveGroup: () => {
    const newGroupId = `group-${crypto.randomUUID()}`;
    set((state) => {
      const active = state.groups.find((group) => group.id === state.activeGroupId);
      const carried = active?.activeTab ? [active.activeTab] : [];
      return {
        groups: [...state.groups, { id: newGroupId, tabs: carried, activeTab: carried[0] ?? null }],
      };
    });
    return newGroupId;
  },

  closeGroup: (groupId) => {
    set((state) => {
      if (state.groups.length <= 1) {
        return state; // the "at minimum a two-pane split" implies at least one group always remains.
      }
      const closing = state.groups.find((group) => group.id === groupId);
      const groups = state.groups.filter((group) => group.id !== groupId);
      let documents = state.documents;
      for (const path of closing?.tabs ?? []) {
        documents = disposeIfUnused({ documents, groups }, path);
      }
      const activeGroupId = state.activeGroupId === groupId ? (groups[0]?.id ?? PRIMARY_GROUP_ID) : state.activeGroupId;
      return { groups, documents, activeGroupId };
    });
  },

  closeAll: () => {
    set((state) => {
      for (const document of Object.values(state.documents)) {
        document.model.dispose();
      }
      return {
        epoch: state.epoch + 1,
        documents: {},
        groups: [{ id: PRIMARY_GROUP_ID, tabs: [], activeTab: null }],
        activeGroupId: PRIMARY_GROUP_ID,
        closedTabs: [],
      };
    });
  },
}));
