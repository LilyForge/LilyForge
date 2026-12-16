// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The setting controls that need more than their own value: the theme's previews and the installed
 * themes, the interface language, the installed fonts, the audio devices and MIDI ports, and
 * per-target LilyPond bindings.
 */

import { useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ListBox, ListBoxItem, ToggleButton, ToggleButtonGroup, type Key } from 'react-aria-components';

import { useBridgeClient } from '../bridge/BridgeContext.js';
import { Button, Input, Select, Switch } from '../design-system/primitives/index.js';
import { SUPPORTED_LOCALES, type SupportedLocale } from '../i18n/index.js';
import { usePlaybackStore } from '../playback/playbackStore.js';
import { useSettingsStore } from '../stores/settingsStore.js';
import { useSettingsUiStore } from '../stores/settingsUiStore.js';
import { useThemeStore } from '../stores/themeStore.js';
import { useToolchainManagerStore } from '../stores/toolchainManagerStore.js';
import { ConfirmDialog } from '../editor/sync/ConfirmDialog.js';
import { fontStack } from '../editor/monaco/editorSettings.js';
import { getValueAtPath } from './jsonSchema.js';
import { isInstalledThemeId, setLocale, setTheme } from './appearance.js';
import { installThemeFromFile, removeInstalledTheme } from './installedThemes.js';
import type { ControlProps } from './SettingControls.js';

// ---- Theme ------------------------------------------------------------------------------------

const BUILTIN_THEMES = ['system', 'light', 'dark', 'high-contrast'] as const;

/** A miniature workbench in a theme's own colours: fixed, because it depicts that theme whichever
 * one is on screen. An installed theme starts from its base's miniature and repaints the parts its
 * own colours reach. */
function ThemeThumb({ variant, properties }: { variant: string; properties?: Record<string, string> }) {
  const style: Record<string, string> = {};
  if (properties) {
    for (const [thumb, property] of [
      ['--thumb-app', '--color-surface-app'],
      ['--thumb-rail', '--color-surface-panel'],
      ['--thumb-page', '--color-surface-content'],
      ['--thumb-line', '--color-border'],
      ['--thumb-accent', '--color-accent'],
    ] as const) {
      const colour = properties[property];
      if (colour) style[thumb] = colour;
    }
  }
  return (
    <span
      className={`lf-theme-picker__thumb lf-theme-picker__thumb--${variant}`}
      style={style}
      aria-hidden="true"
    >
      <span className="lf-theme-picker__rail" />
      <span className="lf-theme-picker__page">
        <span />
        <span />
        <span />
      </span>
    </span>
  );
}

function fileName(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}

