// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The new-project wizard: drives `lilyproject`'s real
 * `templates()`/`instantiate()` directly through the `project` bridge domain. The template form's
 * fields are exactly `TemplateVarsDto`'s fields — title, composer, instrument — no more, no fewer,
 * so this UI cannot silently support a template variable `lilyproject` does not.
 *
 * One window of one size, with the steps listed beside their content. The first step chooses the
 * starting point; a template then needs only its project details, and **Custom instrumentation**
 * continues through the three steps of `AdvancedWizard`, which generates a multi-file score and
 * parts project from an instrumentation specification.
 */

import {
  Button as AriaButton,
  Dialog as AriaDialog,
  Heading,
  Modal,
  ModalOverlay,
  RadioButton,
  RadioField,
  RadioGroup,
} from 'react-aria-components';
import { Plus } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useBridgeClient } from '../bridge/BridgeContext.js';
import { pickProjectFolder } from '../bridge/dialog.js';
import { requestOpenProject } from '../project/projectLifecycle.js';
import { Button, Input } from '../design-system/primitives/index.js';
import { AdvancedWizard } from './AdvancedWizard.js';
import { canCreateProject, destinationOf, useAdvancedWizardStore, type WizardStep } from './advancedWizardStore.js';
import { useNewProjectWizardStore } from './newProjectWizardStore.js';
import { TemplateThumbnail } from './TemplateThumbnail.js';
import { log } from '../log.js';
import { DialogCloseButton } from '../design-system/primitives/Dialog.js';
import '../design-system/primitives/Dialog.css';
import './NewProjectWizardDialog.css';

type StepId = 'start' | 'project' | WizardStep;

/** The starting-point choice that is not a template; no template can have this id. */
const CUSTOM = ':custom';

function StartStep(): React.JSX.Element {
  const { t } = useTranslation();
  const { status, error, templates, selectedTemplateId, selectTemplate, mode, setMode } = useNewProjectWizardStore();

  return (
    <div className="lf-new-project-wizard__step">
      <p className="lf-new-project-wizard__lede">{t('newProjectWizard.startHint')}</p>
      {status === 'loading-templates' ? <p role="status">{t('newProjectWizard.loadingTemplates')}</p> : null}
      {error ? <p role="alert" className="lf-new-project-wizard__error">{error}</p> : null}
      <RadioGroup
        aria-label={t('newProjectWizard.stepStart')}
        className="lf-new-project-wizard__choices"
        value={mode === 'custom' ? CUSTOM : selectedTemplateId}
        onChange={(choice) => {
          if (choice === CUSTOM) {
            setMode('custom');
          } else {
            setMode('template');
            selectTemplate(choice);
          }
        }}
      >
        {templates.map((template) => (
          <RadioField key={template.id} value={template.id} className="lf-new-project-wizard__choice">
            <RadioButton className="lf-new-project-wizard__choice-button">
              <TemplateThumbnail templateId={template.id} />
              <span className="lf-new-project-wizard__choice-text">
                <span className="lf-new-project-wizard__choice-name">{template.name}</span>
                <span className="lf-new-project-wizard__choice-description">{template.description}</span>
              </span>
            </RadioButton>
          </RadioField>
        ))}
        <RadioField value={CUSTOM} className="lf-new-project-wizard__choice lf-new-project-wizard__choice--custom">
          <RadioButton className="lf-new-project-wizard__choice-button">
            <span className="lf-new-project-wizard__thumb lf-new-project-wizard__thumb--empty" aria-hidden="true">
              <Plus size={16} strokeWidth={1.5} />
            </span>
            <span className="lf-new-project-wizard__choice-text">
              <span className="lf-new-project-wizard__choice-name">{t('newProjectWizard.modeCustom')}</span>
              <span className="lf-new-project-wizard__choice-description">{t('newProjectWizard.customHint')}</span>
            </span>
          </RadioButton>
        </RadioField>
      </RadioGroup>
    </div>
  );
}

function ProjectStep(): React.JSX.Element {
  const { t } = useTranslation();
  const store = useNewProjectWizardStore();

  const handlePickFolder = async (): Promise<void> => {
    try {
      const path = await pickProjectFolder();
      if (path) {
        store.setParentDirectory(path);
      }
    } catch (pickError: unknown) {
      log.error('new-project-wizard', 'could not open the folder picker', pickError);
    }
  };

  return (
    <div className="lf-new-project-wizard__step">
      <div className="lf-new-project-wizard__folder">
        <Input label={t('newProjectWizard.parentDirectory')} value={store.parentDirectory} isReadOnly />
        <Button onPress={() => { void handlePickFolder(); }}>{t('newProjectWizard.chooseFolder')}</Button>
      </div>
      <div className="lf-new-project-wizard__fields">
        <Input label={t('newProjectWizard.projectName')} value={store.projectName} onChange={store.setProjectName} />
        {store.selectedTemplateId === 'solo' ? (
          <Input label={t('newProjectWizard.instrument')} value={store.instrument} onChange={store.setInstrument} />
        ) : <span />}
        <Input label={t('newProjectWizard.titleField')} value={store.title} onChange={store.setTitle} />
        <Input label={t('newProjectWizard.composer')} value={store.composer} onChange={store.setComposer} />
      </div>
      {store.error ? <p role="alert" className="lf-new-project-wizard__error">{store.error}</p> : null}
    </div>
  );
}

