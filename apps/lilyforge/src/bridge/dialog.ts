// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The one module permitted to call the native file/folder dialog (the editor
 * "Open/save: through Tauri's native file dialogs") — matching `client.ts`'s own "one module
 * calls into Tauri" convention for the IPC dispatch/event channel (`docs/CONVENTIONS.md` §2), just
 * for the dialog plugin instead. Returns a plain path string (or `null` on cancellation); every
 * decision about *what* that path means — a project directory, a standalone `.ly` file — is
 * `project/open`'s (`crates/lilybridge/src/handlers.rs::handle_project_open`), never this module's.
 *
 * # The capability these need
 *
 * `open` needs `dialog:allow-open`. Saving does not go through the dialog plugin at all: the
 * application's own `choose_save_path` opens the dialog and records the answer as a place this
 * session may write to (`src-tauri/src/system.rs`). The bridge refuses to write outside the
 * project anywhere else, so every "save to a chosen path" must come from {@link chooseSavePath}.
 */

import { invoke } from '@tauri-apps/api/core';
import { open } from '@tauri-apps/plugin-dialog';

interface SaveFilter {
  name: string;
  extensions: string[];
}

/** Ask where to save. `null` on cancellation, a successful no-op. */
function chooseSavePath(suggested: string, filters: SaveFilter[] = []): Promise<string | null> {
  return invoke('choose_save_path', { suggested, filters });
}

/**
 * Open the native "Open Folder" dialog. `null` means the user cancelled — a successful no-op
 * ("native dialog cancellation is
 * a successful no-op, not an error"), never thrown as one.
 */
export async function pickProjectFolder(): Promise<string | null> {
  const selected = await open({ directory: true, multiple: false });
  return typeof selected === 'string' ? selected : null;
}

/** Open the native "Open File" dialog, filtered to LilyPond sources. `null` on cancellation. */
export async function pickProjectFile(): Promise<string | null> {
  const selected = await open({
    directory: false,
    multiple: false,
    filters: [{ name: 'LilyPond', extensions: ['ly', 'ily'] }],
  });
  return typeof selected === 'string' ? selected : null;
}

/** Choose an explicit destination for a recovered copy. The recovery service, not this module,
 * performs the durable write and records the export disposition. */
export function pickRecoveryExportPath(defaultPath: string): Promise<string | null> {
  return chooseSavePath(defaultPath, [{ name: 'LilyPond', extensions: ['ly', 'ily'] }]);
}

/** Choose a destination for **Save As**. `null` on cancellation. */
export function pickSavePath(defaultPath: string): Promise<string | null> {
  return chooseSavePath(defaultPath, [{ name: 'LilyPond', extensions: ['ly', 'ily'] }]);
}

/**
 * Choose a destination for **Export** — an artifact, in whatever format it is.
 *
 * Unfiltered, deliberately: an artifact may be an SVG, a PDF, a PNG or a MIDI file, and a filter
 * list that guessed would be wrong for whichever one the user actually has selected. The default
 * path already carries the right extension.
 */
export function pickExportPath(defaultPath: string): Promise<string | null> {
  return chooseSavePath(defaultPath);
}

/** Select a portable LilyForge snippet JSON file for import. */
export async function pickSnippetImportPath(): Promise<string | null> {
  const selected = await open({
    directory: false,
    multiple: false,
    filters: [{ name: 'LilyForge snippets', extensions: ['json'] }],
  });
  return typeof selected === 'string' ? selected : null;
}

/** Select where to write a portable LilyForge snippet JSON file. */
export function pickSnippetExportPath(defaultPath = 'lilyforge-snippets.json'): Promise<string | null> {
  return chooseSavePath(defaultPath, [{ name: 'LilyForge snippets', extensions: ['json'] }]);
}

/** Choose a file a setting points at — an executable, a SoundFont, a log file. `extensions`, when
 * given, filters the dialog. `null` on cancellation. */
export async function pickSettingFile(extensions?: readonly string[]): Promise<string | null> {
  const selected = await open({
    directory: false,
    multiple: false,
    ...(extensions && extensions.length > 0 ? { filters: [{ name: extensions.join(', '), extensions: [...extensions] }] } : {}),
  });
  return typeof selected === 'string' ? selected : null;
}

/** Choose a folder a setting points at. `null` on cancellation. */
export async function pickSettingFolder(): Promise<string | null> {
  const selected = await open({ directory: true, multiple: false });
  return typeof selected === 'string' ? selected : null;
}

/** Select a LilyForge theme file to install (`docs/THEMES.md`). `null` on cancellation. */
export async function pickThemeFile(): Promise<string | null> {
  const selected = await open({
    directory: false,
    multiple: false,
    filters: [{ name: 'LilyForge theme', extensions: ['json'] }],
  });
  return typeof selected === 'string' ? selected : null;
}
