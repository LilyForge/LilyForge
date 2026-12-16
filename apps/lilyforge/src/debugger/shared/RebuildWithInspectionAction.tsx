// SPDX-License-Identifier: GPL-3.0-or-later

import { useTranslation } from 'react-i18next';
import { Button, type ButtonProps } from '../../design-system/primitives/index.js';
import { useRebuildWithInspection } from './useRebuildWithInspection.js';

export type RebuildWithInspectionActionProps = Pick<ButtonProps, 'variant' | 'size' | 'className'>;

/** The one "Rebuild with Inspection" trigger every debugger panel mounts, both in its empty state
 * (no instrumented build yet) and in its main view (reachable without needing to guess that
 * the empty state was the only place to ask for a fresh one). */
export function RebuildWithInspectionAction({
  variant = 'secondary',
  size,
  className,
}: RebuildWithInspectionActionProps): React.JSX.Element {
  const { t } = useTranslation();
  const { rebuilding, canRebuild, rebuild } = useRebuildWithInspection();

  return (
    <Button
      variant={variant}
      size={size}
      className={className}
      onPress={rebuild}
      isDisabled={rebuilding || !canRebuild}
    >
      {rebuilding ? t('debugger.rebuilding') : t('debugger.rebuild')}
    </Button>
  );
}
