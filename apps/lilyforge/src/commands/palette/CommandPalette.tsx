// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The fuzzy-search Command Palette: every registered
 * command, fuzzy-matched against the typed query, keyboard-driven, showing each command's current
 * keybinding. Mounted once in `Shell.tsx`; its own open/close shortcut (Ctrl/Cmd+Shift+P) is
 * intentionally *not* itself a registered `Command` — "every command reachable from the palette
 * has a CLI equivalent" (the non-functional requirement `registerDefaultCommands.test.ts`
 * enforces) describes what the palette *lists*, not the shortcut that opens it, which — like VS
 * Code's own "Show All Commands" binding — has no `lilyforge` subcommand to name.
 */

import { useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import fuzzysort from 'fuzzysort';
import {
  ModalOverlay,
  Modal,
  Dialog as AriaDialog,
  ListBox,
  ListBoxItem,
} from 'react-aria-components';
import { useCommandRegistry, type Command } from '../registry/index.js';
import { useLayoutStore } from '../../stores/layoutStore.js';
import { getCurrentBridgeClient } from '../../bridge/currentClient.js';
import { normalizeKeyEvent, displayKeybinding } from '../keybindings/format.js';
import { effectiveBinding } from '../keybindings/logic.js';
import { commandLabel } from '../commandLabel.js';
import './CommandPalette.css';

const TOGGLE_BINDING = 'mod+shift+p';

export function CommandPalette(): React.JSX.Element {
  const { t } = useTranslation();
  const [isOpen, setIsOpen] = useState(false);
  const [query, setQuery] = useState('');
  // Reset the query when the palette closes. Adjusted during render (React's own recommended
  // pattern for "reset state when a value changes") rather than in an effect: the reset must be
  // visible before the closed palette's DOM is ever shown again, not one render later.
  const [wasOpen, setWasOpen] = useState(isOpen);
  if (isOpen !== wasOpen) {
    setWasOpen(isOpen);
    if (!isOpen) {
      setQuery('');
    }
  }
  const commands = useCommandRegistry();
  const overrides = useLayoutStore((store) => store.state.keybindings);
  const recent = useLayoutStore((store) => store.state.paletteRecent);
  const recordRecentCommand = useLayoutStore((store) => store.recordRecentCommand);

  useEffect(() => {
    function onKeyDown(event: KeyboardEvent): void {
      if (normalizeKeyEvent(event) === TOGGLE_BINDING) {
        event.preventDefault();
        setIsOpen((open) => !open);
      }
    }
    window.addEventListener('keydown', onKeyDown);
    return () => { window.removeEventListener('keydown', onKeyDown); };
  }, []);

  // Searched under both names: the one on screen, and the English one the manual, the CLI and
  // anyone who learnt the command that way use.
  const searchable = useMemo(
    () => commands.map((command) => ({ command, title: commandLabel(t, command), label: command.label })),
    [commands, t],
  );

  const results = useMemo<Command[]>(() => {
    if (query.trim() === '') {
      const recentCommands = recent
        .map((id) => commands.find((command) => command.id === id))
        .filter((command): command is Command => command !== undefined);
      const rest = commands.filter((command) => !recent.includes(command.id));
      return [...recentCommands, ...rest];
    }
    return fuzzysort
      .go(query, searchable, { keys: ['title', 'label'], limit: 50 })
      .map((result) => result.obj.command);
  }, [query, commands, searchable, recent]);

  function runCommand(command: Command): void {
    setIsOpen(false);
    recordRecentCommand(command.id, getCurrentBridgeClient());
    void command.run();
  }

  return (
    <ModalOverlay
      isOpen={isOpen}
      onOpenChange={setIsOpen}
      isDismissable
      className="lf-command-palette__overlay"
    >
      <Modal className="lf-command-palette__modal">
        <AriaDialog aria-label={t('commands.palette.title')} className="lf-command-palette">
          <input
            // Opening the palette must focus the query field immediately — that is the entire
            // point of a keyboard-driven palette.
            autoFocus
            type="text"
            className="lf-command-palette__input"
            placeholder={t('commands.palette.placeholder')}
            value={query}
            onChange={(event) => { setQuery(event.target.value); }}
            onKeyDown={(event) => {
              if (event.key === 'Enter' && results[0]) {
                runCommand(results[0]);
              }
            }}
            aria-label={t('commands.palette.title')}
          />
          <ListBox
            aria-label={t('commands.palette.results')}
            items={results}
            selectionMode="none"
            className="lf-command-palette__list"
            renderEmptyState={() => (
              <div className="lf-command-palette__empty">{t('commands.palette.empty')}</div>
            )}
            onAction={(key) => {
              const command = results.find((candidate) => candidate.id === key);
              if (command) {
                runCommand(command);
              }
            }}
          >
            {(command) => {
              const binding = effectiveBinding(command, overrides);
              return (
                <ListBoxItem
                  id={command.id}
                  textValue={commandLabel(t, command)}
                  isDisabled={command.isEnabled ? !command.isEnabled() : false}
                  className="lf-command-palette__item"
                >
                  <span className="lf-command-palette__label">{commandLabel(t, command)}</span>
                  {binding ? <kbd className="lf-command-palette__keybinding">{displayKeybinding(binding)}</kbd> : null}
                </ListBoxItem>
              );
            }}
          </ListBox>
        </AriaDialog>
      </Modal>
    </ModalOverlay>
  );
}
