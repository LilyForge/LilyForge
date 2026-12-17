// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The diagnostic report: what a bug report needs, gathered locally and never sent anywhere.
 *
 * It holds this build's identity, the platform, the LilyPond installations LilyForge found, which
 * settings were changed and where (never their values), the recovery state as counts, and the
 * recent failures and warnings. It never holds score source or recovery text.
 *
 * Paths are redacted unless the user chooses to include them after seeing the preview: every
 * absolute path is cut down to its last component, so a report names `score.ly`, not the folders
 * above it.
 */

import type {
  recoveryStatus,
  settings,
  toolchainInventory,
} from '@lilyforge/lilybridge-client';

import type { BridgeClient } from '../bridge/client.js';
import { systemInfo, type SystemInfo } from '../bridge/system.js';
import { recentLogEntries, type LogEntry } from '../log.js';
import { useNotificationsStore, type NotificationItem } from '../stores/notificationsStore.js';

/** A source that could not be read is reported as such, not silently left out. */
export type Gathered<T> = { ok: true; value: T } | { ok: false; reason: string };

export interface DiagnosticInputs {
  system: Gathered<SystemInfo>;
  toolchains: Gathered<toolchainInventory.ToolchainInventoryDto>;
  settings: Gathered<settings.SettingsDto>;
  recovery: Gathered<recoveryStatus.RecoveryStatusDto>;
  problems: readonly NotificationItem[];
  log: readonly LogEntry[];
}

/** At most this many recent problems, and this many characters of each problem's detail. */
const PROBLEM_LIMIT = 20;
const DETAIL_LIMIT = 2000;

async function gather<T>(read: () => Promise<T>): Promise<Gathered<T>> {
  try {
    return { ok: true, value: await read() };
  } catch (error) {
    return { ok: false, reason: error instanceof Error ? error.message : String(error) };
  }
}

/** Read everything the report needs. A missing bridge or native side is recorded, not fatal. */
export async function gatherDiagnostics(
  client: BridgeClient | null | undefined,
): Promise<DiagnosticInputs> {
  const noBridge = <T>(): Promise<Gathered<T>> =>
    Promise.resolve({ ok: false, reason: 'no bridge connection' });
  const [system, toolchains, currentSettings, recovery] = await Promise.all([
    gather(systemInfo),
    client
      ? gather(() =>
          client.request<undefined, toolchainInventory.ToolchainInventoryDto>(
            'toolchain/inventory',
            undefined,
          ),
        )
      : noBridge<toolchainInventory.ToolchainInventoryDto>(),
    client
      ? gather(() => client.request<undefined, settings.SettingsDto>('settings/get', undefined))
      : noBridge<settings.SettingsDto>(),
    client
      ? gather(() =>
          client.request<undefined, recoveryStatus.RecoveryStatusDto>('recovery/status', undefined),
        )
      : noBridge<recoveryStatus.RecoveryStatusDto>(),
  ]);
  return {
    system,
    toolchains,
    settings: currentSettings,
    recovery,
    problems: useNotificationsStore
      .getState()
      .history.filter((item) => item.level !== 'info')
      .slice(0, PROBLEM_LIMIT),
    log: recentLogEntries(),
  };
}

// Where an absolute path starts: a file URI, a Windows drive (`C:\`, `C:/` as LilyForge itself
// spells it, or `\\?\C:\`), a network share, or a Unix root. What may come before the last two keeps
// `https://host/…`, `crates/x` and `3/4` out.
const ROOT = String.raw`(?:file:\/\/[^\s\\/]*\/(?:[A-Za-z]:\/)?|(?:[\\/]{2}[?.][\\/])?\b[A-Za-z]:[\\/]+|(?<![\w.:\\/])[\\/]{2}|(?<![\w.:\\/])\/)`;
const SEPARATOR = String.raw`[\\/]+`;
// One character of a file name. Quotation marks and colons end a path in a message; an apostrophe
// inside a word does not.
const CHARACTER = String.raw`(?:[^\\/:'"\`<>|\r\n]|(?<=\w)'(?=\w))`;
// A folder: it may hold spaces, but not begin or end with one, so that `a.ly to /b` is two paths.
const FOLDER = String.raw`(?!\s)${CHARACTER}*(?<!\s)${SEPARATOR}`;

/** The home folder itself, whose last component is the user's name, up to the end of the phrase. */
const HOME = new RegExp(
  String.raw`${ROOT}(?:${FOLDER})*?(?:Users|home)${SEPARATOR}${CHARACTER}+(?=$|[:'"\`<>|\r\n])`,
  'gim',
);
const PATH = new RegExp(String.raw`${ROOT}((?:${FOLDER})+)([^\s\\/:'"\`<>|]*)`, 'g');

/**
 * `text` with every absolute path cut down to `…/` and its last component, and the user's home folder
 * to `…`. A message does not say where a path with spaces ends, so a doubtful case loses more of the
 * text rather than keeping a folder's name.
 */
