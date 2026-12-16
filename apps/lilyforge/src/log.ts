// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The one structured logging utility this frontend uses (per this module's *Logging* section:
 * "a single, structured console logging utility, not scattered `console.log`s, gated by a
 * build-time flag so production builds are quiet by default"). Every call site names its own
 * area, so a log line is filterable by where it came from without grep-ing for a hand-written
 * prefix string.
 *
 * Gated by `import.meta.env.DEV` — Vite's own build-time constant, `false` in a production
 * build and eliminated by dead-code elimination, not a runtime check that still ships the log
 * strings.
 */

type Level = 'debug' | 'warn' | 'error';

/** One remembered warning or error, for the diagnostic report. */
export interface LogEntry {
  at: number;
  level: 'warn' | 'error';
  area: string;
  message: string;
  detail?: string;
}

/** How many warnings and errors are remembered; older ones are dropped first. */
const RECENT_LIMIT = 100;
const recent: LogEntry[] = [];

/** The most recent warnings and errors, oldest first. Held in memory only, never written out. */
export function recentLogEntries(): readonly LogEntry[] {
  return recent;
}

function describeDetail(detail: unknown): string | undefined {
  if (detail === undefined || detail === '') {
    return undefined;
  }
  if (detail instanceof Error) {
    return detail.message;
  }
  if (typeof detail === 'string') {
    return detail;
  }
  try {
    return JSON.stringify(detail);
  } catch {
    return 'an unprintable value';
  }
}

function emit(level: Level, area: string, message: string, detail?: unknown): void {
  if (level !== 'debug') {
    recent.push({ at: Date.now(), level, area, message, detail: describeDetail(detail) });
    if (recent.length > RECENT_LIMIT) {
      recent.shift();
    }
  }
  if (!import.meta.env.DEV && level === 'debug') {
    return;
  }
  const line = `[lilyforge:${area}] ${message}`;
  console[level](line, detail ?? '');
}

export const log = {
  debug: (area: string, message: string, detail?: unknown): void => {
    emit('debug', area, message, detail);
  },
  warn: (area: string, message: string, detail?: unknown): void => {
    emit('warn', area, message, detail);
  },
  error: (area: string, message: string, detail?: unknown): void => {
    emit('error', area, message, detail);
  },
};