export function NewProjectWizardDialog(): React.JSX.Element | null {
  const isOpen = useNewProjectWizardStore((store) => store.isOpen);
  return isOpen ? <OpenWizard /> : null;
}

function OpenWizard(): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const wizard = useNewProjectWizardStore();
  const advanced = useAdvancedWizardStore();
  const { mode, started, setStarted, close } = wizard;
  const isCustom = mode === 'custom';

  const steps: { id: StepId; label: string }[] = [
    { id: 'start', label: t('newProjectWizard.stepStart') },
    ...(isCustom
      ? [
          { id: 'ensemble' as const, label: t('advancedWizard.stepEnsemble') },
          { id: 'targets' as const, label: t('advancedWizard.stepTargets') },
          { id: 'review' as const, label: t('advancedWizard.stepReview') },
        ]
      : [{ id: 'project' as const, label: t('newProjectWizard.stepProject') }]),
  ];
  const step: StepId = !started ? 'start' : isCustom ? advanced.step : 'project';
  const position = steps.findIndex((candidate) => candidate.id === step);
  const previous = steps[position - 1];
  const next = steps[position + 1];

  const goTo = (id: StepId): void => {
    setStarted(id !== 'start');
    if (id !== 'start' && id !== 'project') {
      advanced.setStep(id);
    }
  };

  const handleCreate = async (): Promise<void> => {
    if (!client) {
      return;
    }
    if (isCustom) {
      const root = await advanced.create(client);
      if (root) {
        close();
        advanced.reset();
        requestOpenProject(client, root);
      }
      return;
    }
    try {
      const into = await wizard.create(client);
      requestOpenProject(client, into);
    } catch {
      // `error`/`status` already carry the failure for display; the dialog stays open so the
      // user can correct the target and retry, matching the "surface the exact reason".
    }
  };

  const creating = isCustom ? advanced.creating : wizard.status === 'creating';
  const canCreate = isCustom
    ? Boolean(client) && canCreateProject(advanced)
    : Boolean(client && wizard.selectedTemplateId && wizard.parentDirectory.trim() && wizard.projectName.trim()) && !creating;
  const destination = isCustom
    ? destinationOf(advanced.parentDirectory, advanced.folderName)
    : destinationOf(wizard.parentDirectory, wizard.projectName);
  const choice = isCustom
    ? t('newProjectWizard.modeCustom')
    : wizard.templates.find((template) => template.id === wizard.selectedTemplateId)?.name;

  return (
    <ModalOverlay
      className="lf-dialog__overlay"
      isOpen
      isDismissable
      onOpenChange={(open) => {
        if (!open) {
          close();
        }
      }}
    >
      <Modal className="lf-dialog__modal lf-new-project-wizard__modal">
        <AriaDialog className="lf-new-project-wizard">
          <div className="lf-new-project-wizard__header">
            <Heading slot="title" className="lf-new-project-wizard__title">
              {t('newProjectWizard.title')}
            </Heading>
            <DialogCloseButton onPress={close} />
          </div>

          <div className="lf-new-project-wizard__body">
            <nav className="lf-new-project-wizard__rail" aria-label={t('advancedWizard.steps')}>
              <ol className="lf-new-project-wizard__steps">
                {steps.map(({ id, label }, index) => (
                  <li key={id}>
                    <AriaButton
                      className="lf-new-project-wizard__step-button"
                      aria-current={id === step ? 'step' : undefined}
                      isDisabled={id === 'project' && !wizard.selectedTemplateId}
                      onPress={() => { goTo(id); }}
                    >
                      <span className="lf-new-project-wizard__step-number" aria-hidden="true">{index + 1}</span>
                      {label}
                    </AriaButton>
                  </li>
                ))}
              </ol>
              {started && choice ? <p className="lf-new-project-wizard__choice-made">{choice}</p> : null}
            </nav>
            {/* Keyed by step, so each one opens at its top. */}
            <div key={step} className="lf-new-project-wizard__main">
              {step === 'start' ? <StartStep /> : step === 'project' ? <ProjectStep /> : <AdvancedWizard />}
            </div>
          </div>

          <div className="lf-new-project-wizard__footer">
            <span className="lf-new-project-wizard__destination" title={destination ?? undefined}>
              {started ? destination : null}
            </span>
            {previous ? (
              <Button variant="ghost" onPress={() => { goTo(previous.id); }}>{t('newProjectWizard.back')}</Button>
            ) : null}
            {next ? (
              <Button
                variant="primary"
                isDisabled={next.id === 'project' && !wizard.selectedTemplateId}
                onPress={() => { goTo(next.id); }}
              >
                {t('newProjectWizard.next')}
              </Button>
            ) : (
              <Button variant="primary" isDisabled={!canCreate} onPress={() => { void handleCreate(); }}>
                {creating ? t('newProjectWizard.creating') : t('newProjectWizard.create')}
              </Button>
            )}
          </div>
        </AriaDialog>
      </Modal>
    </ModalOverlay>
  );
}
