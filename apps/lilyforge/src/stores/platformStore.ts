// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The native actions this build can perform, and the one way to ask for them.
 *
 * # Ask before offering
 *
 * `capabilities` is what a control consults before rendering itself. An action this build does not
 * grant is **not shown**, rather than shown and silently doing nothing — the audit's own
 * requirement that "an action whose grant is refused is dropped or degraded honestly, never
 * faked". Everything is `false` until `load` has answered, so a control never appears and then
 * vanishes.
 *
 * # The frontend never names a path
 *
 * Every action takes a `PlatformTarget` — an artifact handle, a project-relative path, the output
 * directory or the project root — which `lilybridge` resolves against state it already owns. That
 * is what allows the capability grants to be as narrow as they are: the webview cannot hand the
 * operating system an arbitrary file, because it has no way to name one.
 *
 * # Why Tauri directly rather than through the bridge
 *
 * Reveal and open-externally are operating-system calls, so they belong to the application's own
 * command layer, where the grant lives (`apps/lilyforge/src-tauri/src/commands.rs`). Export is a
 * file copy with no OS call at all, so it goes through the bridge like every other domain
 * operation. This module is the one place that knows which is which.
 */

import { create } from 'zustand';
import type { platformExportResult } from '@lilyforge/lilybridge-client';

import type { BridgeClient } from '../bridge/client.js';
import { pickExportPath } from '../bridge/dialog.js';
import {
  nativeCapabilities,
  openExternal as invokeOpenExternal,
  revealPath,
  type PlatformTarget,
} from '../bridge/platform.js';
import { log } from '../log.js';
import { useNotificationsStore } from './notificationsStore.js';
import i18next from '../i18n/index.js';

export type { PlatformTarget };

export interface PlatformStore {
  capabilities: {
    reveal: boolean;
    openExternal: boolean;
    export: boolean;
    print: boolean;
  };
  /** Ask the application which actions it granted itself. The client is unused — the answer comes
   * from the native side, not the dispatcher — and is taken so every store in this application
   * loads the same way. */
  load: (client: BridgeClient | undefined) => Promise<void>;
  /** Show the target in the platform's file manager. */
  reveal: (target: PlatformTarget) => Promise<void>;
  /** Hand the target to the operating system's default application. */
  openExternal: (target: PlatformTarget) => Promise<void>;
  /**
   * Print.
   *
   * **Always the documented external route**: open with the system application, and print from
   * there. No desktop platform exposes printing headlessly, and a control that appeared to print
   * directly would be a lie about what happens — so this is `openExternal` under a name that says
   * what the user is trying to do, plus a notification saying where the print dialog will be.
   */
  print: (target: PlatformTarget) => Promise<void>;
  /** Copy the target somewhere the user chooses. `false` when they cancelled. */
  exportTo: (client: BridgeClient, target: PlatformTarget, suggestedName: string) => Promise<boolean>;
}

export const usePlatformStore = create<PlatformStore>((set, get) => ({
  capabilities: { reveal: false, openExternal: false, export: false, print: false },

  load: async (_client) => {
    try {
      const result = await nativeCapabilities();
      set({
        capabilities: {
          reveal: result.reveal,
          openExternal: result['open-external'],
          export: result.export,
          print: result.print,
        },
      });
    } catch (error) {
      // A process with no native side — the WebSocket server, a test harness — rejects the call,
      // which is exactly true for it. Leaving every capability false is the honest result, not a
      // failure to report.
      log.debug('platform', 'no native capabilities are available', error);
      set({ capabilities: { reveal: false, openExternal: false, export: false, print: false } });
    }
  },

  reveal: async (target) => {
    await native(() => revealPath(target), i18next.t('notices.revealFailed'));
  },

  openExternal: async (target) => {
    await native(() => invokeOpenExternal(target), i18next.t('notices.openFailed'));
  },

  print: async (target) => {
    await native(() => invokeOpenExternal(target), i18next.t('notices.printOpenFailed'));
    useNotificationsStore.getState().push({
      level: 'info',
      title: i18next.t('notices.openedForPrinting'),
      message: i18next.t('notices.openedForPrintingHint'),
    });
  },

  exportTo: async (client, target, suggestedName) => {
    if (!get().capabilities.export) {
      return false;
    }
    const destination = await pickExportPath(suggestedName);
    if (!destination) {
      // Cancellation is a successful no-op, never an error — every native dialog in this
      // application keeps the same contract.
      return false;
    }
    try {
      const result = await client.request<
        { target: PlatformTarget; destination: string },
        platformExportResult.ExportResultDto
      >('platform/export', { target, destination });
      useNotificationsStore.getState().push({
        level: 'info',
        title: i18next.t('notices.exported'),
        message: result.destination,
      });
      return true;
    } catch (error: unknown) {
      report(i18next.t('notices.exportFailed'), error);
      return false;
    }
  },
}));

/** One native command call, with its failure reported rather than swallowed. */
async function native(call: () => Promise<void>, title: string): Promise<void> {
  try {
    await call();
  } catch (error: unknown) {
    report(title, error);
  }
}

function report(title: string, error: unknown): void {
  log.error('platform', title, error);
  useNotificationsStore.getState().push({
    level: 'error',
    title,
    message: error instanceof Error ? error.message : String(error),
  });
}
