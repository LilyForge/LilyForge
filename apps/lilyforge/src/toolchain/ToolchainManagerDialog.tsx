// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The LilyPond Toolchain Manager.
 *
 * # One surface, five ways in
 *
 * Settings, the status-bar indicator, the Build Manager's toolchain control, the no-toolchain
 * empty state and first-run onboarding all open **this** dialog, through the `toolchain.manage`
 * command and `useToolchainManagerStore.open()`. A contextual entry point may preselect an
 * installation or a scope; none of them opens a partial dialog of its own. 
 *
 * # What it shows that nothing showed before
 *
 * - **Refused candidates**, with `lilytool`'s own reason string — the answer to *why isn't my
 *   LilyPond detected?*, which `docs/CLI.md` §4.2 has printed all along and the bridge had no field
 *   to carry.
 * - **Unresolved bindings** — a path a user named that is not there. Distinct from a refusal, and
 *   shown *even when installations were found*, because that is exactly the case where it used to
 *   be invisible while a lower layer quietly took over.
 * - **The platform's own installation advice**, routed from `lilytool::Platform`, not a second
 *   IDE-only string.
 * - **Fingerprint-backed last-validation time** per installation.
 * - **Why this LilyPond?** — every precedence layer, in order, including the ones that said
 *   nothing, because "nobody configured this" is an answer a user needs as much as "this one won".
 *
 * # Keyboard
 *
 * An ordinary modal from `react-aria-components`: focus is trapped, Escape dismisses, and every
 * control is a real button or field in the tab order. Nothing here is reachable by pointer only.
 */

import { useEffect } from 'react';
import { useTranslation } from 'react-i18next';
import { Dialog as AriaDialog, Button as AriaButton, Heading, Modal, ModalOverlay } from 'react-aria-components';
import type { toolchainInventory } from '@lilyforge/lilybridge-client';

import { useBridgeClient } from '../bridge/BridgeContext.js';
import { pickProjectFolder } from '../bridge/dialog.js';
import { Button } from '../design-system/primitives/index.js';
import { EmptyState, StatusChip } from '../design-system/composites/index.js';
import { ICONS } from '../design-system/icons.js';
import { log } from '../log.js';
import { useTargetStore } from '../stores/targetStore.js';
import { hasNoToolchain, useToolchainManagerStore } from '../stores/toolchainManagerStore.js';
import '../design-system/primitives/Dialog.css';
import './ToolchainManagerDialog.css';

const CloseIcon = ICONS.close;

/** How long ago a probe ran, in words a person reads. */
function age(t: (key: string, options?: Record<string, unknown>) => string, unixMs: number): string {
  const seconds = Math.max(0, Math.round((Date.now() - unixMs) / 1000));
  if (seconds < 60) {
    return t('toolchain.validated.justNow');
  }
  if (seconds < 3600) {
    return t('toolchain.validated.minutes', { count: Math.round(seconds / 60) });
  }
  if (seconds < 86_400) {
    return t('toolchain.validated.hours', { count: Math.round(seconds / 3600) });
  }
  return t('toolchain.validated.days', { count: Math.round(seconds / 86_400) });
}

/** The tone a compatibility verdict is shown in. `undefined` compatibility means "no project open",
 * which is not a verdict — a neutral chip, not a warning about nothing. */
function compatibilityTone(
  compatibility: toolchainInventory.CompatibilityDto | null | undefined,
): 'success' | 'warning' | 'error' | 'neutral' {
  if (!compatibility) {
    return 'neutral';
  }
  if (!compatibility.usable) {
    return 'error';
  }
  return compatibility.complete ? 'success' : 'warning';
}

function compatibilityLabel(
  t: (key: string, options?: Record<string, unknown>) => string,
  compatibility: toolchainInventory.CompatibilityDto | null | undefined,
): string {
  if (!compatibility) {
    return t('toolchain.compatibility.unknown');
  }
  switch (compatibility.version.verdict) {
    case 'older':
      return t('toolchain.compatibility.older', {
        required: compatibility.version.required,
        found: compatibility.version.found,
      });
    case 'newer':
      return t('toolchain.compatibility.newer', { required: compatibility.version.required });
    default:
      return compatibility['missing-capabilities'].length > 0
        ? t('toolchain.compatibility.missing', {
            options: compatibility['missing-capabilities'].join(', '),
          })
        : t('toolchain.compatibility.compatible');
  }
}

