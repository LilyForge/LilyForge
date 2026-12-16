// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The new-project wizard: drives `lilyproject`'s real
 * `templates()`/`instantiate()` directly through the `project` bridge domain. The form fields are
 * exactly `TemplateVarsDto`'s fields — title, composer, instrument — no more, no fewer, so this
 * UI cannot silently support a template variable `lilyproject` does not.
 *
 * The authoring tools extends it rather than replacing it: **Template** is the six-template form
 * above, unchanged; **Custom instrumentation** is `AdvancedWizard`, which generates a multi-file
 * score and parts project from an instrumentation specification.
 */

import { Dialog as AriaDialog, Heading, Modal, ModalOverlay } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useBridgeClient } from '../bridge/BridgeContext.js';
import { pickProjectFolder } from '../bridge/dialog.js';
import { requestOpenProject } from '../project/projectLifecycle.js';
import { Button, Input, Select, Tabs } from '../design-system/primitives/index.js';
import { AdvancedWizard } from './AdvancedWizard.js';
import { useNewProjectWizardStore } from './newProjectWizardStore.js';
import { log } from '../log.js';
import { DialogCloseButton } from '../design-system/primitives/Dialog.js';
import '../design-system/primitives/Dialog.css';
import './NewProjectWizardDialog.css';

export function NewProjectWizardDialog(): React.JSX.Element | null {
  const { t } = useTranslation();
  const client = useBridgeClient();

  const isOpen = useNewProjectWizardStore((store) => store.isOpen);
  const mode = useNewProjectWizardStore((store) => store.mode);
  const setMode = useNewProjectWizardStore((store) => store.setMode);
  const status = useNewProjectWizardStore((store) => store.status);
  const error = useNewProjectWizardStore((store) => store.error);
  const templates = useNewProjectWizardStore((store) => store.templates);
  const selectedTemplateId = useNewProjectWizardStore((store) => store.selectedTemplateId);
  const selectTemplate = useNewProjectWizardStore((store) => store.selectTemplate);
  const parentDirectory = useNewProjectWizardStore((store) => store.parentDirectory);
  const setParentDirectory = useNewProjectWizardStore((store) => store.setParentDirectory);
  const projectName = useNewProjectWizardStore((store) => store.projectName);
  const setProjectName = useNewProjectWizardStore((store) => store.setProjectName);
  const title = useNewProjectWizardStore((store) => store.title);
  const setTitle = useNewProjectWizardStore((store) => store.setTitle);
  const composer = useNewProjectWizardStore((store) => store.composer);
  const setComposer = useNewProjectWizardStore((store) => store.setComposer);
  const instrument = useNewProjectWizardStore((store) => store.instrument);
  const setInstrument = useNewProjectWizardStore((store) => store.setInstrument);
  const close = useNewProjectWizardStore((store) => store.close);
  const create = useNewProjectWizardStore((store) => store.create);

  if (!isOpen) {
    return null;
  }

  const selectedTemplate = templates.find((template) => template.id === selectedTemplateId);

  const handlePickFolder = async (): Promise<void> => {
    try {
      const path = await pickProjectFolder();
      if (path) {
        setParentDirectory(path);
      }
    } catch (pickError: unknown) {
      log.error('new-project-wizard', 'could not open the folder picker', pickError);
    }
  };

  const handleCreate = async (): Promise<void> => {
    if (!client) {
      return;
    }
    try {
      const into = await create(client);
      requestOpenProject(client, into);
    } catch {
      // `error`/`status` already carry the failure for display; the dialog stays open so the
      // user can correct the target and retry, matching the "surface the exact reason".
    }
  };

  const templateForm = (
    <div className="lf-new-project-wizard__template">
      {status === 'loading-templates' ? (
        <p>{t('newProjectWizard.loadingTemplates')}</p>
      ) : (
        <>
          <Select
            label={t('newProjectWizard.template')}
            items={templates.map((template) => ({ id: template.id, label: template.name }))}
            value={selectedTemplateId ?? ''}
            onChange={(key) => { selectTemplate(String(key)); }}
          />
          {selectedTemplate ? (
            <p className="lf-new-project-wizard__description">
              {selectedTemplate.description}
            </p>
          ) : null}

          <div className="lf-new-project-wizard__folder">
            <Input
              label={t('newProjectWizard.parentDirectory')}
              value={parentDirectory}
              onChange={setParentDirectory}
              isReadOnly
            />
            <Button onPress={() => { void handlePickFolder(); }}>
              {t('newProjectWizard.chooseFolder')}
            </Button>
          </div>
          <Input
            label={t('newProjectWizard.projectName')}
            value={projectName}
            onChange={setProjectName}
          />

          <Input label={t('newProjectWizard.titleField')} value={title} onChange={setTitle} />
          <Input label={t('newProjectWizard.composer')} value={composer} onChange={setComposer} />
          {selectedTemplateId === 'solo' ? (
            <Input
              label={t('newProjectWizard.instrument')}
              value={instrument}
              onChange={setInstrument}
            />
          ) : null}

          {error ? <p className="lf-new-project-wizard__error">{error}</p> : null}

          <div className="lf-new-project-wizard__actions">
            <Button variant="secondary" onPress={close}>
              {t('newProjectWizard.cancel')}
            </Button>
            <Button
              variant="primary"
              onPress={() => { void handleCreate(); }}
              isDisabled={
                status === 'creating' ||
                !client ||
                !selectedTemplateId ||
                !parentDirectory.trim() ||
                !projectName.trim()
              }
            >
              {status === 'creating' ? t('newProjectWizard.creating') : t('newProjectWizard.create')}
            </Button>
          </div>
        </>
      )}
    </div>
  );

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
      <Modal
        className={['lf-dialog__modal', mode === 'custom' ? 'lf-new-project-wizard__modal--custom' : null]
          .filter(Boolean)
          .join(' ')}
      >
        <AriaDialog className="lf-dialog">
          <div className="lf-dialog__header">
            <Heading slot="title" className="lf-dialog__title">
              {t('newProjectWizard.title')}
            </Heading>
            <DialogCloseButton onPress={() => { close(); }} />
          </div>
          <div className="lf-dialog__body lf-new-project-wizard">
            <Tabs
              aria-label={t('newProjectWizard.mode')}
              selectedKey={mode}
              onSelectionChange={(key) => { setMode(key === 'custom' ? 'custom' : 'template'); }}
              items={[
                { id: 'template', label: t('newProjectWizard.modeTemplate'), content: templateForm },
                { id: 'custom', label: t('newProjectWizard.modeCustom'), content: <AdvancedWizard /> },
              ]}
            />
          </div>
        </AriaDialog>
      </Modal>
    </ModalOverlay>
  );
}
