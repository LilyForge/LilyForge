// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The decisions behind the manifest editor's fields, kept out of the components so they can
 * be exercised.
 *
 * Three of them are the kind that go quietly wrong: whether an installed LilyPond satisfies a
 * requirement the user typed, what shape a `-d` option's value is, and what changing that shape
 * should do to the value already there.
 */

/** The three TOML scalar shapes a `-d` option value can take in this editor. A TOML array or table
 * is a legitimate value the manifest could hold and this editor does not model — such a value is
 * shown read-only rather than rewritten, which is the losslessness the design requires. */
export type OptionKind = 'flag' | 'number' | 'text';

export function optionKind(value: unknown): OptionKind | 'other' {
  if (typeof value === 'boolean') {
    return 'flag';
  }
  if (typeof value === 'number') {
    return 'number';
  }
  if (typeof value === 'string') {
    return 'text';
  }
  return 'other';
}

/**
 * Whether `version` satisfies the manifest's own requirement spelling.
 *
 * Deliberately conservative: this understands `newest`, an exact version and a `>=` floor — what
 * `lilytool::VersionRequirement` spells — and answers **true** for anything it does not recognise.
 * A presentation helper that guessed "unmet" for a requirement it could not parse would put a
 * warning beside a perfectly good manifest; the build decides through the real requirement type,
 * and this only warns where it is certain.
 */
export function satisfies(requirement: string, version: string): boolean {
  const spec = requirement.trim();
  if (spec === '' || spec.toLowerCase() === 'newest') {
    return true;
  }
  const floor = /^>=\s*(.+)$/u.exec(spec);
  if (floor?.[1]) {
    return compareVersions(version, floor[1].trim()) >= 0;
  }
  if (/^\d+(\.\d+)*$/u.test(spec)) {
    // An exact spelling is a prefix match, the way `2.24` names the 2.24 series.
    return version === spec || version.startsWith(`${spec}.`);
  }
  return true;
}

/** Numeric component-wise comparison. `-1`, `0` or `1`. */
export function compareVersions(a: string, b: string): number {
  const left = a.split('.').map((part) => Number.parseInt(part, 10) || 0);
  const right = b.split('.').map((part) => Number.parseInt(part, 10) || 0);
  for (let i = 0; i < Math.max(left.length, right.length); i += 1) {
    const difference = (left[i] ?? 0) - (right[i] ?? 0);
    if (difference !== 0) {
      return difference > 0 ? 1 : -1;
    }
  }
  return 0;
}

/** Re-read the same value as a different scalar shape, keeping what survives the change: switching
 * `2` from a number to a flag means `true`, and switching back means `1`, not a crash. */
export function coerce(value: unknown, kind: OptionKind): boolean | number | string {
  switch (kind) {
    case 'flag':
      return Boolean(value);
    case 'number':
      return Number(value) || 0;
    case 'text':
      return String(value);
  }
}

/** Parse a typed edit back into the scalar its kind names. An unparseable number stays `0` rather
 * than becoming `NaN`, which TOML cannot hold. */
export function parseAs(text: string, kind: OptionKind | 'other'): boolean | number | string {
  switch (kind) {
    case 'flag':
      return text.trim().toLowerCase() === 'true';
    case 'number':
      return Number.parseFloat(text) || 0;
    case 'text':
    case 'other':
    default:
      return text;
  }
}
