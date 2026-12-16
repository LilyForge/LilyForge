// SPDX-License-Identifier: GPL-3.0-or-later

/** VCS status dot and entry-point badge — presentation
 * over facts `ProjectFileDto` already computed (`vcs-status`, `is-entry-point`); nothing here
 * decides anything, including what the entry-point control does: `onBuild` is supplied by
 * `ProjectExplorer.tsx`, which owns the bridge client. A file with active diagnostics gets no
 * decoration of its own yet: this module's Monaco integration surfaces diagnostics as markers,
 * but the aggregated per-file count the Explorer would need comes from the (out of scope here)
 * Problems panel domain — see the editor's own scope.
 *
 * The entry-point marker is a real button rather than the `role="img"` badge it used to be: it is
 * drawn as a play triangle (`ICONS['entry-point']`) in the accent colour, which reads as "press
 * me to run this" to anyone who has used an IDE — an affordance that did nothing was a bug in the
 * signal, not in the reader. Pressing it builds that entry point, which is exactly what the shape
 * promises. */

import { useTranslation } from 'react-i18next';
import { Button as AriaButton } from 'react-aria-components';
import type { projectFileChanged } from '@lilyforge/lilybridge-client';
import { ICONS } from '../../design-system/icons.js';
import { StatusChip, type StatusChipTone } from '../../design-system/composites/index.js';
import { Tooltip } from '../../design-system/primitives/index.js';
import './decorations.css';

type ProjectFileDto = projectFileChanged.ProjectFileDto;
type VcsFileStatusDto = NonNullable<ProjectFileDto['vcs-status']>;

const EntryPointIcon = ICONS['entry-point'];

/** `decorations.css`'s own colour choice per status, carried over unchanged onto `StatusChip`'s
 * `dot` variant — a VCS status is a different vocabulary from the design system's evidence vocabulary (this
 * is source-control state, not an evidence claim about a build), so it maps to a plain
 * `StatusChipTone`, never `EvidencePresentation` (`docs/UX-UI.md` documents this distinction). */
const VCS_TONE: Record<Exclude<VcsFileStatusDto, 'clean' | 'ignored'>, StatusChipTone> = {
  modified: 'warning',
  conflicted: 'warning',
  untracked: 'success',
  staged: 'info',
};

export function FileDecoration({
  file,
  onBuild,
}: {
  file: ProjectFileDto;
  /** Build this entry point. Omitted when there is nothing to build through (no bridge
   * connection), in which case the marker falls back to the non-interactive badge — a disabled
   * button that can never become enabled while the row is on screen would only be a dead
   * control with extra steps. */
  onBuild?: () => void;
}): React.JSX.Element | null {
  const { t } = useTranslation();
  const vcsStatus = file['vcs-status'];
  const showVcsDot = vcsStatus && vcsStatus !== 'clean' && vcsStatus !== 'ignored';

  if (!showVcsDot && !file['is-entry-point']) {
    return null;
  }

  return (
    <>
      {file['is-entry-point'] ? (
        onBuild ? (
          <Tooltip content={t('explorer.buildEntry', { file: file.path })}>
            <AriaButton
              className="lf-explorer__entry-button"
              aria-label={t('explorer.buildEntry', { file: file.path })}
              // The surrounding `Tree`'s `onAction` claims a press on the row (it opens the
              // file), so without this the same click would both build and open — the chevron
              // button in `Tree.tsx` stops its own press for the mirror-image reason.
              onPointerDown={(event) => { event.stopPropagation(); }}
              onPress={onBuild}
            >
              <EntryPointIcon aria-hidden="true" className="lf-explorer__entry-badge" />
            </AriaButton>
          </Tooltip>
        ) : (
          <EntryPointIcon
            aria-label={t('explorer.entryPoint')}
            role="img"
            className="lf-explorer__entry-badge"
          />
        )
      ) : null}
      {/* `data-persistent`: a VCS status is state, not an action, and `Tree.css` keeps state
          visible at rest while fading the actions in only on hover. A dot the reader has to go
          looking for row by row would not be worth showing in a tree at all. */}
      {showVcsDot ? (
        <span data-persistent="true" className="lf-explorer__vcs">
          <StatusChip
            tone={VCS_TONE[vcsStatus]}
            label={t(`explorer.vcsStatus.${vcsStatus}`)}
            icon={null}
            variant="dot"
          />
        </span>
      ) : null}
    </>
  );
}