export function ThemeControl({ entry, value }: ControlProps) {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const status = useThemeStore((store) => store.status);
  const list = useThemeStore((store) => store.list);
  const [removing, setRemoving] = useState<{ id: string; name: string } | null>(null);

  useEffect(() => {
    if (client && status === 'idle') {
      useThemeStore.getState().load(client).catch(() => {
        // The built-in themes are still offered; the installed ones stay unlisted until the next
        // time the dialog opens, and the list says it could not be read.
      });
    }
  }, [client, status]);

  const current = typeof value === 'string' ? value : 'system';
  const missing =
    isInstalledThemeId(current) && status === 'ready' && !list.themes.some((theme) => theme.id === current);
  const families = [...new Map(list.themes.map((theme) => [theme.family, theme])).values()];
  const label = (theme: (typeof BUILTIN_THEMES)[number]) => {
    switch (theme) {
      case 'light':
        return t('theme.light');
      case 'dark':
        return t('theme.dark');
      case 'high-contrast':
        return t('theme.highContrast');
      default:
        return t('theme.system');
    }
  };
  return (
    <div className="lf-theme-settings">
      <ToggleButtonGroup
        aria-label={entry.label(t)}
        selectionMode="single"
        disallowEmptySelection
        selectedKeys={[current]}
        onSelectionChange={(keys: Set<Key>) => {
          const [next] = [...keys];
          if (next !== undefined && String(next) !== current) setTheme(String(next), client);
        }}
        className="lf-theme-picker"
      >
        {BUILTIN_THEMES.map((theme) => (
          <ToggleButton key={theme} id={theme} className="lf-theme-picker__option">
            <ThemeThumb variant={theme} />
            <span className="lf-theme-picker__label">{label(theme)}</span>
          </ToggleButton>
        ))}
        {list.themes.map((theme) => (
          <ToggleButton key={theme.id} id={theme.id} className="lf-theme-picker__option">
            <ThemeThumb variant={theme.base} properties={theme.properties} />
            <span className="lf-theme-picker__label">{theme.name}</span>
          </ToggleButton>
        ))}
      </ToggleButtonGroup>

      {missing ? (
        <p className="lf-theme-settings__warning" role="status">
          {t('themes.missing', { id: current })}
        </p>
      ) : null}

      <div className="lf-theme-settings__installed">
        <h4 className="lf-label-micro">{t('themes.installedHeading')}</h4>
        {status === 'error' ? (
          <p className="lf-theme-settings__warning" role="status">{t('themes.listFailed')}</p>
        ) : families.length === 0 && list.problems.length === 0 ? (
          <p className="lf-theme-settings__empty">{t('themes.none')}</p>
        ) : (
          <ul className="lf-theme-settings__list">
            {families.map((theme) => (
              <li key={theme.family} className="lf-theme-settings__family">
                <span className="lf-theme-settings__name">{theme['family-name']}</span>
                {theme.author ? (
                  <span className="lf-theme-settings__author">{t('themes.by', { author: theme.author })}</span>
                ) : null}
                <Button
                  variant="ghost"
                  size="sm"
                  isDisabled={!client}
                  onPress={() => { setRemoving({ id: theme.family, name: theme['family-name'] }); }}
                >
                  {t('themes.remove')}
                </Button>
              </li>
            ))}
            {list.problems.map((problem) => (
              <li key={problem.file} className="lf-theme-settings__family lf-theme-settings__family--broken">
                <span className="lf-theme-settings__name">{fileName(problem.file)}</span>
                <span className="lf-theme-settings__problem">{problem.message}</span>
                {problem.id ? (
                  <Button
                    variant="ghost"
                    size="sm"
                    isDisabled={!client}
                    onPress={() => {
                      const id = problem.id;
                      if (id) setRemoving({ id, name: fileName(problem.file) });
                    }}
                  >
                    {t('themes.remove')}
                  </Button>
                ) : null}
              </li>
            ))}
          </ul>
        )}
        <div className="lf-theme-settings__actions">
          <Button
            variant="secondary"
            size="sm"
            isDisabled={!client}
            onPress={() => {
              if (client) void installThemeFromFile(client);
            }}
          >
            {t('themes.install')}
          </Button>
          <span className="lf-theme-settings__hint">{t('themes.hint')}</span>
        </div>
      </div>

      <ConfirmDialog
        isOpen={removing !== null}
        title={t('themes.removeTitle', { name: removing?.name ?? '' })}
        message={t('themes.removeMessage')}
        confirmLabel={t('themes.remove')}
        cancelLabel={t('common.cancel')}
        onConfirm={() => {
          const target = removing;
          setRemoving(null);
          if (client && target) void removeInstalledTheme(client, target.id);
        }}
        onCancel={() => { setRemoving(null); }}
      />
    </div>
  );
}

// ---- Language ---------------------------------------------------------------------------------

/** Each language in its own name, so it can be found whatever the current language is. */
const LANGUAGE_NAMES: Record<SupportedLocale, string> = { en: 'English', it: 'Italiano' };

export function LocaleControl({ entry, value }: ControlProps) {
  const { t, i18n } = useTranslation();
  const client = useBridgeClient();
  const current = typeof value === 'string' ? value : i18n.language;
  return (
    <Select
      variant="bare"
      className="lf-setting__select"
      label={entry.label(t)}
      items={SUPPORTED_LOCALES.map((locale) => ({ id: locale, label: LANGUAGE_NAMES[locale] }))}
      value={current}
      onChange={(key) => {
        const locale = SUPPORTED_LOCALES.find((candidate) => candidate === String(key));
        if (locale && locale !== current) setLocale(locale, client);
      }}
    />
  );
}

// ---- Font -------------------------------------------------------------------------------------

/** The design system's monospaced stack, for previews: the same one the editor falls back to. */
function baseMonoStack(): string {
  if (typeof document === 'undefined') return 'monospace';
  const value = getComputedStyle(document.documentElement).getPropertyValue('--font-family-mono').trim();
  return value === '' ? 'monospace' : value;
}

const DEFAULT_KEY = 'lilyforge:default-font';

