// SPDX-License-Identifier: GPL-3.0-or-later

import { useTranslation } from 'react-i18next';
import { useToolchainStore } from '../../stores/toolchainStore.js';
import { useToolchainManagerStore } from '../../stores/toolchainManagerStore.js';
import { useProjectStore } from '../../stores/projectStore.js';
import { Button } from '../../design-system/primitives/index.js';
import { BuildTargetStatus } from './BuildTargetStatus.js';
import { BuildActivityStatus } from './BuildActivityStatus.js';
import { ThemeSwitcher } from '../../design-system/themes/ThemeSwitcher.js';
import { LocaleSwitcher } from '../../i18n/LocaleSwitcher.js';
import { EncodingStatus } from '../../editor/sync/EncodingStatus.js';
import { NotificationHistoryButton } from '../../notifications/NotificationHistoryButton.js';
import { WorkbenchLayoutMenu } from './WorkbenchLayoutMenu.js';
import { ICONS } from '../../design-system/icons.js';
import type { BridgeClient } from '../../bridge/client.js';
import './StatusBar.css';

const BranchIcon = ICONS.branch;

export interface StatusBarProps {
  bridgeClient: BridgeClient | undefined;
}

/**
 * "showing, at minimum, the active toolchain... and the active file's encoding/line-ending
 * (data the editor integration populates; the status bar's own layout and update
 * mechanism is this module's job)." The encoding/line-ending slot renders its documented
 * placeholder until the editor has a file to describe.
 */
export function StatusBar({ bridgeClient }: StatusBarProps): React.JSX.Element {
  const { t } = useTranslation();
  const status = useToolchainStore((store) => store.status);
  const toolchain = useToolchainStore((store) => store.toolchain);
  const project = useProjectStore((store) => store.project);
  const openToolchainManager = useToolchainManagerStore((store) => store.open);

  const toolchainLabel = ((): string => {
    if (status === 'loading' || status === 'idle') {
      return t('shell.statusBar.toolchain.loading');
    }
    if (status === 'error') {
      return t('shell.statusBar.toolchain.error');
    }
    return toolchain
      ? t('shell.statusBar.toolchain.label', { version: toolchain.version })
      : t('shell.statusBar.toolchain.none');
  })();

  /* The same four store states, expressed as the presentation state the dot beside the label is
   * tinted by (`StatusBar.css`). Derived here rather than in CSS from `status` directly because
   * `idle` and `loading` are one thing to a reader ("still finding out") and two things to the
   * store — and because "a toolchain was found" is `resolved && toolchain !== null`, which no
   * single store field carries. Colour never stands alone: `toolchainLabel` above already says
   * all of this in words. */
  const toolchainState = ((): 'loading' | 'error' | 'ready' | 'none' => {
    if (status === 'loading' || status === 'idle') {
      return 'loading';
    }
    if (status === 'error') {
      return 'error';
    }
    return toolchain ? 'ready' : 'none';
  })();

  return (
    // `role="status"` (a live region) is not an allowed ARIA role override for `<footer>`
    // (`aria-allowed-role`); the status semantics live on the inner `<div>` instead, with
    // `<footer>` kept for its own, separate landmark meaning — this region really is the bottom
    // of the shell's document structure.
    <footer className="lf-status-bar">
      <div className="lf-status-bar__row" role="status">
        {/* A real button in the tab order, not a `<span>` with a tinted dot.
            A user reading "No LilyPond found" now has somewhere to click, and it opens the same
            Toolchain Manager every other route opens, preselected on the active resolution. */}
        <span className="lf-status-bar__item" data-status={toolchainState}>
          <span className="lf-status-bar__dot" aria-hidden="true" />
          <Button
            variant="ghost"
            size="sm"
            className="lf-status-bar__button"
            aria-label={t('shell.statusBar.toolchain.manage')}
            onPress={() => {
              openToolchainManager(
                toolchain ? { binary: toolchain.binary } : {},
              );
            }}
          >
            {toolchainLabel}
          </Button>
        </span>
        <BuildTargetStatus />
        {/* Which branch the open project is on. It used to sit in the Project Explorer's header,
            where it competed for a 260px sidebar's width with the project's own name and truncated
            both; a status bar is where a workbench states which *variant* of the thing you have
            open, and it has the room to say it. `dirty` is carried by an asterisk rather than by
            colour alone. */}
        {project?.vcs.available && project.vcs.branch ? (
          <span className="lf-status-bar__item" title={project.vcs.head ?? undefined}>
            <BranchIcon aria-hidden="true" className="lf-status-bar__icon" />
            {project.vcs.branch}
            {project.vcs.dirty ? <span aria-hidden="true">*</span> : null}
            <span className="lf-visually-hidden">
              {project.vcs.dirty ? t('shell.statusBar.vcs.dirty') : t('shell.statusBar.vcs.clean')}
            </span>
          </span>
        ) : null}
        <BuildActivityStatus />
        <span className="lf-status-bar__spacer" />
        <span className="lf-status-bar__item">
          <WorkbenchLayoutMenu />
        </span>
        <span className="lf-status-bar__item lf-status-bar__theme-switcher">
          <ThemeSwitcher bridgeClient={bridgeClient} />
        </span>
        <span className="lf-status-bar__item lf-status-bar__locale-switcher">
          <LocaleSwitcher />
        </span>
        <span className="lf-status-bar__item">
          <EncodingStatus />
        </span>
        <span className="lf-status-bar__item">
          <NotificationHistoryButton />
        </span>
      </div>
    </footer>
  );
}
