// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The proofreading transport's actions in the palette.
 *
 * Each has either a headless equivalent under `lilyforge playback` or a reason it cannot:
 * `commandCoverage.test.ts` checks both.
 */

import { useEffect } from 'react';

import type { BridgeClient } from '../bridge/client.js';
import { useActiveEditorStore } from '../editor/tabs/activeEditorStore.js';
import { useTabsStore } from '../editor/tabs/tabsStore.js';
import { focusWorkbenchPanel } from '../shell/workbench/actions.js';
import { useBuildStore } from '../stores/buildStore.js';
import { useProjectStore } from '../stores/projectStore.js';
import { previewTargetId, useTargetStore } from '../stores/targetStore.js';
import { latestMidiBuild, usePlaybackStore } from '../playback/playbackStore.js';
import { joinPath } from '../playback/usePlaybackFollowing.js';
import { registerCommand, unregisterCommand, type Command } from './registry/index.js';

let client: BridgeClient | undefined;

function hasSession(): boolean {
  return usePlaybackStore.getState().session !== null;
}

/** Open the Preview target's newest MIDI build when no session is open; `false` when there is none. */
async function ensureSession(): Promise<boolean> {
  if (hasSession()) {
    return true;
  }
  if (!client) {
    return false;
  }
  const history = useBuildStore.getState().history;
  const target = previewTargetId(useTargetStore.getState());
  const build = target ? latestMidiBuild(history, target) : undefined;
  if (!build) {
    focusWorkbenchPanel('playback');
    return false;
  }
  return usePlaybackStore.getState().open(client, build.id, 0);
}

/** Where the caret is, in the playback domain's coordinates. */
function caretPosition(): { path: string; line: number; character: number } | null {
  const tabs = useTabsStore.getState();
  const root = useProjectStore.getState().project?.root;
  const activeTab = tabs.groups.find((group) => group.id === tabs.activeGroupId)?.activeTab;
  const position = useActiveEditorStore.getState().editors[tabs.activeGroupId]?.getPosition();
  if (!root || !activeTab || !position) {
    return null;
  }
  return { path: joinPath(root, activeTab), line: position.lineNumber - 1, character: position.column - 1 };
}

export const PLAYBACK_COMMANDS: Command[] = [
  {
    id: 'playback.playPause',
    label: 'Playback: Play/Pause',
    category: 'Playback',
    // Not Space: the editor owns it. `mod+alt+m` is unbound in Monaco and on every platform.
    defaultKeybinding: 'mod+alt+m',
    run: async () => {
      if (!client || !(await ensureSession())) {
        return;
      }
      const state = usePlaybackStore.getState().state;
      await usePlaybackStore.getState().control(client, { action: state?.transport === 'playing' ? 'pause' : 'play' });
    },
  },
  {
    id: 'playback.stop',
    label: 'Playback: Stop',
    category: 'Playback',
    isEnabled: hasSession,
    ideOnlyReason:
      'stops an interactive session; `lilyforge playback play` stops by itself at the end, at `--until` or on Ctrl-C',
    run: async () => {
      if (client) await usePlaybackStore.getState().control(client, { action: 'stop' });
    },
  },
  {
    id: 'playback.playFromCursor',
    label: 'Playback: Play from Cursor',
    category: 'Playback',
    run: async () => {
      const position = caretPosition();
      if (!client || !position || !(await ensureSession())) {
        return;
      }
      const store = usePlaybackStore.getState();
      const located = await store.locate(client, position);
      if (!located || located.times.length === 0) {
        focusWorkbenchPanel('playback');
        return;
      }
      // Of several occurrences (an unfolded repeat), the first at or after the playhead.
      const now = store.state?.micros ?? 0;
      const at = located.times.find((time) => time >= now) ?? located.times[0] ?? 0;
      await store.control(client, { action: 'seek', micros: at });
      await store.control(client, { action: 'play' });
    },
  },
  {
    id: 'playback.resume',
    label: 'Playback: Resume in Latest Build',
    category: 'Playback',
    isEnabled: () => Boolean(usePlaybackStore.getState().state?.stale),
    ideOnlyReason: 'continues an interactive session through edits the editor tracked; the CLI has no session to continue',
    run: async () => {
      const session = usePlaybackStore.getState().session;
      if (!client || !session) {
        return;
      }
      const latest = latestMidiBuild(useBuildStore.getState().history, session['target-id']);
      if (latest && latest.id !== session['build-id']) {
        await usePlaybackStore.getState().resume(client, latest.id);
      }
    },
  },
  {
    id: 'playback.close',
    label: 'Playback: Close Session',
    category: 'Playback',
    isEnabled: hasSession,
    ideOnlyReason: 'releases the output an interactive session holds; `lilyforge playback play` releases it when it exits',
    run: async () => {
      if (client) await usePlaybackStore.getState().close(client);
    },
  },
];

/** `lilyforge playback` for every command that has one. */
export const PLAYBACK_CLI_EQUIVALENTS: Record<string, string> = {
  'playback.playPause': 'lilyforge playback play <FILE>',
  'playback.playFromCursor': 'lilyforge playback play <FILE> --from <SECONDS>',
};

export function useRegisterPlaybackCommands(bridgeClient: BridgeClient | undefined): void {
  useEffect(() => {
    client = bridgeClient;
  }, [bridgeClient]);
  useEffect(() => {
    for (const command of PLAYBACK_COMMANDS) registerCommand(command);
    return () => {
      for (const command of PLAYBACK_COMMANDS) unregisterCommand(command.id);
    };
  }, []);
}
