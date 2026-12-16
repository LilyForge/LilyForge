// SPDX-License-Identifier: MIT OR Apache-2.0

/**
 * Shared ways into the application the `authoring` suite needs more than once: a palette command by
 * its exact label, a bridge request through the application's own IPC, and a build started from the
 * Build panel through the ordinary trust gate.
 */

import { browser, $ } from '@wdio/globals';

/**
 * Run the palette command labelled exactly `label`. The query narrows the list; the item is then
 * clicked by its label rather than taken as the first result, because the palette ranks by fuzzy
 * score and Enter runs whatever ranked first (`commands/palette/CommandPalette.tsx`).
 */
export async function runCommand(label: string): Promise<void> {
  await browser.keys([process.platform === 'darwin' ? 'Meta' : 'Control', 'Shift', 'p']);
  const input = await $('.lf-command-palette__input');
  await input.waitForDisplayed();
  await input.setValue(label);
  const item = await $(
    `//*[contains(concat(' ', normalize-space(@class), ' '), ' lf-command-palette__item ')][contains(normalize-space(.), ${xpathLiteral(label)})]`,
  );
  await item.waitForDisplayed({ timeoutMsg: `the palette offers no command labelled ${label}` });
  await item.click();
  await input.waitForDisplayed({ reverse: true, timeoutMsg: `${label} did not run` });
}

/** `text` as an XPath string literal, whichever quotes it contains. */
function xpathLiteral(text: string): string {
  if (!text.includes("'")) return `'${text}'`;
  if (!text.includes('"')) return `"${text}"`;
  return `concat('${text.replaceAll("'", `', "'", '`)}')`;
}

interface Envelope<T> {
  outcome: { status: string; result?: T; error?: { message?: string } };
}

/** A bridge request through the application's own `dispatch_request` IPC command. */
export async function dispatch<T>(method: string, params: unknown): Promise<T> {
  const envelope = (await browser.execute(
    async (m: string, p: unknown) => {
      const internals = (window as unknown as {
        __TAURI_INTERNALS__: { invoke: (cmd: string, args: unknown) => Promise<unknown> };
      }).__TAURI_INTERNALS__;
      return internals.invoke('dispatch_request', {
        request: { id: Date.now() % 1_000_000, method: m, params: p, 'protocol-version': { major: 1, minor: 0 } },
      });
    },
    method,
    params,
  )) as Envelope<T>;
  if (envelope.outcome.status !== 'ok' || envelope.outcome.result === undefined) {
    throw new Error(`${method} failed: ${envelope.outcome.error?.message ?? JSON.stringify(envelope.outcome)}`);
  }
  return envelope.outcome.result;
}

/** Confirm the trust dialog if one appears within a few seconds — only a project's first build asks. */
export async function confirmTrustIfAsked(): Promise<void> {
  const trustDialog = await $('[role="dialog"]');
  const appeared = await trustDialog.waitForExist({ timeout: 3_000 }).catch(() => false);
  if (appeared) {
    const confirm = await $('button=Trust and proceed');
    if (await confirm.isExisting()) {
      await confirm.click();
    }
  }
}

export interface HistoryEntry {
  id: string;
  outcome: { artifacts: { id: string; kind: { kind: string } }[] };
}

/** The builds in history, newest first. */
export async function buildHistory(): Promise<HistoryEntry[]> {
  const snapshot = await dispatch<{ history: HistoryEntry[] }>('build/queue', null);
  return snapshot.history;
}

/** Wait for a build newer than every id in `known` to reach history, and return it. */
export async function waitForNewBuild(known: readonly string[], timeoutMsg: string): Promise<HistoryEntry> {
  let found: HistoryEntry | undefined;
  await browser.waitUntil(
    async () => {
      found = (await buildHistory()).find((entry) => !known.includes(entry.id));
      return found !== undefined;
    },
    { timeout: 120_000, interval: 500, timeoutMsg },
  );
  if (!found) throw new Error(timeoutMsg);
  return found;
}
