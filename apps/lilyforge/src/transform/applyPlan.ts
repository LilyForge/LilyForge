// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Apply a transformation plan — its `edits`, never its `diff`.
 *
 * A plan touches two kinds of document: files open in the editor, whose change is an edit to the
 * Monaco model (saved by the user, like any other edit), and files the editor does not hold — a
 * created include, an unopened file a definition moves into — which only the bridge writes.
 *
 * A plan is a contract about every document it was derived from, not only the ones it edits:
 * `unit-revisions` names each document of the compilation unit it read — a `\language` in an
 * included file, the definitions and inherited durations before the selection — with the revision
 * of the text read, and each absent include with an empty one. The preview is applied only if all
 * of them are still what they were; the plan is never silently re-planned. The order makes the set
 * behave as one change as far as this process can:
 *
 * 1. every open model among the plan's changes and unit dependencies must still hold the text the
 *    plan read, or nothing happens (`stale`, `stale-dependency`);
 * 2. `transform/write` receives the files the editor does not hold, and the unit dependencies that
 *    are not open, whose revisions it verifies on disk before staging and again just before the
 *    commit; it writes the files as one set, restoring them itself if any write fails, and keeps
 *    the set undoable under a transaction id. It is called even with no file to write when a
 *    closed dependency must be verified;
 * 3. the open models are checked again — the write was awaited, and the user may have typed or
 *    opened a file — and if any moved on, `transform/rollback` restores the written files and
 *    nothing is edited;
 * 4. otherwise every model is edited, synchronously, each as one undoable step between two undo
 *    stops, and `transform/finalize` releases the transaction.
 *
 * What is not covered: the process stopping between steps 2 and 4 leaves the written files
 * written and the models unedited; a closed file changed on disk after the bridge's last check
 * and before the models are edited is not noticed; and a rollback that cannot restore a file
 * names it.
 */

import * as monaco from 'monaco-editor/editor/editor.api';
import type {
  transformPlanResult,
  transformRollbackResult,
  transformTransaction,
  transformWrite,
  transformWriteResult,
} from '@lilyforge/lilybridge-client';

import type { BridgeClient } from '../bridge/client.js';
import { fromLspRange } from '../editor/lsp/positions.js';
import { useTabsStore } from '../editor/tabs/tabsStore.js';
import { revision } from './transformRequest.js';

export type Plan = transformPlanResult.TransformPlanDto;

export type ApplyOutcome =
  | { applied: true; files: string[] }
  | { applied: false; reason: 'not-applicable' | 'stale' | 'stale-dependency' | 'write-refused'; message: string | null; path: string | null }
  | { applied: false; reason: 'write-failed'; message: string | null; path: string; restored: boolean; unrestored: string[] };

interface Identity {
  path: string;
  revision: string;
  /** Whether the plan edits it, rather than only reading it. */
  changed: boolean;
}

/** Every document the plan edits or read, with the revision it must still have. */
function identities(plan: Plan): Identity[] {
  const changed = plan.changes
    .filter((change) => !change.created)
    .map((change) => ({ path: change.path, revision: change['base-revision'], changed: true }));
  const read = plan['unit-revisions']
    .filter((dependency) => !plan.changes.some((change) => change.path === dependency.path))
    .map((dependency) => ({ path: dependency.path, revision: dependency.revision, changed: false }));
  return [...changed, ...read];
}

/** The first document open now whose model does not hold what the plan read. */
function movedOn(plan: Plan): Identity | undefined {
  const documents = useTabsStore.getState().documents;
  return identities(plan).find((identity) => {
    const model = documents[identity.path]?.model;
    return model !== undefined && revision(model.getValue()) !== identity.revision;
  });
}

/** A document that was open when the apply began and is not now: the bridge did not verify it. */
function closedMeanwhile(openAtStart: Identity[]): Identity | undefined {
  const documents = useTabsStore.getState().documents;
  return openAtStart.find((identity) => !documents[identity.path]);
}

function staleOutcome(identity: Identity): ApplyOutcome {
  return { applied: false, reason: identity.changed ? 'stale' : 'stale-dependency', message: null, path: identity.path };
}

export async function applyPlan(client: BridgeClient, plan: Plan): Promise<ApplyOutcome> {
  if (!plan.applicable) {
    return { applied: false, reason: 'not-applicable', message: null, path: null };
  }
  const documents = useTabsStore.getState().documents;
  const open = plan.changes.filter((change) => !change.created && documents[change.path]);
  const elsewhere = plan.changes.filter((change) => change.created || !documents[change.path]);

  const stale = movedOn(plan);
  if (stale) {
    return staleOutcome(stale);
  }
  // Dependencies the editor does not hold are the bridge's to verify, on disk.
  const openAtStart = identities(plan).filter((identity) => documents[identity.path]);
  const closedDependencies = plan['unit-revisions'].filter(
    (dependency) => !documents[dependency.path] && !plan.changes.some((change) => change.path === dependency.path),
  );

  let transaction: string | null = null;
  if (elsewhere.length > 0 || closedDependencies.length > 0) {
    const result = await client.request<transformWrite.TransformWriteParamsDto, transformWriteResult.TransformWriteResultDto>('transform/write', {
      files: elsewhere.map((change) => ({ path: change.path, 'base-revision': change['base-revision'], content: change['new-text'] })),
      dependencies: closedDependencies,
    });
    if (result.refusal) {
      const dependency = result.refusal.code === 'transform.refused.stale-dependency';
      return {
        applied: false,
        reason: dependency ? 'stale-dependency' : 'write-refused',
        message: result.refusal.message,
        path: result.refusal.path ?? null,
      };
    }
    if (result.failure) {
      return {
        applied: false,
        reason: 'write-failed',
        message: result.failure.message,
        path: result.failure.path,
        restored: result.failure.restored,
        unrestored: result.failure.unrestored,
      };
    }
    transaction = result.transaction ?? null;
  }

  // The write was awaited: a model edited or opened meanwhile, or an edited one closed, makes the
  // plan's edits wrong for it.
  const movedDuringWrite = movedOn(plan) ?? closedMeanwhile(openAtStart);
  if (movedDuringWrite) {
    if (transaction === null) {
      return staleOutcome(movedDuringWrite);
    }
    let rollback: transformRollbackResult.TransformRollbackResultDto;
    try {
      rollback = await client.request<transformTransaction.TransformTransactionParamsDto, transformRollbackResult.TransformRollbackResultDto>(
        'transform/rollback',
        { transaction },
      );
    } catch {
      rollback = { restored: false, unrestored: elsewhere.map((change) => change.path) };
    }
    if (rollback.restored) {
      return staleOutcome(movedDuringWrite);
    }
    return {
      applied: false,
      reason: 'write-failed',
      message: null,
      path: movedDuringWrite.path,
      restored: false,
      unrestored: rollback.unrestored,
    };
  }

  // No await from the check above to the last edit: nothing can interleave.
  const current = useTabsStore.getState().documents;
  for (const change of open) {
    const model = current[change.path]?.model;
    if (!model) {
      continue;
    }
    model.pushStackElement();
    model.pushEditOperations(
      null,
      change.edits.map((edit) => ({ range: monaco.Range.lift(fromLspRange(edit.range)), text: edit.text })),
      () => null,
    );
    model.pushStackElement();
  }
  if (transaction !== null) {
    // Releasing the undo record is housekeeping; the bridge also expires it on its own.
    await client
      .request<transformTransaction.TransformTransactionParamsDto, null>('transform/finalize', { transaction })
      .catch(() => undefined);
  }
  return { applied: true, files: plan.changes.map((change) => change.path) };
}
