// SPDX-License-Identifier: MIT OR Apache-2.0

import { existsSync, mkdtempSync, readFileSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { browser, $, expect } from '@wdio/globals';
import { runCommand } from '../support/commands.js';

/**
 * The second consequence, exercised rather than
 * asserted: the four native actions the Artifact Manager offers — reveal, open-externally,
 * export-to-destination and print — are **new capability grants** on macOS, Windows and Linux, and
 * this work requires each to be run by the cross-platform desktop suite instead of taken on
 * trust.
 *
 * # What is proved here, and what deliberately is not
 *
 * A grant that is missing or misspelled in `apps/lilyforge/src-tauri/capabilities/default.json`
 * does not fail quietly: Tauri's ACL rejects the `invoke` with `Permission … not found`, which is
 * exactly the failure that caught `allow-reveal-path` during development. So the strongest
 * platform-specific claim available is that each command is *reachable through the real ACL on
 * this platform*, and that the two that produce an observable result actually produce it:
 *
 * - `platform_capabilities` reports every action this build granted itself. On the shipped-shape
 *   application all four are `true`; a lost grant flips one to `false` and this test says which.
 * - `platform/resolve` turns an opaque artifact handle into an absolute path that exists — the
 *   resolution every native action depends on, and the one place a webview-supplied path would
 *   have to appear if the design had drifted.
 * - `platform/export` copies a real artifact into the project, byte-identical and with the original
 *   still there: the "without mutating the build cache". It refuses a destination outside the
 *   project that no native dialog approved.
 * - `reveal_path` is invoked for real and must not be *rejected*. Its effect is a foreign
 *   application opening a window, which no assertion in this process can observe; what the ACL
 *   gates is the invoke, and that is what is checked. `open_external` and the print route are
 *   deliberately **not** invoked: both hand a file to whatever application the runner has
 *   registered for `.svg`, which on a CI host is either nothing or a process this suite would then
 *   have to hunt down and kill.
 *
 * Runs in the `project` suite, after a real build has produced real artifacts.
 */

interface Envelope<T> {
  outcome: { status: string; result?: T; error?: { message?: string } };
}

async function dispatch<T>(method: string, params: unknown): Promise<Envelope<T>> {
  return (await browser.execute(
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
}

interface ArtifactRecord {
  id: string;
  name: string;
  format: string;
  size: number;
  state: string;
  'target-id': string;
  'toolchain-version': string;
}

describe('the Artifact Manager\'s native actions, on this platform', () => {
  let artifact: ArtifactRecord | undefined;

  it('lists real artifacts with the provenance a directory scan could not supply', async () => {
    const response = await dispatch<{ artifacts: ArtifactRecord[]; total: number }>(
      'artifact/list',
      { limit: 50 },
    );
    expect(response.outcome.status).toBe('ok');
    const artifacts = response.outcome.result?.artifacts ?? [];
    expect(artifacts.length).toBeGreaterThan(0);

    // A rendered page, which is what the capability-gated actions are offered for.
    artifact = artifacts.find((record) => record.format.toLowerCase() === 'svg') ?? artifacts[0];
    expect(artifact).toBeDefined();
    // Provenance a scan of the output directory could not have produced: which target, and which
    // LilyPond. This is the whole reason `artifact/list` reads the build history.
    expect(artifact?.['target-id']).toMatch(/::/);
    expect(artifact?.['toolchain-version']).toMatch(/^\d+\.\d+/);
    expect(artifact?.size).toBeGreaterThan(0);
  });

  it('reports which native actions this build granted itself', async () => {
    const capabilities = (await browser.execute(async () => {
      const internals = (window as unknown as {
        __TAURI_INTERNALS__: { invoke: (cmd: string, args: unknown) => Promise<unknown> };
      }).__TAURI_INTERNALS__;
      return internals.invoke('platform_capabilities', {});
    })) as Record<string, boolean>;

    // Named individually rather than as one object comparison so a failure says which grant is
    // gone on which platform, which is the whole point of running this on all three.
    expect(capabilities.reveal).toBe(true);
    expect(capabilities['open-external']).toBe(true);
    expect(capabilities.export).toBe(true);
    expect(capabilities.print).toBe(true);
  });

  it('resolves an opaque handle to a real absolute path, backend-side', async () => {
    const response = await dispatch<{ path: string; exists: boolean; 'is-directory': boolean }>(
      'platform/resolve',
      { target: { kind: 'artifact', id: artifact?.id } },
    );
    expect(response.outcome.status).toBe('ok');
    const resolved = response.outcome.result;
    expect(resolved?.exists).toBe(true);
    expect(resolved?.['is-directory']).toBe(false);
    // An absolute path on every platform this suite runs on. Windows reports forward slashes
    // (`app-launch.spec.ts`'s own note records the real hosted evidence for that).
    expect(resolved?.path).toMatch(process.platform === 'win32' ? /^[A-Za-z]:\// : /^\//);
    expect(existsSync(resolved?.path ?? '')).toBe(true);
  });

  it('exports a copy into the project without touching the original', async () => {
    const source = await dispatch<{ path: string }>('platform/resolve', {
      target: { kind: 'artifact', id: artifact?.id },
    });
    const sourcePath = source.outcome.result?.path ?? '';
    const sourceBytes = readFileSync(sourcePath);
    const sourceMtime = statSync(sourcePath).mtimeMs;

    // Outside the project the user has to choose the place in a native dialog, which a driver
    // cannot operate; naming a path is not enough.
    const name = artifact?.name ?? 'copy.svg';
    const unapproved = join(mkdtempSync(join(tmpdir(), 'lilyforge-export-')), name);
    const refused = await dispatch('platform/export', {
      target: { kind: 'artifact', id: artifact?.id },
      destination: unapproved,
    });
    expect(refused.outcome.status).not.toBe('ok');
    expect(existsSync(unapproved)).toBe(false);

    const project = await dispatch<{ path: string }>('platform/resolve', {
      target: { kind: 'project-root' },
    });
    const directory = mkdtempSync(join(project.outcome.result?.path ?? '', 'export-'));
    const destination = join(directory, name);
    const response = await dispatch<{ destination: string }>('platform/export', {
      target: { kind: 'artifact', id: artifact?.id },
      destination,
    });
    expect(response.outcome.status).toBe('ok');
    expect(existsSync(destination)).toBe(true);
    expect(readFileSync(destination).equals(sourceBytes)).toBe(true);
    // "without mutating the build cache" is the requirement, and an untouched original with an
    // untouched mtime is what that means concretely.
    expect(existsSync(sourcePath)).toBe(true);
    expect(statSync(sourcePath).mtimeMs).toBe(sourceMtime);
    rmSync(directory, { recursive: true });
  });

  it('reaches reveal through the real capability ACL', async () => {
    // A missing or misspelled grant is an ACL *rejection* ("Permission allow-reveal-path not
    // found"), not a silent no-op — so this is a real test of the grant on this platform even
    // though the window the file manager opens is not observable from here.
    const outcome = (await browser.execute(async () => {
      const internals = (window as unknown as {
        __TAURI_INTERNALS__: { invoke: (cmd: string, args: unknown) => Promise<unknown> };
      }).__TAURI_INTERNALS__;
      try {
        await internals.invoke('reveal_path', { target: { kind: 'output-dir' } });
        return { ok: true, message: '' };
      } catch (error: unknown) {
        return { ok: false, message: String(error) };
      }
    })) as { ok: boolean; message: string };

    expect(outcome.message).not.toMatch(/not found|not allowed|forbidden/i);
    expect(outcome.ok).toBe(true);
  });

  it('shows the artifacts in the Artifact Manager panel itself', async () => {
    // Open the panel through its palette command: an accessible-name lookup (`aria/…`) over this
    // much DOM runs close to the driver's script timeout. Then target the table rather than the
    // activity-bar button, which has the same accessible name and no text content.
    await runCommand('Focus: Artifacts');
    const table = await $('.lf-artifacts__table[aria-label="Artifacts"]');
    await table.waitForDisplayed({ timeout: 10_000 });
    await expect(table).toHaveText(expect.stringContaining('.svg'));
  });
});
