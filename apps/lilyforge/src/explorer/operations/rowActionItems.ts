// SPDX-License-Identifier: GPL-3.0-or-later

import type { MenuAction } from '../../design-system/primitives/index.js';

export interface RowActionHandlers {
  onRename: () => void;
  onMove: () => void;
  onDelete: () => void;
  /** Reveal this file in the platform's file manager. Absent when the running build has no such
   * capability — a control that cannot work is not shown rather than shown and inert.
   * */
  onReveal?: () => void;
  /** Copy the file's project-relative path. */
  onCopyPath: () => void;
}

/**
 * The row's actions, in menu order. Shared verbatim by the visible button and the context menu.
 *
 * `t` is passed rather than hooked so this can be called from a `useMemo` in the tree builder as
 * well as from a component.
 */
export function rowActions(
  t: (key: string) => string,
  handlers: RowActionHandlers,
): MenuAction[] {
  const actions: MenuAction[] = [
    { id: 'rename', label: t('explorer.rename'), onAction: handlers.onRename },
    { id: 'move', label: t('explorer.move'), onAction: handlers.onMove },
    { id: 'copyPath', label: t('explorer.copyPath'), onAction: handlers.onCopyPath },
  ];
  if (handlers.onReveal) {
    actions.push({ id: 'reveal', label: t('explorer.reveal'), onAction: handlers.onReveal });
  }
  actions.push({
    id: 'delete',
    label: t('explorer.delete'),
    onAction: handlers.onDelete,
    isSeparatorBefore: true,
  });
  return actions;
}
