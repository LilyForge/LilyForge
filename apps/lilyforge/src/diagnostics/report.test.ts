// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { buildDiagnosticReport, redactPaths, systemSummary, type DiagnosticInputs } from './report.js';

const NOW = Date.UTC(2026, 10, 22, 12, 0, 0);

function inputs(overrides: Partial<DiagnosticInputs> = {}): DiagnosticInputs {
  return {
    system: {
      ok: true,
      value: {
        version: '0.9.0-beta.1',
        commit: '0123456789abcdef0123',
        source: 'clean',
        profile: 'release',
        target: 'aarch64-apple-darwin',
        os: 'macos',
        arch: 'aarch64',
        webview: '17619',
      },
    },
    toolchains: {
      ok: true,
      value: {
        toolchains: [
          {
            toolchain: {
              version: '2.26.0',
              binary: '/Users/someone/lilypond/bin/lilypond',
              'discovered-via': 'path',
            },
            'is-discovery-default': true,
            registered: false,
            'bound-at': [],
          },
        ],
        rejected: [],
        'minimum-supported-version': '2.24.0',
      },
    } as unknown as DiagnosticInputs['toolchains'],
    settings: {
      ok: true,
      value: { origins: [{ key: 'editor.font-size', layer: 'user' }], value: {} },
    } as unknown as DiagnosticInputs['settings'],
    recovery: { ok: false, reason: 'no bridge connection' },
    problems: [
      {
        id: '1',
        level: 'error',
        title: 'Build failed',
        message: 'in C:\\Users\\someone\\Scores\\score.ly',
        detail: 'lilypond exited 1\nat /home/someone/project/main.ly',
        createdAt: NOW,
      },
    ],
    log: [{ at: NOW, level: 'warn', area: 'bridge', message: 'slow reply' }],
    ...overrides,
  };
}

describe('diagnostic report', () => {
  it('shortens every absolute path to its last component by default', () => {
    const report = buildDiagnosticReport(inputs(), { includePaths: false, now: NOW });
    expect(report).not.toContain('someone');
    expect(report).toContain('…/lilypond');
    expect(report).toContain('…\\score.ly');
    expect(report).toContain('…/main.ly');
  });

  it('keeps full paths only when the user asks for them', () => {
    const report = buildDiagnosticReport(inputs(), { includePaths: true, now: NOW });
    expect(report).toContain('/Users/someone/lilypond/bin/lilypond');
  });

  it('names a setting that was changed but never its value', () => {
    const report = buildDiagnosticReport(inputs(), { includePaths: false, now: NOW });
    expect(report).toContain('- editor.font-size (user)');
  });

  it('says when a source could not be read instead of leaving it out', () => {
    const report = buildDiagnosticReport(inputs(), { includePaths: false, now: NOW });
    expect(report).toContain('## Recovery\n\nUnavailable: no bridge connection');
  });

  it('carries the build identity and the recent problems', () => {
    const report = buildDiagnosticReport(inputs(), { includePaths: false, now: NOW });
    expect(report).toContain('LilyForge 0.9.0-beta.1 (0123456789ab, clean, release, aarch64-apple-darwin)');
    expect(report).toContain('error: Build failed');
    expect(report).toContain('warn [bridge] slow reply');
  });

  it.each([
    ['a Windows path as LilyForge spells it', 'at C:/Users/someone/Scores/a.ly', 'at …/a.ly'],
    ['a Windows path', 'at C:\\Users\\someone\\Scores\\a.ly', 'at …\\a.ly'],
    ['an escaped Windows path', '"C:\\\\Users\\\\someone\\\\a.ly"', '"…\\a.ly"'],
    ['an extended-length Windows path', 'at \\\\?\\C:\\Users\\someone\\a.ly', 'at …\\a.ly'],
    ['a network path', 'at \\\\nas\\someone\\a.ly', 'at …\\a.ly'],
    ['a file URI', 'see file:///Users/someone/My%20Scores/a.ly', 'see …/a.ly'],
    ['a Windows file URI', 'see file:///C:/Users/someone/a.ly', 'see …/a.ly'],
    ['folders with spaces', 'cannot read /Users/someone/My Scores/Opus 1/a.ly: denied', 'cannot read …/a.ly: denied'],
    ['a user name with a space', 'at C:/Users/someone else/Scores/a.ly', 'at …/a.ly'],
    ['a folder with an apostrophe', "at /home/someone/Anna's Scores/a.ly", 'at …/a.ly'],
    ['two paths in one message', 'moved /Users/someone/a.ly to /Users/someone/b.ly', 'moved …/a.ly to …/b.ly'],
    ['the home folder itself', 'cannot open /home/someone: denied', 'cannot open …: denied'],
    ['a home folder with a space', 'cannot open C:/Users/someone else', 'cannot open …'],
    ['a home folder before another path', 'from /Users/someone to /tmp/x/a.ly', 'from … to …/a.ly'],
  ])('shortens %s', (_what, text, expected) => {
    expect(redactPaths(text)).toBe(expected);
  });

  it('leaves URLs and relative paths alone', () => {
    expect(redactPaths('see https://lilypond.org/doc/v2.26 and crates/lilycore/src')).toBe(
      'see https://lilypond.org/doc/v2.26 and crates/lilycore/src',
    );
    for (const text of ['\\time 3/4 and either/or', 'ratio 1 / 2', 'stopped at 12:30', 'a / b / c']) {
      expect(redactPaths(text)).toBe(text);
    }
  });

  it('summarises the build, the platform and the default LilyPond', () => {
    expect(systemSummary(inputs())).toBe(
      'LilyForge 0.9.0-beta.1 (0123456789ab, release, aarch64-apple-darwin)\n' +
        'Platform: macos aarch64, webview 17619\nLilyPond 2.26.0',
    );
  });
});
