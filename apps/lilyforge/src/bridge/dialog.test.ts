// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';

const open = vi.fn<(...args: unknown[]) => Promise<unknown>>();
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: (...args: unknown[]) => open(...args) }));
const invoke = vi.fn<(...args: unknown[]) => Promise<unknown>>();
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...args: unknown[]) => invoke(...args) }));

describe('the native project dialog wrapper', () => {
  it('returns the picked path for a folder', async () => {
    open.mockResolvedValueOnce('/home/user/my-score');
    const { pickProjectFolder } = await import('./dialog.js');
    await expect(pickProjectFolder()).resolves.toBe('/home/user/my-score');
    expect(open).toHaveBeenCalledWith({ directory: true, multiple: false });
  });

  it('returns the picked path for a file, filtered to LilyPond sources', async () => {
    open.mockResolvedValueOnce('/home/user/my-score/score.ly');
    const { pickProjectFile } = await import('./dialog.js');
    await expect(pickProjectFile()).resolves.toBe('/home/user/my-score/score.ly');
    expect(open).toHaveBeenCalledWith({
      directory: false,
      multiple: false,
      filters: [{ name: 'LilyPond', extensions: ['ly', 'ily'] }],
    });
  });

  it('cancellation (a null result) is a successful no-op, not an error', async () => {
    open.mockResolvedValueOnce(null);
    const { pickProjectFolder } = await import('./dialog.js');
    await expect(pickProjectFolder()).resolves.toBeNull();
  });

  it('asks the application, not the dialog plugin, where to save', async () => {
    const { pickExportPath, pickSavePath } = await import('./dialog.js');
    invoke.mockResolvedValueOnce('/home/user/copy.ly').mockResolvedValueOnce(null);
    await expect(pickSavePath('/home/user/score.ly')).resolves.toBe('/home/user/copy.ly');
    expect(invoke).toHaveBeenCalledWith('choose_save_path', {
      suggested: '/home/user/score.ly',
      filters: [{ name: 'LilyPond', extensions: ['ly', 'ily'] }],
    });
    await expect(pickExportPath('score.pdf')).resolves.toBeNull();
    expect(invoke).toHaveBeenLastCalledWith('choose_save_path', { suggested: 'score.pdf', filters: [] });
  });
});
