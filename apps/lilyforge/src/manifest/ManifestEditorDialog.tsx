// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The structured `lilyforge.toml` editor.
 *
 * # What this is for
 *
 * Everything `lilyproject` already models — project metadata, entry points and their output roles,
 * the LilyPond requirement, include paths, build profiles with their formats and typed `-d`
 * options, exclusions — was reachable only by hand-editing TOML. That is fine for someone who
 * knows the schema and unhelpful for everyone else, and it is the reason a project's default entry
 * point could go unset for a whole session without anything saying so.
 *
 * # It never regenerates the file
 *
 * The form edits the `ManifestDto` that was **read**, key by key, and sends the whole thing back;
 * `manifest/write` merges it through `toml_edit` over the file as it stands. Comments, key order
 * and forward-compatible keys survive because nothing here builds a manifest from scratch. the
 * "must never regenerate the whole manifest from a reduced DTO and erase hand-written content" is
 * enforced by that one arrangement, and `manifestStore.ts`'s own doc records the obligation it puts
 * on this component.
 *
 * # Raw editing is the ordinary editor
 *
 * "Edit as TOML" opens `lilyforge.toml` as a file, so the watcher, the external-change conflict
 * dialog and Monaco's undo stack are the ones that already exist. The structured view's own
 * conflict check is the same rule from the other side: a write whose `base-text` no longer matches
 * disk is refused, and the answer is to re-read.
 *
 * # Origin, validation and compatibility, before save
 *
 * A synthetic manifest says it is not a file yet. A file declaring a newer format version says its
 * unknown keys are being preserved rather than understood. A change that needs a newer format
 * version says which. Parse diagnostics are listed. And the LilyPond requirement is checked against
 * the toolchain actually resolved, so `>=2.26` beside a 2.24 installation reads as a mismatch here
 * rather than as a failed build later.
 */

