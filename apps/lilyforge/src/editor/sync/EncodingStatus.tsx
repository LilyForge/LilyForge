// SPDX-License-Identifier: GPL-3.0-or-later

/** The status-bar encoding/line-ending slot (`../../shell/status-bar/StatusBar.tsx`,
 * built by the shell, populated here): the active tab's line ending, read from
 * `lilycore::text::Text`'s own detection (never assumed), changeable by the user. */

import { useTranslation } from 'react-i18next';
import { Select } from '../../design-system/primitives/index.js';
import { useTabsStore, type LineEnding } from '../tabs/tabsStore.js';

const LINE_ENDING_OPTIONS: { id: LineEnding; label: string }[] = [
  { id: 'lf', label: 'LF' },
  { id: 'cr-lf', label: 'CRLF' },
  { id: 'cr', label: 'CR' },
];

export function EncodingStatus(): React.JSX.Element {
  const { t } = useTranslation();
  const groups = useTabsStore((store) => store.groups);
  const activeGroupId = useTabsStore((store) => store.activeGroupId);
  const documents = useTabsStore((store) => store.documents);
  const setLineEnding = useTabsStore((store) => store.setLineEnding);

  const activeGroup = groups.find((group) => group.id === activeGroupId);
  const activePath = activeGroup?.activeTab;
  const document = activePath ? documents[activePath] : undefined;

  if (!document) {
    return <span>{t('shell.statusBar.encoding.unknown')}</span>;
  }

  return (
    <Select
      aria-label={t('editor.encoding.lineEnding')}
      label=""
      items={LINE_ENDING_OPTIONS}
      value={document.lineEnding}
      onChange={(value) => {
        if (value) {
          setLineEnding(document.path, value as LineEnding);
        }
      }}
    />
  );
}
