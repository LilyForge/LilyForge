// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The `[[entry]]` tables: path, display name, output role, and which one is the default.
 *
 * # The default is a radio, not a checkbox per row
 *
 * `Manifest`'s own model has exactly one default entry point, and a row of checkboxes would let a
 * user express two — a state the manifest cannot hold and the writer would silently resolve. Making
 * it a single choice is the honest control for a single-valued field.
 *
 * # Role is a version-2 key
 *
 * Setting one raises the manifest's declared version, which the dialog states
 * before the save rather than after it. Leaving every role absent keeps the file loadable by older
 * builds, which is why the empty option is first and is the default.
 */

import { useTranslation } from 'react-i18next';

import { Button, Input, Select } from '../design-system/primitives/index.js';
import type { ManifestEntry } from '../stores/manifestStore.js';

/** The roles `lilyproject::manifest::TargetRole` models by name. `Other(String)` exists in the
 * domain type, so an unrecognised role read from a file is preserved and shown as itself rather
 * than dropped — which is why the current value is added to the options when it is not one of
 * these. */
const KNOWN_ROLES = ['score', 'part', 'study-score'] as const;

export interface EntryPointsSectionProps {
  entries: readonly ManifestEntry[];
  onChange: (entries: ManifestEntry[]) => void;
}

export function EntryPointsSection({
  entries,
  onChange,
}: EntryPointsSectionProps): React.JSX.Element {
  const { t } = useTranslation();

  function update(index: number, change: Partial<ManifestEntry>): void {
    onChange(entries.map((entry, at) => (at === index ? { ...entry, ...change } : entry)));
  }

  function setDefault(index: number): void {
    onChange(entries.map((entry, at) => ({ ...entry, default: at === index })));
  }

  return (
    <section className="lf-manifest__section">
      <h3 className="lf-label-micro">{t('manifest.sectionEntries')}</h3>
      <p className="lf-manifest__hint">{t('manifest.entriesDescription')}</p>
      <p className="lf-manifest__hint">{t('manifest.entryRoleDescription')}</p>
      {entries.map((entry, index) => {
        const role = entry.role ?? '';
        const roleOptions = [
          { id: '', label: t('manifest.roleUnset') },
          ...KNOWN_ROLES.map((value) => ({ id: value, label: t(ROLE_LABEL[value]) })),
          // An unrecognised role the file already carried stays selectable, so opening this dialog
          // and saving cannot quietly drop it.
          ...(role !== '' && !(KNOWN_ROLES as readonly string[]).includes(role)
            ? [{ id: role, label: role }]
            : []),
        ];
        return (
          <div key={`${entry.path}:${String(index)}`} className="lf-manifest__entry">
            <Input
              label={t('manifest.entryPath')}
              value={entry.path}
              onChange={(path) => { update(index, { path }); }}
            />
            <Input
              label={t('manifest.entryName')}
              value={entry.name ?? ''}
              onChange={(name) => { update(index, { name: name === '' ? null : name }); }}
            />
            <Select
              label={t('manifest.entryRole')}
              items={roleOptions}
              value={role}
              onChange={(key) => {
                update(index, { role: String(key) === '' ? null : String(key) });
              }}
            />
            <Button
              variant={entry.default ? 'primary' : 'secondary'}
              size="sm"
              isDisabled={entry.default}
              onPress={() => { setDefault(index); }}
            >
              {entry.default ? t('manifest.isDefaultEntry') : t('manifest.makeDefaultEntry')}
            </Button>
            <Button
              variant="ghost"
              size="sm"
              onPress={() => { onChange(entries.filter((_, at) => at !== index)); }}
            >
              {t('manifest.removeItem')}
            </Button>
          </div>
        );
      })}
      <Button
        variant="secondary"
        size="sm"
        onPress={() => { onChange([...entries, { path: '', name: null, role: null, default: false }]); }}
      >
        {t('manifest.addEntry')}
      </Button>
    </section>
  );
}

const ROLE_LABEL: Record<(typeof KNOWN_ROLES)[number], string> = {
  score: 'manifest.roleScore',
  part: 'manifest.rolePart',
  'study-score': 'manifest.roleStudyScore',
};