import { useEffect, useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import { Dialog as AriaDialog, Heading, Modal, ModalOverlay } from 'react-aria-components';

import { useBridgeClient } from '../bridge/BridgeContext.js';
import { Button, Checkbox, Input, Select } from '../design-system/primitives/index.js';
import { StatusChip } from '../design-system/composites/index.js';
import { DialogCloseButton } from '../design-system/primitives/Dialog.js';
import '../design-system/primitives/Dialog.css';
import { getCurrentLspClient } from '../editor/lsp/currentLspClient.js';
import { openFile } from '../editor/sync/fileSync.js';
import { useTabsStore } from '../editor/tabs/tabsStore.js';
import { log } from '../log.js';
import { useProjectStore } from '../stores/projectStore.js';
import { useToolchainStore } from '../stores/toolchainStore.js';
import { isDirty, useManifestStore, type ProfileSpec } from '../stores/manifestStore.js';
import { satisfies } from './manifestFields.js';
import { EntryPointsSection } from './EntryPointsSection.js';
import { ProfilesSection } from './ProfilesSection.js';
import { StringListField } from './StringListField.js';
import './ManifestEditorDialog.css';

export function ManifestEditorDialog(): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const isOpen = useManifestStore((store) => store.isOpen);
  const status = useManifestStore((store) => store.status);
  const loaded = useManifestStore((store) => store.loaded);
  const draft = useManifestStore((store) => store.draft);
  const conflict = useManifestStore((store) => store.conflict);
  const error = useManifestStore((store) => store.error);
  const close = useManifestStore((store) => store.close);
  const edit = useManifestStore((store) => store.edit);
  const discard = useManifestStore((store) => store.discard);
  const save = useManifestStore((store) => store.save);
  const load = useManifestStore((store) => store.load);
  const root = useProjectStore((store) => store.project?.root);
  const toolchain = useToolchainStore((store) => store.toolchain);

  useEffect(() => {
    if (isOpen && client && status === 'idle') {
      void load(client);
    }
  }, [isOpen, client, status, load]);

  const dirty = useManifestStore(isDirty);

  const profileOptions = useMemo(
    () => [
      { id: '', label: t('manifest.noDefaultProfile') },
      ...(draft?.profiles ?? []).map((profile) => ({ id: profile.name, label: profile.name })),
    ],
    [draft?.profiles, t],
  );

  return (
    <ModalOverlay
      isOpen={isOpen}
      onOpenChange={(open) => { if (!open) { close(); } }}
      isDismissable
      className="lf-dialog__overlay"
    >
      <Modal className="lf-dialog__modal lf-manifest__modal">
        <AriaDialog aria-label={t('manifest.title')} className="lf-dialog">
          <div className="lf-dialog__header">
            <Heading slot="title" className="lf-dialog__title">
              {t('manifest.title')}
            </Heading>
            {loaded ? <span className="lf-manifest__path">{loaded.path}</span> : null}
            <DialogCloseButton onPress={() => { close(); }} />
          </div>

          {!draft || !loaded ? (
            <p className="lf-manifest__loading">{t('manifest.loading')}</p>
          ) : (
            <div className="lf-manifest__body">
              <ManifestNotices />

              <section className="lf-manifest__section">
                <h3 className="lf-label-micro">{t('manifest.sectionProject')}</h3>
                <Input
                  label={t('manifest.name')}
                  description={t('manifest.nameDescription')}
                  value={draft.name}
                  onChange={(name) => { edit({ name }); }}
                />
                <Input
                  label={t('manifest.projectTitle')}
                  value={draft.title ?? ''}
                  onChange={(title) => { edit({ title: title === '' ? null : title }); }}
                />
                <Input
                  label={t('manifest.composer')}
                  value={draft.composer ?? ''}
                  onChange={(composer) => { edit({ composer: composer === '' ? null : composer }); }}
                />
                <Input
                  label={t('manifest.description')}
                  value={draft.description ?? ''}
                  onChange={(description) => {
                    edit({ description: description === '' ? null : description });
                  }}
                />
                <StringListField
                  label={t('manifest.tags')}
                  description={t('manifest.tagsDescription')}
                  values={draft.tags ?? []}
                  onChange={(tags) => { edit({ tags }); }}
                />
              </section>

              <section className="lf-manifest__section">
                <h3 className="lf-label-micro">{t('manifest.sectionToolchain')}</h3>
                <Input
                  label={t('manifest.lilypondVersion')}
                  description={t('manifest.lilypondVersionDescription')}
                  value={draft['lilypond-version'] ?? ''}
                  onChange={(value) => {
                    edit({ 'lilypond-version': value === '' ? null : value });
                  }}
                />
                {/* Capability compatibility, before save rather than at the next build. */}
                {draft['lilypond-version'] && toolchain ? (
                  <StatusChip
                    tone={satisfies(draft['lilypond-version'], toolchain.version) ? 'verified' : 'warning'}
                    label={
                      satisfies(draft['lilypond-version'], toolchain.version)
                        ? t('manifest.requirementMet', { version: toolchain.version })
                        : t('manifest.requirementUnmet', { version: toolchain.version })
                    }
                    detail={t('manifest.requirementDetail')}
                  />
                ) : null}
                <StringListField
                  label={t('manifest.includePaths')}
                  description={t('manifest.includePathsDescription')}
                  values={draft['include-paths'] ?? []}
                  onChange={(paths) => { edit({ 'include-paths': paths }); }}
                />
              </section>

              <EntryPointsSection
                entries={draft.entries ?? []}
                onChange={(entries) => { edit({ entries }); }}
              />

              <section className="lf-manifest__section">
                <h3 className="lf-label-micro">{t('manifest.sectionBuild')}</h3>
                <Input
                  label={t('manifest.outputDir')}
                  description={t('manifest.outputDirDescription')}
                  value={draft['output-dir']}
                  onChange={(value) => { edit({ 'output-dir': value }); }}
                />
                <Select
                  label={t('manifest.defaultProfile')}
                  items={profileOptions}
                  value={draft['default-profile'] ?? ''}
                  onChange={(key) => {
                    edit({ 'default-profile': String(key) === '' ? null : String(key) });
                  }}
                />
              </section>

              <ProfilesSection
                profiles={draft.profiles ?? []}
                onChange={(profiles: ProfileSpec[]) => { edit({ profiles }); }}
              />

              <section className="lf-manifest__section">
                <h3 className="lf-label-micro">{t('manifest.sectionFiles')}</h3>
                <StringListField
                  label={t('manifest.exclude')}
                  description={t('manifest.excludeDescription')}
                  values={draft.exclude ?? []}
                  onChange={(exclude) => { edit({ exclude }); }}
                />
                <Checkbox
                  isSelected={draft['include-hidden'] ?? false}
                  onChange={(checked) => { edit({ 'include-hidden': checked }); }}
                  label={t('manifest.includeHidden')}
                />
              </section>
            </div>
          )}

          <div className="lf-manifest__actions">
            <Button
              variant="secondary"
              isDisabled={!root || !client}
              onPress={() => {
                // The ordinary editor, deliberately: the "structured and raw edits share one
                // file watcher/conflict/undo model" is satisfied by using the model that exists,
                // not by building a second raw editor inside this dialog.
                const lsp = getCurrentLspClient();
                if (!client || !lsp || !root || !loaded) {
                  return;
                }
                close();
                const tabs = useTabsStore.getState();
                void openFile(root, loaded.path, tabs.activeGroupId, client, lsp).catch(
                  (error_: unknown) => {
                    log.error('manifest', 'could not open lilyforge.toml', error_);
                  },
                );
              }}
            >
              {t('manifest.editAsToml')}
            </Button>
            <span className="lf-manifest__spacer" />
            <Button variant="ghost" isDisabled={!dirty} onPress={discard}>
              {t('manifest.discard')}
            </Button>
            <Button
              variant="primary"
              isDisabled={!dirty || !client || status === 'saving'}
              onPress={() => {
                if (client) {
                  void save(client);
                }
              }}
            >
              {t('manifest.save')}
            </Button>
          </div>

          {conflict ? (
            <p className="lf-manifest__conflict" role="alert">
              {t('manifest.conflict')}
              <Button
                variant="secondary"
                size="sm"
                onPress={() => {
                  if (client) {
                    void load(client);
                  }
                }}
              >
                {t('manifest.reread')}
              </Button>
            </p>
          ) : error ? (
            <p className="lf-manifest__conflict" role="alert">
              {error.message}
            </p>
          ) : null}
        </AriaDialog>
      </Modal>
    </ModalOverlay>
  );
}

