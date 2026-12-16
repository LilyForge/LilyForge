// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The first-run route.
 *
 * # Why a route rather than a better empty state
 *
 * With no toolchain and no project, this application used to present a dozen empty panels and an
 * editor area offering Open File and Open Folder. Nothing said that LilyForge needs a LilyPond, or
 * where one comes from, or what happens after a folder is opened. The audit's finding is not that
 * the empty states are ugly; it is that there was no *sequence* — and the five things a new user has
 * to do are a sequence, each one only useful once the one before it is done.
 *
 * # Every step is an existing command
 *
 * The toolchain step opens the shared Toolchain Manager. The project step opens the same folder
 * picker and template wizard the Command Palette does. The build step runs the same `build/run`
 * through the same trust confirmation. Nothing here is a second implementation, which is what keeps
 * this optional: an experienced user who never opens it reaches all five the same way.
 *
 * # Completion is read, never recorded
 *
 * Each step's tick comes from the store that owns the fact — a resolved toolchain, an open project,
 * a non-empty target list, a finished build. So doing a step *outside* the wizard ticks it here,
 * and the wizard cannot claim progress the application does not actually have.
 *
 * # Nothing here fetches anything
 *
 * The design is explicit: no executables, no network. The toolchain step detects what is installed and
 * lets the user register a path they already have; "continue in editor-only mode" is a real,
 * offered answer rather than a dead end, since editing and navigating work without LilyPond.
 */

import { useEffect } from 'react';
import { useTranslation } from 'react-i18next';
import { Dialog as AriaDialog, Heading, Modal, ModalOverlay } from 'react-aria-components';

import { useBridgeClient } from '../bridge/BridgeContext.js';
import { pickProjectFolder } from '../bridge/dialog.js';
import { Button } from '../design-system/primitives/index.js';
import { StatusChip } from '../design-system/composites/index.js';
import '../design-system/primitives/Dialog.css';
import { log } from '../log.js';
import { useNewProjectWizardStore } from '../new-project-wizard/newProjectWizardStore.js';
import { requestOpenProject } from '../project/projectLifecycle.js';
import { focusWorkbenchPanel } from '../shell/workbench/actions.js';
import { useBuildStore } from '../stores/buildStore.js';
import { useLayoutStore } from '../stores/layoutStore.js';
import { useManifestStore } from '../stores/manifestStore.js';
import { useOnboardingStore, ONBOARDING_STEPS, type OnboardingStep } from '../stores/onboardingStore.js';
import { useProjectStore } from '../stores/projectStore.js';
import { useTargetStore } from '../stores/targetStore.js';
import { useToolchainManagerStore } from '../stores/toolchainManagerStore.js';
import { useToolchainStore } from '../stores/toolchainStore.js';
import { useDocsStore } from '../stores/docsStore.js';
import { withTrustConfirmation } from '../trust/withTrustConfirmation.js';
import './OnboardingDialog.css';

