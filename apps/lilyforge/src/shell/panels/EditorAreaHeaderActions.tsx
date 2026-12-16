// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The editor area's split controls, rendered into dockview's own right-header-actions slot.
 *
 * They used to sit in a toolbar strip that `SplitPane` drew above the document tabs — so every
 * open file had two full bands of chrome stacked over it, one for the dock tab, one for the
 * document tabs, and a third for three buttons that most sessions never press. The dock tab strip
 * already exists, already spans the editor area's full width, and has empty space to the right of
 * its single "Editor" tab; putting the controls there costs no vertical space at all.
 *
 * dockview renders this component for *every* group, so it renders nothing unless the group it is
 * given is the one showing the editor area — the Preview or the bottom panel have no splits to
 * arrange and must not grow controls that pretend otherwise.
 */

import { useTranslation } from 'react-i18next';
import type { IDockviewHeaderActionsProps } from 'dockview-react';
import { Button, Tooltip } from '../../design-system/primitives/index.js';
import { ICONS } from '../../design-system/icons.js';
import { useTabsStore } from '../../editor/tabs/tabsStore.js';
import './EditorAreaHeaderActions.css';

const SplitColumnsIcon = ICONS['split-columns'];
const SplitRowsIcon = ICONS['split-rows'];
const SplitAddIcon = ICONS['split-add'];
const SplitRemoveIcon = ICONS['split-remove'];

export function EditorAreaHeaderActions(props: IDockviewHeaderActionsProps): React.JSX.Element | null {
  const { t } = useTranslation();
  const direction = useTabsStore((store) => store.splitDirection);
  const setDirection = useTabsStore((store) => store.setSplitDirection);
  const splitActiveGroup = useTabsStore((store) => store.splitActiveGroup);
  const closeGroup = useTabsStore((store) => store.closeGroup);
  const groups = useTabsStore((store) => store.groups);
  const lastGroup = groups.at(-1);

  if (props.activePanel?.id !== 'editorArea') {
    return null;
  }

  return (
    <div className="lf-editor-header-actions">
      {/* The direction toggle shows the layout it will switch *to*, not the one in force: a control
          that pictures the current state gives the user nothing to predict the click from. */}
      <Tooltip content={t('editor.split.toggleDirection')}>
        <Button
          variant="ghost"
          size="sm"
          isIconOnly
          onPress={() => { setDirection(direction === 'horizontal' ? 'vertical' : 'horizontal'); }}
          aria-label={t('editor.split.toggleDirection')}
        >
          {direction === 'horizontal'
            ? <SplitRowsIcon aria-hidden="true" />
            : <SplitColumnsIcon aria-hidden="true" />}
        </Button>
      </Tooltip>
      <Tooltip content={t('editor.split.add')}>
        <Button
          variant="ghost"
          size="sm"
          isIconOnly
          onPress={() => splitActiveGroup()}
          aria-label={t('editor.split.add')}
        >
          <SplitAddIcon aria-hidden="true" />
        </Button>
      </Tooltip>
      {groups.length > 1 && lastGroup ? (
        <Tooltip content={t('editor.split.remove')}>
          <Button
            variant="ghost"
            size="sm"
            isIconOnly
            onPress={() => { closeGroup(lastGroup.id); }}
            aria-label={t('editor.split.remove')}
          >
            <SplitRemoveIcon aria-hidden="true" />
          </Button>
        </Tooltip>
      ) : null}
    </div>
  );
}