/**
 * The preview: LilyPond source, not interface text, so it is not translated. A tuplet, a slur, an
 * articulation and the characters a code font is chosen to tell apart — `0` and `O`, `l`, `1` and
 * `|` — and the arrows ligature fonts join.
 */
const PREVIEW_SOURCE: readonly (readonly ['plain' | 'keyword' | 'number' | 'comment', string])[] = [
  ['plain', '\n'],
  ['keyword', '\\relative'],
  ['plain', " c' {\n  "],
  ['keyword', '\\time'],
  ['plain', ' '],
  ['number', '3/4'],
  ['plain', ' e4( d8 c) b4 |\n  '],
  ['keyword', '\\tuplet'],
  ['plain', ' '],
  ['number', '3/2'],
  ['plain', ' { a8-> b c }\n  '],
  ['comment', '% 0O il1| -> => <= !='],
  ['plain', '\n}'],
];

export function FontControl({ entry, value, onCommit, onReset }: ControlProps) {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const fonts = useSettingsStore((store) => store.fonts);
  const fontsStatus = useSettingsStore((store) => store.fontsStatus);
  const loadFonts = useSettingsStore((store) => store.loadFonts);
  const settingsValue = useSettingsStore((store) => store.settings?.value);
  const [filter, setFilter] = useState('');
  const [showAll, setShowAll] = useState(false);

  useEffect(() => {
    if (client && fontsStatus === 'idle') void loadFonts(client);
  }, [client, fontsStatus, loadFonts]);

  const chosen = typeof value === 'string' && value !== '' ? value : null;
  const size = getValueAtPath(settingsValue, 'editor.font-size');
  const ligatures = getValueAtPath(settingsValue, 'editor.font-ligatures') === true;
  const base = useMemo(() => baseMonoStack(), []);
  const known = fonts?.find((family) => family.name.toLowerCase() === chosen?.toLowerCase());

  const families = useMemo(() => {
    const wanted = filter.trim().toLowerCase();
    return (fonts ?? []).filter(
      (family) => (showAll || family.monospaced || family.name === chosen) && family.name.toLowerCase().includes(wanted),
    );
  }, [fonts, filter, showAll, chosen]);

  const items = [
    ...(wantedDefault(filter, t('settings.font.default')) ? [{ id: DEFAULT_KEY, name: t('settings.font.default'), family: null }] : []),
    ...families.map((family) => ({ id: family.name, name: family.name, family })),
  ];

  return (
    <div className="lf-font-picker">
      <div className="lf-font-picker__list">
        <Input
          variant="bare"
          icon="search"
          label={t('settings.font.filter')}
          placeholder={t('settings.font.filter')}
          value={filter}
          onChange={setFilter}
        />
        <ListBox
          aria-label={entry.label(t)}
          selectionMode="single"
          disallowEmptySelection
          selectedKeys={[chosen ?? DEFAULT_KEY]}
          onSelectionChange={(keys) => {
            if (keys === 'all') return;
            const [next] = [...keys];
            if (next === undefined) return;
            if (next === DEFAULT_KEY) {
              if (chosen !== null) void onReset();
            } else if (String(next) !== chosen) {
              void onCommit(String(next));
            }
          }}
          items={items}
          className="lf-font-picker__options"
          renderEmptyState={() => (
            <div className="lf-font-picker__empty">
              {fontsStatus === 'loading' ? t('settings.font.loading') : t('settings.font.none')}
            </div>
          )}
        >
          {(item) => (
            <ListBoxItem id={item.id} textValue={item.name} className="lf-font-picker__option">
              <span
                className="lf-font-picker__face"
                style={{ fontFamily: item.family ? fontStack(item.name, base) : base }}
              >
                {item.name}
              </span>
              {item.family && !item.family.monospaced ? (
                <span className="lf-font-picker__tag">{t('settings.font.proportional')}</span>
              ) : item.family?.ligatures ? (
                <span className="lf-font-picker__tag">{t('settings.font.ligatures')}</span>
              ) : null}
            </ListBoxItem>
          )}
        </ListBox>
        <div className="lf-font-picker__footer">
          <Switch label={t('settings.font.showAll')} isSelected={showAll} onChange={setShowAll} />
          <Button
            variant="ghost"
            size="sm"
            isDisabled={!client || fontsStatus === 'loading'}
            onPress={() => {
              if (client) void loadFonts(client, true);
            }}
          >
            {t('settings.font.refresh')}
          </Button>
        </div>
      </div>

      <div className="lf-font-picker__side">
        <pre
          className="lf-font-picker__preview"
          aria-label={t('settings.font.preview')}
          style={{
            fontFamily: fontStack(chosen, base),
            fontSize: `${String(typeof size === 'number' ? size : 13)}px`,
            fontVariantLigatures: ligatures ? 'normal' : 'none',
            fontFeatureSettings: ligatures ? "'liga' 1, 'calt' 1" : "'liga' 0, 'calt' 0",
          }}
        >
          <span className="lf-font-picker__comment">% {t('settings.font.previewComment')}</span>
          {PREVIEW_SOURCE.map(([kind, text], index) =>
            kind === 'plain' ? text : (
              <span key={index} className={`lf-font-picker__${kind}`}>
                {text}
              </span>
            ),
          )}
        </pre>
        {chosen && fontsStatus === 'loaded' && !known ? (
          <p className="lf-font-picker__warning" role="status">
            {t('settings.font.notInstalled', { name: chosen })}
          </p>
        ) : known && !known.monospaced ? (
          <p className="lf-font-picker__warning" role="status">
            {t('settings.font.notMonospaced', { name: known.name })}
          </p>
        ) : null}
      </div>
    </div>
  );
}