export function redactPaths(text: string): string {
  return text.replace(HOME, '…').replace(PATH, (_match, folders: string, last: string) => {
    if (/(?:^|[\\/])(?:Users|home)[\\/]+$/i.test(folders)) {
      return '…';
    }
    return `…${folders.endsWith('\\') ? '\\' : '/'}${last}`;
  });
}

function section<T>(title: string, gathered: Gathered<T>, render: (value: T) => string[]): string {
  const body = gathered.ok ? render(gathered.value) : [`Unavailable: ${gathered.reason}`];
  return `## ${title}\n\n${body.join('\n')}\n`;
}

function time(at: number): string {
  return new Date(at).toISOString();
}

/** The report as Markdown. */
export function buildDiagnosticReport(
  inputs: DiagnosticInputs,
  options: { includePaths: boolean; now: number },
): string {
  const parts = [
    '# LilyForge diagnostic report\n',
    `Generated locally on ${time(options.now)}. Nothing was sent anywhere. ${
      options.includePaths
        ? 'Full paths are included.'
        : 'Paths are shortened to their last component.'
    } No score source or recovered text is included.\n`,
    section('Build and platform', inputs.system, (system) => [
      `- LilyForge ${system.version} (${system.commit ? system.commit.slice(0, 12) : 'unknown commit'}, ${system.source}, ${system.profile}, ${system.target})`,
      `- Platform: ${system.os} ${system.arch}`,
      `- Webview: ${system.webview ?? 'unknown'}`,
    ]),
    section('LilyPond', inputs.toolchains, (inventory) => [
      `- Minimum supported version: ${inventory['minimum-supported-version']}`,
      ...(inventory.toolchains.length === 0
        ? ['- No installation found']
        : inventory.toolchains.map((entry) => {
            const flags = [
              entry['is-discovery-default'] ? 'default' : null,
              entry.registered ? 'registered' : null,
              entry.compatibility && !entry.compatibility.complete ? 'incompatible' : null,
            ].filter(Boolean);
            return `- ${entry.toolchain.version} at ${entry.toolchain.binary}, found via ${
              entry.toolchain['discovered-via']
            }${flags.length > 0 ? ` (${flags.join(', ')})` : ''}`;
          })),
      `- Rejected candidates: ${String(inventory.rejected.length)}`,
    ]),
    section('Settings changed from their defaults', inputs.settings, (current) =>
      current.origins.length === 0
        ? ['- None']
        : current.origins.map((origin) => `- ${origin.key} (${origin.layer})`),
    ),
    section('Recovery', inputs.recovery, (recovery) => [
      `- Previous exit: ${recovery['previous-exit']}`,
      `- Safe mode: ${recovery['safe-mode'] ? 'yes' : 'no'}`,
      `- Consecutive unclean starts: ${String(recovery['consecutive-unclean-starts'])}`,
      `- Recovery entries waiting: ${String(recovery.entries.length)}`,
    ]),
    `## Recent problems\n\n${
      inputs.problems.length === 0
        ? '- None'
        : inputs.problems
            .map((problem) => {
              const head = `- ${time(problem.createdAt)} ${problem.level}: ${problem.title}${
                problem.message ? ` — ${problem.message}` : ''
              }`;
              return problem.detail
                ? `${head}\n\n  \`\`\`text\n  ${problem.detail.slice(0, DETAIL_LIMIT).split('\n').join('\n  ')}\n  \`\`\``
                : head;
            })
            .join('\n')
    }\n`,
    `## Recent warnings and errors\n\n${
      inputs.log.length === 0
        ? '- None'
        : inputs.log
            .map(
              (entry) =>
                `- ${time(entry.at)} ${entry.level} [${entry.area}] ${entry.message}${
                  entry.detail ? `: ${entry.detail}` : ''
                }`,
            )
            .join('\n')
    }\n`,
  ];
  const report = parts.join('\n');
  return options.includePaths ? report : redactPaths(report);
}

/** The few lines worth pasting anywhere: build, platform and the default LilyPond. */
export function systemSummary(inputs: DiagnosticInputs): string {
  const lines: string[] = [];
  if (inputs.system.ok) {
    const system = inputs.system.value;
    lines.push(
      `LilyForge ${system.version} (${system.commit ? system.commit.slice(0, 12) : 'unknown commit'}, ${system.profile}, ${system.target})`,
      `Platform: ${system.os} ${system.arch}, webview ${system.webview ?? 'unknown'}`,
    );
  }
  if (inputs.toolchains.ok) {
    const fallback = inputs.toolchains.value.toolchains.at(0);
    const chosen =
      inputs.toolchains.value.toolchains.find((entry) => entry['is-discovery-default']) ?? fallback;
    lines.push(chosen ? `LilyPond ${chosen.toolchain.version}` : 'LilyPond: not found');
  }
  return lines.join('\n');
}
