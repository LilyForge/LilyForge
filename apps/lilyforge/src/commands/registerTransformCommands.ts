// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * One palette command per transformation, each opening the transformation
 * dialog on the active editor's selection. Every one has a headless equivalent — the same
 * operation under `lilyforge transform` — which `commandCoverage.test.ts` checks.
 */

import { useEffect } from 'react';

import { useActiveEditorStore } from '../editor/tabs/activeEditorStore.js';
import { useTabsStore } from '../editor/tabs/tabsStore.js';
import { toLspRange } from '../editor/lsp/positions.js';
import { OPERATION_IDS, type OperationId } from '../transform/transformRequest.js';
import { useTransformStore } from '../transform/transformStore.js';
import { registerCommand, unregisterCommand, type Command } from './registry/index.js';

const LABELS: Record<OperationId, string> = {
  transpose: 'Transpose…',
  'transpose-interval': 'Transpose by Interval…',
  'to-absolute': 'Convert to Absolute Pitches',
  'to-relative': 'Convert to \\relative…',
  'change-language': 'Change Note-Name Language…',
  respell: 'Respell Pitches…',
  'scale-durations': 'Scale Durations…',
  'make-durations-explicit': 'Make Durations Explicit',
  'remove-redundant-durations': 'Remove Redundant Durations',
  'wrap-tuplet': 'Wrap in Tuplet…',
  'unwrap-tuplet': 'Remove Tuplet',
  'join-tied-notes': 'Join Tied Notes',
  'split-dotted-notes': 'Split Dotted Notes',
  'extract-variable': 'Extract Variable…',
  'inline-variable': 'Inline Variable…',
  'move-definition': 'Move Definition to Include…',
  wrap: 'Wrap in Scaffold…',
};

/** The active editor's file and selection, or `null` when no file is focused. */
export function activeTransformTarget(): { path: string; selection: ReturnType<typeof toLspRange> } | null {
  const tabs = useTabsStore.getState();
  const group = tabs.groups.find((candidate) => candidate.id === tabs.activeGroupId);
  const editor = useActiveEditorStore.getState().editors[tabs.activeGroupId];
  const selection = editor?.getSelection();
  if (!group?.activeTab || !selection) {
    return null;
  }
  return { path: group.activeTab, selection: toLspRange(selection) };
}

/** Open the dialog for `operation` on the active editor. `false` when there is no editor. */
export function openTransformDialog(operation?: OperationId): boolean {
  const target = activeTransformTarget();
  if (!target) {
    return false;
  }
  useTransformStore.getState().openFor(target, operation);
  return true;
}

export const TRANSFORM_COMMANDS: Command[] = OPERATION_IDS.map((id) => ({
  id: `transform.${id}`,
  label: `Transform: ${LABELS[id]}`,
  category: 'Authoring',
  isEnabled: () => activeTransformTarget() !== null,
  run: () => { openTransformDialog(id); },
}));

/** `lilyforge transform <operation>` for every palette command. */
export const TRANSFORM_CLI_EQUIVALENTS: Record<string, string> = Object.fromEntries(
  OPERATION_IDS.map((id) => [`transform.${id}`, `lilyforge transform ${id}`]),
);

export function useRegisterTransformCommands(): void {
  useEffect(() => {
    for (const command of TRANSFORM_COMMANDS) registerCommand(command);
    return () => { for (const command of TRANSFORM_COMMANDS) unregisterCommand(command.id); };
  }, []);
}
