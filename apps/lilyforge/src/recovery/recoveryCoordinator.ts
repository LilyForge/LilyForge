// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Presentation-side scheduling for the Rust-owned recovery journal. This module never derives an
 * identity, fingerprint or disk relationship: it forwards the live Monaco snapshot after a
 * bounded debounce and lets `lilyproject::recovery` make every durable decision.
 */

import type { recoveryStatus } from '@lilyforge/lilybridge-client';
import i18next from '../i18n/index.js';
import type { BridgeClient } from '../bridge/client.js';
import { useTabsStore, type OpenDocument } from '../editor/tabs/tabsStore.js';
import { useNotificationsStore } from '../stores/notificationsStore.js';
import { useProjectStore } from '../stores/projectStore.js';
import { log } from '../log.js';

const JOURNAL_DEBOUNCE_MS = 500;
const timers = new Map<string, ReturnType<typeof setTimeout>>();
const warnedPaths = new Set<string>();
const generations = new Map<
  string,
  { model: OpenDocument['model']; alternativeVersion: number; generation: number }
>();

function generationKey(path: string): string {
  return `${useProjectStore.getState().project?.root ?? ''}\u0000${path}`;
}

/** A process-monotonic generation for one project/file identity.
 *
 * Monaco alternative-version ids restart when a model is closed and recreated. Passing them
 * directly to Rust would let an earlier save tombstone block every edit in the recreated model.
 * This tracker advances once for each distinct live model/version pair and is shared by journal
 * and save calls, including an edit that races an in-flight save. */
export function recoveryGeneration(document: OpenDocument): number {
  const key = generationKey(document.path);
  const alternativeVersion = document.model.getAlternativeVersionId();
  const previous = generations.get(key);
  if (
    previous?.model === document.model &&
    previous.alternativeVersion === alternativeVersion
  ) {
    return previous.generation;
  }
  const generation = (previous?.generation ?? 0) + 1;
  generations.set(key, { model: document.model, alternativeVersion, generation });
  return generation;
}

async function record(document: OpenDocument, client: BridgeClient): Promise<void> {
  const current = useTabsStore.getState().documents[document.path];
  if (current?.model !== document.model || !useTabsStore.getState().isDirty(document.path)) {
    return;
  }
  document = current;
  try {
    await client.request('recovery/record', {
      path: document.path,
      generation: recoveryGeneration(document),
      'has-bom': document.hasBom,
      'line-ending': document.lineEnding,
      text: document.model.getValue(),
    });
    warnedPaths.delete(document.path);
  } catch (error: unknown) {
    log.error('recovery', `could not protect dirty buffer ${document.path}`, error);
    if (!warnedPaths.has(document.path)) {
      warnedPaths.add(document.path);
      useNotificationsStore.getState().push({
        level: 'error',
        title: i18next.t('recovery.unprotectedTitle'),
        message: document.path,
        detail: String(error),
      });
    }
    throw error;
  }
}

/** Schedule one model's latest generation; a newer change replaces the pending snapshot. */
export function scheduleRecovery(document: OpenDocument, client: BridgeClient): void {
  const existing = timers.get(document.path);
  if (existing) {
    clearTimeout(existing);
  }
  timers.set(
    document.path,
    setTimeout(() => {
      timers.delete(document.path);
      void record(document, client).catch(() => {
        // `record` already raises the persistent user-visible warning. A scheduled background
        // attempt has no caller to reject to; lifecycle flushes deliberately keep the rejection.
      });
    }, JOURNAL_DEBOUNCE_MS),
  );
}

/** Flush every currently dirty model before a project or application lifecycle transition. */
export async function flushRecovery(client: BridgeClient): Promise<void> {
  for (const timer of timers.values()) {
    clearTimeout(timer);
  }
  timers.clear();
  const { documents, isDirty } = useTabsStore.getState();
  await Promise.all(Object.values(documents).filter((document) => isDirty(document.path)).map((document) => record(document, client)));
}

/** Stop a queued debounce after durable save; Rust has already retired the matching generation. */
export function clearScheduledRecovery(path: string): void {
  const timer = timers.get(path);
  if (timer) {
    clearTimeout(timer);
    timers.delete(path);
  }
}

/** Explicit dirty-tab discard: delete only the matching entry in the current project. */
export async function discardRecoveryForPath(path: string, client: BridgeClient): Promise<void> {
  clearScheduledRecovery(path);
  const projectRoot = useProjectStore.getState().project?.root;
  if (!projectRoot) {
    return;
  }
  const status = await client.request<undefined, recoveryStatus.RecoveryStatusDto>(
    'recovery/status',
    undefined,
  );
  const matching = status.entries.filter(
    (entry) => entry.path === path && entry['project-root'] === projectRoot,
  );
  await Promise.all(matching.map((entry) => client.request('recovery/discard', { id: entry.id })));
}
