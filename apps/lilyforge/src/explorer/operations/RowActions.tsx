// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The actions available on one Project Explorer row, as a visible menu button **and** as the
 * right-click context menu.
 *
 * # One list, two ways to reach it
 *
 * The rule is exact: right-click opens a menu whose items are *exactly* the
 * visible row actions, and the visible button **remains**, so no action becomes right-click-only.
 * That is why {@link rowActions} exists and both surfaces render it — a second, hand-kept list
 * would drift, and the one it would drift towards is the right-click-only menu the rule
 * excludes.
 *
 * The visible button is not a fallback for the context menu. A right-click affordance with no
 * visible equivalent is undiscoverable by touch and by anyone who has never right-clicked a tree;
 * the button is the discoverable route and the context menu is the fast one.
 */

import { rowActions, type RowActionHandlers } from './rowActionItems.js';
import { useTranslation } from 'react-i18next';
import { Menu } from '../../design-system/primitives/index.js';

export function RowActions(handlers: RowActionHandlers): React.JSX.Element {
  const { t } = useTranslation();
  return <Menu icon="more-actions" label={t('explorer.rowActions')} items={rowActions(t, handlers)} />;
}
