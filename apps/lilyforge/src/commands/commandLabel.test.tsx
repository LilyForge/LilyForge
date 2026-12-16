// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Command titles are filed under ids the extractor cannot see, so this holds the two sets equal:
 * every registered command has an English title that is its registered label and an Italian one,
 * and no title is left over for a command that no longer exists.
 */

import { renderHook } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import en from '../i18n/locales/en/translation.json';
import it_ from '../i18n/locales/it/translation.json';
import i18next from '../i18n/index.js';
import { useRegisterWorkbenchCommands } from '../shell/workbench/registerWorkbenchCommands.js';
import { commandLabel, commandTitleKey } from './commandLabel.js';
import { getCommands } from './registry/index.js';
import { useRegisterDefaultCommands } from './registerDefaultCommands.js';
import { useRegisterDiagnosticsCommands } from './registerDiagnosticsCommands.js';
import { useRegisterEditorCommands } from './registerEditorCommands.js';
import { useRegisterFileCommands } from './registerFileCommands.js';
import { useRegisterNavigationCommands } from './registerNavigationCommands.js';
import { useRegisterPlaybackCommands } from './registerPlaybackCommands.js';
import { useRegisterProjectCommands } from './registerProjectCommands.js';
import { useRegisterSnippetCommands } from './registerSnippetCommands.js';
import { useRegisterThemeCommands } from './registerThemeCommands.js';
import { useRegisterToolchainCommands } from './registerToolchainCommands.js';
import { useRegisterTransformCommands } from './registerTransformCommands.js';
import { useRegisterUpdateCommands } from './registerUpdateCommands.js';

function useRegisterEverything(): void {
  useRegisterDefaultCommands();
  useRegisterDiagnosticsCommands();
  useRegisterEditorCommands();
  useRegisterFileCommands();
  useRegisterNavigationCommands();
  useRegisterPlaybackCommands(undefined);
  useRegisterProjectCommands();
  useRegisterSnippetCommands();
  useRegisterThemeCommands();
  useRegisterToolchainCommands();
  useRegisterTransformCommands();
  useRegisterUpdateCommands();
  useRegisterWorkbenchCommands();
}

const englishTitles: Record<string, string> = en.commandTitles;
const italianTitles: Record<string, string> = it_.commandTitles;
const slug = (id: string): string => commandTitleKey(id).replace('commandTitles.', '');

describe('command titles', () => {
  it('covers exactly the registered commands, in both languages', () => {
    const view = renderHook(useRegisterEverything);
    const commands = getCommands();
    const expected = commands.map((command) => slug(command.id)).sort();

    expect(Object.keys(englishTitles).sort()).toEqual(expected);
    expect(Object.keys(italianTitles).sort()).toEqual(expected);
    for (const command of commands) {
      expect(englishTitles[slug(command.id)]).toBe(command.label);
    }
    view.unmount();
  });

  it('reads the title in the interface language, and the label where there is none', async () => {
    await i18next.changeLanguage('it');
    try {
      const t = i18next.t.bind(i18next);
      expect(commandLabel(t, { id: 'build.start', label: 'Build: Start' })).toBe(
        'Compilazione: Avvia',
      );
      expect(commandLabel(t, { id: 'no.such', label: 'Untranslated' })).toBe('Untranslated');
    } finally {
      await i18next.changeLanguage('en');
    }
  });
});