export function OnboardingDialog(): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const isOpen = useOnboardingStore((store) => store.isOpen);
  const step = useOnboardingStore((store) => store.step);
  const open = useOnboardingStore((store) => store.open);
  const close = useOnboardingStore((store) => store.close);
  const goTo = useOnboardingStore((store) => store.goTo);
  const next = useOnboardingStore((store) => store.next);

  const seen = useLayoutStore((store) => store.state.onboardingSeen);
  const setSeen = useLayoutStore((store) => store.setOnboardingSeen);
  const toolchain = useToolchainStore((store) => store.toolchain);
  const toolchainStatus = useToolchainStore((store) => store.status);
  const project = useProjectStore((store) => store.project);
  const targets = useTargetStore((store) => store.targets);
  const activeTargetId = useTargetStore((store) => store.activeTargetId);
  const history = useBuildStore((store) => store.history);

  const done: Record<OnboardingStep, boolean> = {
    toolchain: toolchain !== null,
    project: Boolean(project),
    targets: targets.length > 0,
    profile: activeTargetId !== null,
    build: history.length > 0,
  };

  // Open unasked exactly once, and only for someone who genuinely has nothing: no LilyPond and no
  // project. Waiting for `toolchainStatus` to settle matters — opening while the probe is still
  // running would show "no LilyPond found" to someone who has one.
  useEffect(() => {
    if (seen || isOpen) {
      return;
    }
    if (toolchainStatus === 'loaded' && !toolchain && !project) {
      open('toolchain');
    }
  }, [seen, isOpen, toolchainStatus, toolchain, project, open]);

  function dismiss(): void {
    setSeen(true, client);
    close();
  }

  return (
    <ModalOverlay
      isOpen={isOpen}
      onOpenChange={(nextOpen) => { if (!nextOpen) { close(); } }}
      isDismissable
      className="lf-dialog__overlay"
    >
      <Modal className="lf-dialog__modal lf-onboarding__modal">
        <AriaDialog aria-label={t('onboarding.title')} className="lf-dialog">
          <div className="lf-dialog__header">
            <Heading slot="title" className="lf-dialog__title">
              {t('onboarding.title')}
            </Heading>
          </div>
          <p className="lf-onboarding__intro">{t('onboarding.intro')}</p>

          <ol className="lf-onboarding__steps">
            {ONBOARDING_STEPS.map((id, index) => (
              <li
                key={id}
                className="lf-onboarding__step"
                data-current={id === step}
                data-done={done[id]}
              >
                <button
                  type="button"
                  className="lf-onboarding__step-header"
                  aria-expanded={id === step}
                  onClick={() => { goTo(id); }}
                >
                  <span className="lf-onboarding__number">{index + 1}</span>
                  <span className="lf-onboarding__step-title">{t(STEP_TITLE[id])}</span>
                  <StatusChip
                    tone={done[id] ? 'verified' : 'unresolved'}
                    label={t(done[id] ? 'onboarding.done' : 'onboarding.todo')}
                  />
                </button>
                {id === step ? (
                  <div className="lf-onboarding__body">
                    <p>{t(STEP_BODY[id])}</p>
                    <div className="lf-onboarding__actions">
                      {id === 'toolchain' ? (
                        <>
                          <Button
                            variant="primary"
                            onPress={() => { useToolchainManagerStore.getState().open(); }}
                          >
                            {t('onboarding.openToolchainManager')}
                          </Button>
                          <Button variant="ghost" onPress={next}>
                            {t('onboarding.editorOnly')}
                          </Button>
                        </>
                      ) : null}

                      {id === 'project' ? (
                        <>
                          <Button
                            variant="primary"
                            onPress={() => {
                              pickProjectFolder()
                                .then((path) => {
                                  if (path && client) {
                                    requestOpenProject(client, path);
                                  }
                                })
                                .catch((error: unknown) => {
                                  log.error('onboarding', 'could not open the folder picker', error);
                                });
                            }}
                          >
                            {t('onboarding.openFolder')}
                          </Button>
                          <Button
                            variant="secondary"
                            isDisabled={!client}
                            onPress={() => {
                              if (client) {
                                void useNewProjectWizardStore.getState().open(client);
                              }
                            }}
                          >
                            {t('onboarding.newFromTemplate')}
                          </Button>
                        </>
                      ) : null}

                      {id === 'targets' ? (
                        <>
                          <Button
                            variant="primary"
                            isDisabled={!client}
                            onPress={() => {
                              if (client) {
                                void useManifestStore.getState().open(client);
                              }
                            }}
                          >
                            {t('onboarding.reviewEntries')}
                          </Button>
                          <span className="lf-onboarding__note">
                            {targets.length > 0
                              ? t('onboarding.targetsFound', { count: targets.length })
                              : t('onboarding.targetsNone')}
                          </span>
                        </>
                      ) : null}

                      {id === 'profile' ? (
                        <>
                          <Button
                            variant="primary"
                            onPress={() => { focusWorkbenchPanel('buildManager'); }}
                          >
                            {t('onboarding.openBuildManager')}
                          </Button>
                          <Button
                            variant="secondary"
                            onPress={() => {
                              // "with visible scope and precedence" — that is the Toolchain
                              // Manager's own **Why this LilyPond?** view, not a summary of it.
                              useToolchainManagerStore.getState().open({
                                target: activeTargetId ?? undefined,
                              });
                            }}
                          >
                            {t('onboarding.whyThisLilyPond')}
                          </Button>
                        </>
                      ) : null}

                      {id === 'build' ? (
                        <>
                          <Button
                            variant="primary"
                            isDisabled={!client || !project}
                            onPress={() => {
                              if (!client) {
                                return;
                              }
                              // The same trust dance and the same `build/run` every other build
                              // trigger uses.
                              withTrustConfirmation(t('onboarding.runFirstBuild'), (trust) =>
                                useBuildStore.getState().run(client, {
                                  target: activeTargetId ?? undefined,
                                  trust,
                                }),
                              ).catch(() => {
                                // `run` records the failure in the store, and the finished build
                                // raises its own notification with a route to the fix.
                              });
                            }}
                          >
                            {t('onboarding.runFirstBuild')}
                          </Button>
                          <Button
                            variant="secondary"
                            onPress={() => { focusWorkbenchPanel('artifacts'); }}
                          >
                            {t('onboarding.showArtifacts')}
                          </Button>
                        </>
                      ) : null}

                      {index < ONBOARDING_STEPS.length - 1 ? (
                        <Button variant="ghost" onPress={next}>
                          {t('onboarding.nextStep')}
                        </Button>
                      ) : null}
                    </div>
                  </div>
                ) : null}
              </li>
            ))}
          </ol>

          <div className="lf-onboarding__footer">
            <Button
              variant="secondary"
              onPress={() => {
                close();
                focusWorkbenchPanel('documentation');
                useDocsStore.getState().openInspectionTour();
              }}
            >
              {t('onboarding.inspectionTour')}
            </Button>
            <Button variant="ghost" onPress={dismiss}>
              {t('onboarding.dontShowAgain')}
            </Button>
            <Button variant="secondary" onPress={close}>
              {t('onboarding.later')}
            </Button>
          </div>
        </AriaDialog>
      </Modal>
    </ModalOverlay>
  );
}

/** One key per step. A `Record`, not a template — `i18next-cli`'s extractor cannot see a key built
 * from a variable and would prune all ten. */
const STEP_TITLE: Record<OnboardingStep, string> = {
  toolchain: 'onboarding.stepToolchain',
  project: 'onboarding.stepProject',
  targets: 'onboarding.stepTargets',
  profile: 'onboarding.stepProfile',
  build: 'onboarding.stepBuild',
};

const STEP_BODY: Record<OnboardingStep, string> = {
  toolchain: 'onboarding.bodyToolchain',
  project: 'onboarding.bodyProject',
  targets: 'onboarding.bodyTargets',
  profile: 'onboarding.bodyProfile',
  build: 'onboarding.bodyBuild',
};
