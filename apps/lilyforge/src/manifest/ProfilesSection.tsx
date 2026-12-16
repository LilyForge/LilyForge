// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The `[build.profiles.<name>]` tables: name, output formats, backend, and the typed `-d` options.
 *
 * # `-d` options stay untyped here, on purpose
 *
 * `ProfileSpecDto.options` is untyped JSON because the set of `-d` options is whatever the
 * *installed* LilyPond accepts; `lilyproject` deliberately does not validate them and
 * `lilybuild::BuildProfile::from_spec` does, against a real toolchain. So this editor offers the
 * three TOML scalar shapes an option can be — a flag, a number, a string — and lets the build be
 * the thing that says an option is unknown. Inventing a frontend list of valid `-d` names would be
 * the same mistake as a frontend list of grob properties.
 */

import { useTranslation } from 'react-i18next';

import { Button, Input, Select } from '../design-system/primitives/index.js';
import type { ProfileSpec } from '../stores/manifestStore.js';
import { coerce, optionKind, parseAs, type OptionKind } from './manifestFields.js';
import { StringListField } from './StringListField.js';

export interface ProfilesSectionProps {
  profiles: readonly ProfileSpec[];
  onChange: (profiles: ProfileSpec[]) => void;
}

export function ProfilesSection({ profiles, onChange }: ProfilesSectionProps): React.JSX.Element {
  const { t } = useTranslation();

  function update(index: number, change: Partial<ProfileSpec>): void {
    onChange(profiles.map((profile, at) => (at === index ? { ...profile, ...change } : profile)));
  }

  return (
    <section className="lf-manifest__section">
      <h3 className="lf-label-micro">{t('manifest.sectionProfiles')}</h3>
      <p className="lf-manifest__hint">{t('manifest.profilesDescription')}</p>
      {profiles.map((profile, index) => {
        const options = profile.options ?? {};
        return (
          <div key={`${profile.name}:${String(index)}`} className="lf-manifest__profile">
            <Input
              label={t('manifest.profileName')}
              value={profile.name}
              onChange={(name) => { update(index, { name }); }}
            />
            <Input
              label={t('manifest.profileBackend')}
              description={t('manifest.profileBackendDescription')}
              value={profile.backend ?? ''}
              onChange={(backend) => {
                update(index, { backend: backend === '' ? null : backend });
              }}
            />
            <StringListField
              label={t('manifest.profileFormats')}
              description={t('manifest.profileFormatsDescription')}
              values={profile.formats ?? []}
              onChange={(formats) => { update(index, { formats }); }}
            />

            <div className="lf-manifest__options" role="group" aria-label={t('manifest.profileOptions')}>
              <span className="lf-label-micro">{t('manifest.profileOptions')}</span>
              <p className="lf-manifest__hint">{t('manifest.profileOptionsDescription')}</p>
              {Object.entries(options).map(([key, value]) => {
                const kind = optionKind(value);
                return (
                  <div key={key} className="lf-manifest__option">
                    <Input
                      label={t('manifest.optionName')}
                      value={key}
                      onChange={(next) => {
                        const { [key]: held, ...rest } = options;
                        update(index, { options: { ...rest, [next]: held } });
                      }}
                    />
                    {kind === 'other' ? (
                      // A value shape this editor does not model. Shown as it is, and left alone:
                      // rewriting it into a string would be exactly the loss the design forbids.
                      <p className="lf-manifest__hint">{t('manifest.optionUnsupported')}</p>
                    ) : (
                      <>
                        <Select
                          label={t('manifest.optionKind')}
                          items={[
                            { id: 'flag', label: t('manifest.optionFlag') },
                            { id: 'number', label: t('manifest.optionNumber') },
                            { id: 'text', label: t('manifest.optionText') },
                          ]}
                          value={kind}
                          onChange={(next) => {
                            update(index, {
                              options: { ...options, [key]: coerce(value, String(next) as OptionKind) },
                            });
                          }}
                        />
                        <Input
                          label={t('manifest.optionValue')}
                          value={String(value)}
                          onChange={(next) => {
                            update(index, {
                              options: { ...options, [key]: parseAs(next, kind) },
                            });
                          }}
                        />
                      </>
                    )}
                    <Button
                      variant="ghost"
                      size="sm"
                      onPress={() => {
                        const { [key]: _removed, ...rest } = options;
                        update(index, { options: rest });
                      }}
                    >
                      {t('manifest.removeItem')}
                    </Button>
                  </div>
                );
              })}
              <Button
                variant="secondary"
                size="sm"
                onPress={() => { update(index, { options: { ...options, '': true } }); }}
              >
                {t('manifest.addOption')}
              </Button>
            </div>

            <Button
              variant="ghost"
              size="sm"
              onPress={() => { onChange(profiles.filter((_, at) => at !== index)); }}
            >
              {t('manifest.removeProfile')}
            </Button>
          </div>
        );
      })}
      <Button
        variant="secondary"
        size="sm"
        onPress={() => { onChange([...profiles, { name: '', formats: [], backend: null, options: {} }]); }}
      >
        {t('manifest.addProfile')}
      </Button>
    </section>
  );
}