export function ToolchainManagerDialog(): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const isOpen = useToolchainManagerStore((store) => store.isOpen);
  const close = useToolchainManagerStore((store) => store.close);
  const focus = useToolchainManagerStore((store) => store.focus);
  const inventory = useToolchainManagerStore((store) => store.inventory);
  const resolution = useToolchainManagerStore((store) => store.resolution);
  const summary = useToolchainManagerStore((store) => store.summary);
  const busy = useToolchainManagerStore((store) => store.busy);
  const error = useToolchainManagerStore((store) => store.error);
  const load = useToolchainManagerStore((store) => store.load);
  const rescan = useToolchainManagerStore((store) => store.rescan);
  const register = useToolchainManagerStore((store) => store.register);
  const forget = useToolchainManagerStore((store) => store.forget);
  const validate = useToolchainManagerStore((store) => store.validate);
  const bind = useToolchainManagerStore((store) => store.bind);
  const unbind = useToolchainManagerStore((store) => store.unbind);
  const activeTargetId = useTargetStore((store) => store.activeTargetId);

  useEffect(() => {
    if (isOpen && client) {
      void load(client, focus.target ?? activeTargetId ?? undefined);
    }
    // `focus.target`/`activeTargetId` are read rather than depended on: reopening the dialog is
    // what reloads it, and re-running on every target change while it is open would fight the
    // user's own navigation inside it.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isOpen, client]);

  const nothingInstalled = hasNoToolchain({ inventory });

  return (
    <ModalOverlay
      isOpen={isOpen}
      onOpenChange={(open) => { if (!open) { close(); } }}
      isDismissable
      className="lf-dialog__overlay"
    >
      <Modal className="lf-dialog__modal lf-toolchain-manager__modal">
        <AriaDialog aria-label={t('toolchain.manager.title')} className="lf-dialog">
          <div className="lf-dialog__header">
            <Heading slot="title" className="lf-dialog__title">
              {t('toolchain.manager.title')}
            </Heading>
            <AriaButton
              className="lf-dialog__close"
              onPress={close}
              aria-label={t('common.close', 'Close')}
            >
              <CloseIcon aria-hidden="true" className="lf-dialog__close-icon" />
            </AriaButton>
          </div>

          <div className="lf-toolchain-manager">
            <div className="lf-panel-toolbar lf-toolchain-manager__toolbar">
              <Button
                variant="secondary"
                size="sm"
                isDisabled={busy || !client}
                onPress={() => { if (client) { void rescan(client); } }}
              >
                {t('toolchain.manager.rescan')}
              </Button>
              <Button
                variant="primary"
                size="sm"
                isDisabled={busy || !client}
                onPress={() => {
                  // A native picker, and therefore IDE-only: `lilyforge toolchain add <PATH>` is
                  // the headless equivalent, and it takes the path as an argument because a CLI has
                  // no dialog to open. Accepts a *directory* because `lilytool` accepts an
                  // application bundle, an installation prefix or a `bin` directory as readily as
                  // the executable, and all four are things people have.
                  void (async () => {
                    try {
                      const path = await pickProjectFolder();
                      if (path && client) {
                        await register(client, path);
                      }
                    } catch (pickError: unknown) {
                      log.error('toolchain-manager', 'could not open the picker', pickError);
                    }
                  })();
                }}
              >
                {t('toolchain.manager.add')}
              </Button>
              {busy ? <span className="lf-toolchain-manager__busy">{t('toolchain.manager.busy')}</span> : null}
            </div>

            {summary ? (
              <p className="lf-toolchain-manager__summary" role="status">{summary}</p>
            ) : null}
            {error ? (
              <p className="lf-toolchain-manager__error" role="alert">
                {t('toolchain.manager.error', { message: error.message })}
              </p>
            ) : null}

            {nothingInstalled ? (
              <section className="lf-toolchain-manager__section">
                <EmptyState
                  icon="hammer"
                  message={t('toolchain.manager.none', {
                    platform: inventory?.platform ?? '',
                    version: inventory?.['minimum-supported-version'] ?? '',
                  })}
                />
                {/* The platform's own advice, verbatim from `lilytool::Platform::
                    installation_advice` — the same words `lilyforge toolchain check` prints, not a
                    second IDE-only string that would drift from it. */}
                <p className="lf-toolchain-manager__advice">{inventory?.['installation-advice']}</p>
                <p className="lf-toolchain-manager__advice lf-toolchain-manager__advice--dim">
                  {t('toolchain.manager.escapeHatch', {
                    variable: inventory?.['override-variable'] ?? 'LILYFORGE_LILYPOND',
                  })}
                </p>
              </section>
            ) : (
              <section className="lf-toolchain-manager__section">
                <h3 className="lf-toolchain-manager__heading lf-label-micro">
                  {t('toolchain.manager.installed')}
                </h3>
                <ul className="lf-toolchain-manager__list">
                  {inventory?.toolchains.map((entry) => (
                    <li
                      key={entry.toolchain.binary}
                      className="lf-toolchain-manager__row"
                      data-focused={focus.binary === entry.toolchain.binary ? 'true' : undefined}
                    >
                      <div className="lf-toolchain-manager__row-header">
                        <span className="lf-toolchain-manager__version">
                          {entry.label ?? t('toolchain.manager.version', {
                            version: entry.toolchain.version,
                          })}
                        </span>
                        <StatusChip
                          tone={compatibilityTone(entry.compatibility)}
                          label={compatibilityLabel(t, entry.compatibility)}
                        />
                        {entry['is-discovery-default'] ? (
                          <StatusChip tone="info" label={t('toolchain.manager.discoveryDefault')} />
                        ) : null}
                        {entry.registered ? (
                          <StatusChip tone="neutral" label={t('toolchain.manager.registered')} />
                        ) : null}
                        {entry['bound-at'].map((scope) => (
                          <StatusChip
                            key={scope}
                            tone="info"
                            label={t('toolchain.manager.boundAt', { scope })}
                          />
                        ))}
                      </div>
                      <dl className="lf-toolchain-manager__facts">
                        <dt>{t('toolchain.manager.binary')}</dt>
                        <dd><code>{entry.toolchain.binary}</code></dd>
                        {entry['registered-as'] ? (
                          <>
                            <dt>{t('toolchain.manager.registeredAs')}</dt>
                            <dd><code>{entry['registered-as']}</code></dd>
                          </>
                        ) : null}
                        <dt>{t('toolchain.manager.datadir')}</dt>
                        <dd><code>{entry.toolchain.datadir}</code></dd>
                        <dt>{t('toolchain.manager.guile')}</dt>
                        <dd>{entry.toolchain['guile-version'] ?? t('toolchain.manager.notReported')}</dd>
                        <dt>{t('toolchain.manager.foundVia')}</dt>
                        <dd>{entry.toolchain['discovered-via']}</dd>
                        {/* The fingerprint is what makes "last validated" mean
                            something — a binary replaced on disk no longer matches it, so the
                            probe is visibly stale rather than quietly wrong. */}
                        <dt>{t('toolchain.manager.validated')}</dt>
                        <dd>{age(t, entry.toolchain['validated-at-unix-ms'])}</dd>
                        {entry.toolchain.fingerprint ? (
                          <>
                            <dt>{t('toolchain.manager.fingerprint')}</dt>
                            <dd>
                              <code>
                                {t('toolchain.manager.fingerprintValue', {
                                  size: entry.toolchain.fingerprint['size-bytes'],
                                })}
                              </code>
                            </dd>
                          </>
                        ) : null}
                      </dl>
                      <div className="lf-toolchain-manager__row-actions">
                        <Button
                          variant="ghost"
                          size="sm"
                          isDisabled={busy || !client}
                          onPress={() => { if (client) { void validate(client, entry.toolchain.binary); } }}
                        >
                          {t('toolchain.manager.validate')}
                        </Button>
                        <Button
                          variant="ghost"
                          size="sm"
                          isDisabled={busy || !client}
                          onPress={() => {
                            if (client) { void bind(client, 'user', entry.toolchain.binary); }
                          }}
                        >
                          {t('toolchain.manager.useForUser')}
                        </Button>
                        <Button
                          variant="ghost"
                          size="sm"
                          isDisabled={busy || !client}
                          onPress={() => {
                            if (client) { void bind(client, 'workspace', entry.toolchain.binary); }
                          }}
                        >
                          {t('toolchain.manager.useForProject')}
                        </Button>
                        {entry.registered ? (
                          <Button
                            variant="ghost"
                            size="sm"
                            isDisabled={busy || !client}
                            onPress={() => { if (client) { void forget(client, entry.toolchain.binary); } }}
                          >
                            {t('toolchain.manager.forget')}
                          </Button>
                        ) : null}
                      </div>
                    </li>
                  ))}
                </ul>
              </section>
            )}

            {/* Shown before the refused list and never folded into it: "the
                LilyPond you asked for is not there" and "this is not LilyPond" are different
                problems with different fixes, and this one is shown even when installations *were*
                found, because that is precisely when it used to be invisible. */}
            {inventory && inventory.unresolved.length > 0 ? (
              <section className="lf-toolchain-manager__section">
                <h3 className="lf-toolchain-manager__heading lf-label-micro">
                  {t('toolchain.manager.unresolved')}
                </h3>
                <ul className="lf-toolchain-manager__reasons">
                  {inventory.unresolved.map((entry) => (
                    <li key={`${entry.source}:${entry.value}`} className="lf-toolchain-manager__reason lf-toolchain-manager__reason--unresolved">
                      <code>{entry.value}</code>
                      <span className="lf-toolchain-manager__reason-source">{entry.source}</span>
                      <span className="lf-toolchain-manager__reason-text">{entry.reason}</span>
                    </li>
                  ))}
                </ul>
              </section>
            ) : null}

            {inventory && inventory.rejected.length > 0 ? (
              <section className="lf-toolchain-manager__section">
                <h3 className="lf-toolchain-manager__heading lf-label-micro">
                  {t('toolchain.manager.rejected')}
                </h3>
                <ul className="lf-toolchain-manager__reasons">
                  {inventory.rejected.map((entry) => (
                    <li key={entry.path} className="lf-toolchain-manager__reason">
                      <code>{entry.path}</code>
                      <span className="lf-toolchain-manager__reason-source">{entry.source}</span>
                      <span className="lf-toolchain-manager__reason-text">{entry.reason}</span>
                    </li>
                  ))}
                </ul>
              </section>
            ) : null}

            {resolution ? (
              <section className="lf-toolchain-manager__section">
                <h3 className="lf-toolchain-manager__heading lf-label-micro">
                  {t('toolchain.manager.why', { requirement: resolution.requirement })}
                </h3>
                <ol className="lf-toolchain-manager__chain">
                  {resolution.steps.map((step, index) => (
                    <li
                      // The steps are a fixed, ordered walk of the precedence layers, so the
                      // position *is* the identity — two layers can name the same path and both be
                      // real, and no reordering is possible.
                      key={`${step.describes}-${String(index)}`}
                      className={`lf-toolchain-manager__step lf-toolchain-manager__step--${step.outcome.outcome}`}
                    >
                      <span className="lf-toolchain-manager__step-scope">{step.describes}</span>
                      <span className="lf-toolchain-manager__step-outcome">
                        {t(`toolchain.outcome.${step.outcome.outcome}`)}
                      </span>
                      {step.binary ? <code className="lf-toolchain-manager__step-binary">{step.binary}</code> : null}
                      {step.outcome.outcome === 'unresolved' ? (
                        <span className="lf-toolchain-manager__step-reason">{step.outcome.reason}</span>
                      ) : null}
                      {step.scope && step.outcome.outcome !== 'not-configured' ? (
                        <Button
                          variant="ghost"
                          size="sm"
                          isDisabled={busy || !client}
                          onPress={() => {
                            if (client && step.scope) {
                              void unbind(client, step.scope, focus.target ?? undefined);
                            }
                          }}
                        >
                          {t('toolchain.manager.clearBinding')}
                        </Button>
                      ) : null}
                    </li>
                  ))}
                </ol>
                {resolution['has-unresolved-binding'] ? (
                  <p className="lf-toolchain-manager__warning" role="alert">
                    {t('toolchain.manager.unresolvedWarning')}
                  </p>
                ) : null}
                {resolution['is-fallback'] ? (
                  <p className="lf-toolchain-manager__note">{t('toolchain.manager.fallbackNote')}</p>
                ) : null}
              </section>
            ) : null}
          </div>
        </AriaDialog>
      </Modal>
    </ModalOverlay>
  );
}
