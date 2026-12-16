// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * How each setting is *presented*: its category and section, its label and help, and the control
 * that edits it.
 *
 * # Why this is not derived from the schema
 *
 * The form used to be generated from `settings/schema` alone, and that is why it read badly: a
 * label was the Rust field's documentation comment — English whatever the interface language,
 * sometimes several paragraphs, naming `None` and intra-doc links — and a control was whatever the
 * JSON type suggested, so a colour theme was a drop-down and per-target bindings were raw JSON.
 * What a setting *means* and *when it applies* still comes from the backend (the schema, the
 * `applies` classification, validation); what a person reads and clicks is decided here.
 *
 * # Why it cannot silently fall behind
 *
 * `registry.test.ts` reads `APPLIES_WHEN` from `crates/lilybridge/src/config.rs` — which a Rust test
 * already holds to every key of the schema — and fails when a setting has no entry here, or an
 * entry names a setting that no longer exists. Until someone writes the entry, a new setting still
 * appears, in **Other**, with a control inferred from its schema (`SettingsDialog.tsx`).
 *
 * Labels are functions of `t` with literal keys, so `i18next-cli` extracts every one.
 */

import type { TFunction } from 'i18next';

import type { IconName } from '../design-system/icons.js';

type Text = (t: TFunction) => string;

export interface SettingOption {
  value: string | number;
  label: Text;
}

export type SettingControl =
  | { kind: 'switch'; on?: string; off?: string }
  | { kind: 'select'; options: readonly SettingOption[] }
  | { kind: 'segmented'; options: readonly SettingOption[] }
  | { kind: 'stepper'; min: number; max: number; step: number; unit?: Text }
  | { kind: 'slider'; min: number; max: number; step: number; unit: 'percent' | 'decibels' }
  | { kind: 'path'; pick: 'file' | 'folder'; extensions?: readonly string[] }
  | { kind: 'text'; placeholder?: Text }
  | { kind: 'theme' }
  | { kind: 'locale' }
  | { kind: 'font' }
  | { kind: 'device' }
  | { kind: 'targets' };

export type CategoryId =
  | 'appearance'
  | 'editor'
  | 'build'
  | 'lilypond'
  | 'playback'
  | 'documentation'
  | 'updates'
  | 'keybindings'
  | 'advanced'
  | 'other';

export interface SettingEntry {
  /** The dotted key `settings/set` writes. */
  key: string;
  category: CategoryId;
  section: Text;
  label: Text;
  help?: Text;
  control: SettingControl;
  /** The control spans the row below its label, rather than sitting beside it. */
  wide?: boolean;
}

export interface SettingCategory {
  id: CategoryId;
  icon: IconName;
  label: Text;
  description: Text;
}

export const CATEGORIES: readonly SettingCategory[] = [
  {
    id: 'appearance',
    icon: 'appearance',
    label: (t) => t('settings.categories.appearance.label'),
    description: (t) => t('settings.categories.appearance.description'),
  },
  {
    id: 'editor',
    icon: 'file-code',
    label: (t) => t('settings.categories.editor.label'),
    description: (t) => t('settings.categories.editor.description'),
  },
  {
    id: 'build',
    icon: 'hammer',
    label: (t) => t('settings.categories.build.label'),
    description: (t) => t('settings.categories.build.description'),
  },
  {
    id: 'lilypond',
    icon: 'score',
    label: (t) => t('settings.categories.lilypond.label'),
    description: (t) => t('settings.categories.lilypond.description'),
  },
  {
    id: 'playback',
    icon: 'sound',
    label: (t) => t('settings.categories.playback.label'),
    description: (t) => t('settings.categories.playback.description'),
  },
  {
    id: 'documentation',
    icon: 'book-open',
    label: (t) => t('settings.categories.documentation.label'),
    description: (t) => t('settings.categories.documentation.description'),
  },
  {
    id: 'updates',
    icon: 'download',
    label: (t) => t('settings.categories.updates.label'),
    description: (t) => t('settings.categories.updates.description'),
  },
  {
    id: 'keybindings',
    icon: 'keyboard',
    label: (t) => t('settings.categories.keybindings.label'),
    description: (t) => t('settings.categories.keybindings.description'),
  },
  {
    id: 'advanced',
    icon: 'advanced',
    label: (t) => t('settings.categories.advanced.label'),
    description: (t) => t('settings.categories.advanced.description'),
  },
  {
    id: 'other',
    icon: 'more-actions',
    label: (t) => t('settings.categories.other.label'),
    description: (t) => t('settings.categories.other.description'),
  },
];