function wantedDefault(filter: string, label: string): boolean {
  const wanted = filter.trim().toLowerCase();
  return wanted === '' || label.toLowerCase().includes(wanted);
}

// ---- Playback device --------------------------------------------------------------------------

const SYSTEM_DEFAULT_KEY = 'lilyforge:system-default-device';

export function DeviceControl({ entry, value, onCommit, onReset }: ControlProps) {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const outputs = usePlaybackStore((store) => store.outputs);
  const settingsValue = useSettingsStore((store) => store.settings?.value);
  const backend = getValueAtPath(settingsValue, 'playback.backend') === 'midi-port' ? 'midi-port' : 'synthesizer';

  useEffect(() => {
    if (client && !outputs) void usePlaybackStore.getState().loadOutputs(client);
  }, [client, outputs]);

  const listing = backend === 'midi-port' ? outputs?.ports : outputs?.audio;
  const devices = listing?.status === 'listed' ? listing.devices : [];
  const current = typeof value === 'string' && value !== '' ? value : null;
  const items = [
    { id: SYSTEM_DEFAULT_KEY, label: t('settings.device.systemDefault') },
    ...devices.map((device) => ({ id: device.id, label: device.name })),
    ...(current && !devices.some((device) => device.id === current)
      ? [{ id: current, label: t('settings.device.absent', { id: current }) }]
      : []),
  ];
  return (
    <Select
      variant="bare"
      className="lf-setting__select"
      label={entry.label(t)}
      items={items}
      value={current ?? SYSTEM_DEFAULT_KEY}
      onChange={(key) => {
        const next = String(key);
        if (next === SYSTEM_DEFAULT_KEY) {
          if (current !== null) void onReset();
        } else if (next !== current) {
          void onCommit(next);
        }
      }}
    />
  );
}

// ---- Per-target LilyPond bindings -------------------------------------------------------------

export function TargetsControl({ value }: ControlProps) {
  const { t } = useTranslation();
  const bindings = Object.entries((value ?? {}) as Record<string, unknown>).filter(
    (binding): binding is [string, string] => typeof binding[1] === 'string',
  );
  return (
    <div className="lf-targets">
      {bindings.length > 0 ? (
        <table className="lf-targets__table">
          <thead>
            <tr>
              <th scope="col">{t('settings.targets.target')}</th>
              <th scope="col">{t('settings.targets.binary')}</th>
            </tr>
          </thead>
          <tbody>
            {bindings.map(([target, binary]) => (
              <tr key={target}>
                <td>{target}</td>
                <td className="lf-targets__binary">{binary}</td>
              </tr>
            ))}
          </tbody>
        </table>
      ) : (
        <p className="lf-targets__empty">{t('settings.targets.none')}</p>
      )}
      <div>
        <Button
          variant="secondary"
          size="sm"
          onPress={() => {
            // Bindings are made where the installations are listed and checked; the Settings dialog
            // hands over rather than growing a second, lesser editor for them.
            useSettingsUiStore.getState().close();
            useToolchainManagerStore.getState().open({ scope: 'target' });
          }}
        >
          {t('settings.targets.manage')}
        </Button>
      </div>
    </div>
  );
}