/** Origin and validation, stated before a save rather than discovered after one. */
function ManifestNotices(): React.JSX.Element | null {
  const { t } = useTranslation();
  const loaded = useManifestStore((store) => store.loaded);
  if (!loaded) {
    return null;
  }
  const raisesVersion = loaded['required-version'] > loaded.version;
  const notices: React.JSX.Element[] = [];
  if (loaded.synthetic) {
    notices.push(
      <StatusChip key="synthetic" tone="info" label={t('manifest.synthetic')} detail={t('manifest.syntheticDetail')} />,
    );
  }
  if (loaded.degraded) {
    notices.push(
      <StatusChip key="degraded" tone="warning" label={t('manifest.degraded')} detail={t('manifest.degradedDetail')} />,
    );
  }
  if (raisesVersion) {
    notices.push(
      <StatusChip
        key="version"
        tone="info"
        label={t('manifest.raisesVersion', { version: loaded['required-version'] })}
        detail={t('manifest.raisesVersionDetail')}
      />,
    );
  }
  for (const diagnostic of loaded.diagnostics) {
    notices.push(
      <StatusChip
        key={`${diagnostic.code}:${diagnostic.message}`}
        tone={diagnostic.severity === 'error' ? 'error' : 'warning'}
        label={`${diagnostic.code}: ${diagnostic.message}`}
      />,
    );
  }
  return notices.length === 0 ? null : <div className="lf-manifest__notices">{notices}</div>;
}