export const SETTINGS: readonly SettingEntry[] = [
  // ---- Appearance ------------------------------------------------------------------------------
  {
    key: 'appearance.theme',
    category: 'appearance',
    section: (t) => t('settings.sections.theme'),
    label: (t) => t('settings.fields.theme.label'),
    help: (t) => t('settings.fields.theme.help'),
    control: { kind: 'theme' },
    wide: true,
  },
  {
    key: 'appearance.locale',
    category: 'appearance',
    section: (t) => t('settings.sections.language'),
    label: (t) => t('settings.fields.locale.label'),
    help: (t) => t('settings.fields.locale.help'),
    control: { kind: 'locale' },
  },

  // ---- Editor ----------------------------------------------------------------------------------
  {
    key: 'editor.font-family',
    category: 'editor',
    section: (t) => t('settings.sections.font'),
    label: (t) => t('settings.fields.fontFamily.label'),
    help: (t) => t('settings.fields.fontFamily.help'),
    control: { kind: 'font' },
    wide: true,
  },
  {
    key: 'editor.font-size',
    category: 'editor',
    section: (t) => t('settings.sections.font'),
    label: (t) => t('settings.fields.fontSize.label'),
    help: (t) => t('settings.fields.fontSize.help'),
    control: { kind: 'stepper', min: 6, max: 72, step: 1, unit: (t) => t('settings.units.points') },
  },
  {
    key: 'editor.font-ligatures',
    category: 'editor',
    section: (t) => t('settings.sections.font'),
    label: (t) => t('settings.fields.fontLigatures.label'),
    help: (t) => t('settings.fields.fontLigatures.help'),
    control: { kind: 'switch' },
  },
  {
    key: 'editor.tab-size',
    category: 'editor',
    section: (t) => t('settings.sections.text'),
    label: (t) => t('settings.fields.tabSize.label'),
    help: (t) => t('settings.fields.tabSize.help'),
    control: {
      kind: 'segmented',
      options: [
        { value: 2, label: () => '2' },
        { value: 4, label: () => '4' },
        { value: 8, label: () => '8' },
      ],
    },
  },
  {
    key: 'editor.word-wrap',
    category: 'editor',
    section: (t) => t('settings.sections.text'),
    label: (t) => t('settings.fields.wordWrap.label'),
    help: (t) => t('settings.fields.wordWrap.help'),
    control: { kind: 'switch', on: 'on', off: 'off' },
  },
  {
    key: 'editor.minimap',
    category: 'editor',
    section: (t) => t('settings.sections.display'),
    label: (t) => t('settings.fields.minimap.label'),
    help: (t) => t('settings.fields.minimap.help'),
    control: { kind: 'switch' },
  },
  {
    key: 'editor.render-whitespace',
    category: 'editor',
    section: (t) => t('settings.sections.display'),
    label: (t) => t('settings.fields.renderWhitespace.label'),
    help: (t) => t('settings.fields.renderWhitespace.help'),
    control: { kind: 'switch' },
  },
  {
    key: 'editor.inlay-hints',
    category: 'editor',
    section: (t) => t('settings.sections.display'),
    label: (t) => t('settings.fields.inlayHints.label'),
    help: (t) => t('settings.fields.inlayHints.help'),
    control: {
      kind: 'segmented',
      options: [
        { value: 'on', label: (t) => t('settings.options.inlayHints.on') },
        { value: 'off', label: (t) => t('settings.options.inlayHints.off') },
        { value: 'while-pressed', label: (t) => t('settings.options.inlayHints.whilePressed') },
      ],
    },
  },

  // ---- Build -----------------------------------------------------------------------------------
  {
    key: 'build.auto-build-on-save',
    category: 'build',
    section: (t) => t('settings.sections.building'),
    label: (t) => t('settings.fields.autoBuild.label'),
    help: (t) => t('settings.fields.autoBuild.help'),
    control: { kind: 'switch' },
  },
  {
    key: 'build.profile',
    category: 'build',
    section: (t) => t('settings.sections.building'),
    label: (t) => t('settings.fields.profile.label'),
    help: (t) => t('settings.fields.profile.help'),
    control: { kind: 'text', placeholder: (t) => t('settings.fields.profile.placeholder') },
  },

  // ---- LilyPond --------------------------------------------------------------------------------
  {
    key: 'toolchain.binary',
    category: 'lilypond',
    section: (t) => t('settings.sections.executable'),
    label: (t) => t('settings.fields.binary.label'),
    help: (t) => t('settings.fields.binary.help'),
    control: { kind: 'path', pick: 'file' },
  },
  {
    key: 'toolchain.targets',
    category: 'lilypond',
    section: (t) => t('settings.sections.perTarget'),
    label: (t) => t('settings.fields.targets.label'),
    help: (t) => t('settings.fields.targets.help'),
    control: { kind: 'targets' },
    wide: true,
  },

  // ---- Playback --------------------------------------------------------------------------------
  {
    key: 'playback.backend',
    category: 'playback',
    section: (t) => t('settings.sections.output'),
    label: (t) => t('settings.fields.backend.label'),
    help: (t) => t('settings.fields.backend.help'),
    control: {
      kind: 'segmented',
      options: [
        { value: 'synthesizer', label: (t) => t('settings.options.backend.synthesizer') },
        { value: 'midi-port', label: (t) => t('settings.options.backend.midiPort') },
      ],
    },
  },
  {
    key: 'playback.device',
    category: 'playback',
    section: (t) => t('settings.sections.output'),
    label: (t) => t('settings.fields.device.label'),
    help: (t) => t('settings.fields.device.help'),
    control: { kind: 'device' },
  },
  {
    key: 'playback.soundfont',
    category: 'playback',
    section: (t) => t('settings.sections.output'),
    label: (t) => t('settings.fields.soundfont.label'),
    help: (t) => t('settings.fields.soundfont.help'),
    control: { kind: 'path', pick: 'file', extensions: ['sf2'] },
  },
  {
    key: 'playback.speed',
    category: 'playback',
    section: (t) => t('settings.sections.session'),
    label: (t) => t('settings.fields.speed.label'),
    help: (t) => t('settings.fields.speed.help'),
    control: { kind: 'slider', min: 25, max: 200, step: 5, unit: 'percent' },
  },
  {
    key: 'playback.volume',
    category: 'playback',
    section: (t) => t('settings.sections.session'),
    label: (t) => t('settings.fields.volume.label'),
    help: (t) => t('settings.fields.volume.help'),
    control: { kind: 'slider', min: -30, max: 12, step: 1, unit: 'decibels' },
  },

  // ---- Documentation ---------------------------------------------------------------------------
  {
    key: 'documentation.root',
    category: 'documentation',
    section: (t) => t('settings.sections.manuals'),
    label: (t) => t('settings.fields.docsRoot.label'),
    help: (t) => t('settings.fields.docsRoot.help'),
    control: { kind: 'path', pick: 'folder' },
  },

  // ---- Updates ---------------------------------------------------------------------------------
  {
    key: 'updates.check-on-startup',
    category: 'updates',
    section: (t) => t('settings.sections.updateChecking'),
    label: (t) => t('settings.fields.checkOnStartup.label'),
    help: (t) => t('settings.fields.checkOnStartup.help'),
    control: { kind: 'switch' },
  },
  {
    key: 'updates.channel',
    category: 'updates',
    section: (t) => t('settings.sections.updateChecking'),
    label: (t) => t('settings.fields.channel.label'),
    help: (t) => t('settings.fields.channel.help'),
    control: {
      kind: 'segmented',
      options: [
        { value: 'stable', label: (t) => t('settings.options.updateChannel.stable') },
        { value: 'beta', label: (t) => t('settings.options.updateChannel.beta') },
      ],
    },
  },

  // ---- Advanced --------------------------------------------------------------------------------
  {
    key: 'log.level',
    category: 'advanced',
    section: (t) => t('settings.sections.logging'),
    label: (t) => t('settings.fields.logLevel.label'),
    control: {
      kind: 'select',
      options: [
        { value: 'off', label: (t) => t('settings.options.logLevel.off') },
        { value: 'error', label: (t) => t('settings.options.logLevel.error') },
        { value: 'warn', label: (t) => t('settings.options.logLevel.warn') },
        { value: 'info', label: (t) => t('settings.options.logLevel.info') },
        { value: 'debug', label: (t) => t('settings.options.logLevel.debug') },
        { value: 'trace', label: (t) => t('settings.options.logLevel.trace') },
      ],
    },
  },
  {
    key: 'log.format',
    category: 'advanced',
    section: (t) => t('settings.sections.logging'),
    label: (t) => t('settings.fields.logFormat.label'),
    control: {
      kind: 'segmented',
      options: [
        { value: 'compact', label: (t) => t('settings.options.logFormat.compact') },
        { value: 'pretty', label: (t) => t('settings.options.logFormat.pretty') },
        { value: 'json', label: () => 'JSON' },
      ],
    },
  },
  {
    key: 'log.file',
    category: 'advanced',
    section: (t) => t('settings.sections.logging'),
    label: (t) => t('settings.fields.logFile.label'),
    help: (t) => t('settings.fields.logFile.help'),
    control: { kind: 'path', pick: 'file' },
  },
  {
    key: 'watcher.debounce_ms',
    category: 'advanced',
    section: (t) => t('settings.sections.fileSystem'),
    label: (t) => t('settings.fields.debounce.label'),
    help: (t) => t('settings.fields.debounce.help'),
    control: { kind: 'stepper', min: 1, max: 60000, step: 1, unit: (t) => t('settings.units.milliseconds') },
  },
  {
    key: 'watcher.queue_capacity',
    category: 'advanced',
    section: (t) => t('settings.sections.fileSystem'),
    label: (t) => t('settings.fields.queueCapacity.label'),
    help: (t) => t('settings.fields.queueCapacity.help'),
    control: { kind: 'stepper', min: 1, max: 100000, step: 1 },
  },
  {
    key: 'position_encoding',
    category: 'advanced',
    section: (t) => t('settings.sections.languageServer'),
    label: (t) => t('settings.fields.positionEncoding.label'),
    help: (t) => t('settings.fields.positionEncoding.help'),
    control: {
      kind: 'segmented',
      options: [
        { value: 'utf-8', label: () => 'UTF-8' },
        { value: 'utf-16', label: () => 'UTF-16' },
        { value: 'utf-32', label: () => 'UTF-32' },
      ],
    },
  },
];

/** The entry for `key`, if it has one. */
export function entryFor(key: string): SettingEntry | undefined {
  return SETTINGS.find((entry) => entry.key === key);
}
