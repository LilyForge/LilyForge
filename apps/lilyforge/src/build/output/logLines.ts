// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Turning a build's log — live (`BuildLogDto`, structured, stream-tagged) or historical
 * (`BuildOutcomeDto.log`, a flat, already-elision-marked string) — into one common line shape the
 * Output panel renders, plus the `file:line[:column]` detector behind the clickable links.
 */

export type LogStream = 'stdout' | 'stderr' | 'unknown';

export interface DisplayLogLine {
  seq: number;
  stream: LogStream;
  text: string;
}

/** LilyPond's own diagnostic lines are `path:line:column: severity: message` or `path:line:
 * message`; this matches either, permissively enough for a source path with no spaces (the
 * common case for a project's own `.ly` files). */
const LOCATION_PATTERN = /([^\s:][^\s:]*\.ly):(\d+)(?::(\d+))?/;

export interface LogLocation {
  path: string;
  line: number;
  character: number;
}

/** The first `file:line[:column]` reference in `text`, if any — the "a log line naming a
 * `file:line:column` opens that location in the editor." Line/column are LilyPond's own 1-based
 * convention, converted to LSP's 0-based one here, once, so every caller works in the same
 * convention `openFileAtPosition` expects. */
export function findLogLocation(text: string): LogLocation | null {
  const match = LOCATION_PATTERN.exec(text);
  if (!match?.[1] || !match[2]) {
    return null;
  }
  const line = Number.parseInt(match[2], 10) - 1;
  const character = match[3] ? Number.parseInt(match[3], 10) - 1 : 0;
  return { path: match[1], line: Math.max(0, line), character: Math.max(0, character) };
}

/** Resolve a path LilyPond printed (often absolute) against the project root into the
 * project-relative form `project/read-file` expects. Falls back to the raw path unchanged if it
 * is not under `root` — still a reasonable attempt; `openFileAtPosition` reports its own failure
 * if it does not resolve.
 *
 * # Windows: separators and drive-letter case must not decide file identity
 *
 * The two sides genuinely disagree in form on Windows, and a plain `startsWith` therefore never
 * matched there: `monaco.Uri.fsPath` (what every caller passes as `path`) yields backslashes and
 * whatever drive-letter case the URI carried — `c:\Users\…\score.ly` — while `root` comes from the
 * backend's own `VfsPath`, which normalizes to forward slashes. Real hosted Windows evidence
 *: a point-and-click that resolved correctly still opened a
 * *second* tab titled with the whole absolute path instead of focusing the already-open
 * `score.ly`, because this returned the path unchanged. Every "jump to this file" route shares
 * this helper — point-and-click, grob actions, override apply, provenance, the Output panel — so
 * all of them opened duplicates on Windows.
 *
 * Comparison is case-insensitive **only** when `root` names a Windows drive, since POSIX paths are
 * genuinely case-sensitive and `/Foo` and `/foo` are different files there. The slice uses the
 * original prefix length, and the returned relative path is normalized to forward slashes so it
 * matches the key the rest of the app already stores documents under. */
export function relativeToRoot(path: string, root: string | undefined): string {
  if (!root) {
    return path;
  }
  const rootWithSeparator = /[/\\]$/.test(root) ? root : `${root}/`;
  const isWindowsRoot = /^[a-zA-Z]:/.test(root);
  const comparable = (value: string): string => {
    const forwardSlashed = value.replaceAll('\\', '/');
    return isWindowsRoot ? forwardSlashed.toLowerCase() : forwardSlashed;
  };
  if (!comparable(path).startsWith(comparable(rootWithSeparator))) {
    return path;
  }
  return path.slice(rootWithSeparator.length).replaceAll('\\', '/');
}

/**
 * One table row id per line, unique whatever the numbers say. `seq` identifies a line within one
 * run of LilyPond; two rows sharing a key are linked into a cycle by `react-aria-components`'
 * collection, which then walks it until the web view runs out of memory.
 */
export function logRowIds(lines: readonly Pick<DisplayLogLine, 'seq'>[]): string[] {
  const seen = new Map<number, number>();
  return lines.map(({ seq }) => {
    const repeats = seen.get(seq) ?? 0;
    seen.set(seq, repeats + 1);
    return repeats === 0 ? String(seq) : `${String(seq)}-${String(repeats)}`;
  });
}

export function linesFromRenderedLog(rendered: string): DisplayLogLine[] {
  return rendered
    .split('\n')
    .filter((line, index, all) => line.length > 0 || index < all.length - 1)
    .map((text, index) => ({ seq: index, stream: 'unknown' as const, text }));
}
