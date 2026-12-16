// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * A representative *populated* workbench, for `scenarios.ts`'s `project` scenario.
 *
 * Every visual-regression scenario before this one screenshotted an application with nothing in
 * it: no project, no files, no tabs, no build. That made the suite blind to exactly the surfaces
 * a user spends their day in — the file tree, the editor's chrome, a problems list, a build log —
 * and those surfaces were consequently the ones that had never been looked at as a whole. The
 * fixtures here are shaped so each of those surfaces has to render something real: a tree deep
 * enough to need indent guides, filenames long enough to need truncation, files in several
 * roles and VCS states, and a build that finished with both an error and a warning.
 *
 * Presentation inputs only — these are canned bridge *responses*, never a claim
 * that the domain would produce exactly these values.
 */

import type {
  buildQueue,
  projectFileChanged,
  projectSession,
} from '@lilyforge/lilybridge-client';

type ProjectFileDto = projectFileChanged.ProjectFileDto;

const ROOT = '/Users/composer/Scores/brahms-op118';

export const PROJECT: projectSession.ProjectSummaryDto = {
  name: 'brahms-op118',
  root: ROOT,
  'output-dir': `${ROOT}/out`,
  'manifest-origin': 'real',
  'entry-points': [
    { default: true, name: 'Intermezzo in A major', origin: 'declared', path: 'intermezzo-a.ly', rank: 0 },
  ],
  vcs: { available: true, branch: 'engraving-pass', dirty: true, head: '4f1c9ab' },
};

function file(
  path: string,
  role: ProjectFileDto['role'],
  extra: Partial<ProjectFileDto> = {},
): ProjectFileDto {
  return {
    path,
    role,
    'is-entry-point': false,
    'is-included': false,
    ...extra,
  };
}

/**
 * Deliberately awkward in three ways the empty tree could never exercise: three levels of nesting,
 * a filename long enough to be truncated in a 260px sidebar, and every VCS state the decoration
 * vocabulary knows.
 */
export const FILES: readonly ProjectFileDto[] = [
  file('intermezzo-a.ly', 'score', { 'is-entry-point': true, 'vcs-status': 'modified' }),
  file('ballade-g-minor.ly', 'score', { 'is-entry-point': true }),
  file('romanze-f.ly', 'score', { 'vcs-status': 'untracked' }),
  file('include/global-layout.ily', 'included', { 'is-included': true, 'vcs-status': 'staged' }),
  file('include/paper-defaults.ily', 'included', { 'is-included': true }),
  file('include/articulation-overrides-and-tweaks.ily', 'included', {
    'is-included': true,
    'vcs-status': 'modified',
  }),
  file('parts/piano/right-hand.ily', 'included', { 'is-included': true }),
  file('parts/piano/left-hand.ily', 'included', { 'is-included': true, 'vcs-status': 'conflicted' }),
  file('parts/piano/dynamics.ily', 'included', { 'is-included': true }),
  file('notes/editorial-notes.md', 'asset'),
  file('out/intermezzo-a.pdf', 'output'),
];

const INVOCATION: buildQueue.InvocationDto = {
  binary: '/opt/homebrew/bin/lilypond',
  argv: ['--pdf', '-dno-point-and-click', 'intermezzo-a.ly'],
  cwd: ROOT,
  locale: 'C',
  'locale-confirmed': true,
};

function diagnostic(
  severity: buildQueue.DiagnosticDto['severity'],
  path: string,
  line: number,
  code: string,
  message: string,
): buildQueue.DiagnosticDto {
  return {
    severity,
    code,
    message,
    source: { LilyBuild: { lilypond_version: '2.24.4' } },
    primary: {
      uri: `file://${ROOT}/${path}`,
      range: {
        start: { line, character: 4 },
        end: { line, character: 18 },
      },
    },
    related: [],
    fixes: [],
    tags: [],
  };
}

/** One finished build carrying both an error and warnings — the Problems panel's grouping, the
 * severity vocabulary and the Output panel's log rendering all need more than one row to say
 * anything about how they look. */
export const HISTORY: readonly buildQueue.BuildHistoryEntryDto[] = [
  {
    id: 'build-8f21',
    // The build-target identity every target-scoped surface keys on: the
    // preview's per-target session slot, history filtering, the status bar's active-target item.
    'target-id': 'score.ly::default',
    'entry-name': 'Full score',
    profile: 'default',
    toolchain: {
      binary: '/opt/homebrew/bin/lilypond',
      version: '2.24.4',
      'is-fallback': false,
      'had-unresolved-binding': false,
    },
    'started-at': 1_755_700_000_000,
    'duration-ms': 3_412,
    outcome: {
      status: { status: 'failed' },
      'exit-code': 1,
      'lilypond-version': '2.24.4',
      'locale-understood': true,
      invocation: INVOCATION,
      'failed-files': ['parts/piano/left-hand.ily'],
      // A `manifest` artifact is what `grob/mostRecentInstrumentedBuild.ts` looks for to decide a
      // build was instrumented, and therefore what every diagnostic panel gates its whole interior
      // on. It sits on this entry — the one that also carries the diagnostics — so the Problems
      // list and the debugger panels describe the same build rather than two different ones.
      artifacts: [
        { id: 'trace-8f21', kind: { kind: 'manifest' }, format: 'json', size: 48_213 },
      ],
      phases: [
        { phase: { phase: 'starting' }, 'elapsed-ms': 12 },
        { phase: { phase: 'parsing' }, 'elapsed-ms': 240 },
        { phase: { phase: 'interpreting' }, 'elapsed-ms': 1_180 },
        { phase: { phase: 'preprocessing' }, 'elapsed-ms': 2_050 },
      ],
      diagnostics: [
        diagnostic('error', 'parts/piano/left-hand.ily', 41, 'E0142', 'unexpected ), expecting \\}'),
        diagnostic('warning', 'intermezzo-a.ly', 17, 'W0031', 'barcheck failed at 12/4'),
        diagnostic('warning', 'include/global-layout.ily', 8, 'W0104', 'cannot find font "Emmentaler-13", using "Emmentaler"'),
        diagnostic('information', 'intermezzo-a.ly', 63, 'I0007', 'this \\override is shadowed by a later \\tweak on the same grob'),
      ],
      log: [
        'GNU LilyPond 2.24.4 (running Guile 2.2)',
        'Processing `intermezzo-a.ly\'',
        'Parsing...',
        'Interpreting music...',
        'intermezzo-a.ly:18:5: warning: barcheck failed at: 12/4',
        'Preprocessing graphical objects...',
        'parts/piano/left-hand.ily:42:5: error: unexpected ), expecting \\}',
        'fatal error: failed files: "parts/piano/left-hand.ily"',
      ].join('\n'),
    },
  },
];

/** A representative `.ly` source for the editor, chosen to exercise the Monarch grammar's whole
 * token set — comments, strings, numbers, keywords, variables and delimiters — rather than a
 * single line that would leave most syntax colours unproven. */
export const SOURCE = `\\version "2.24.4"

% Brahms, Op. 118 No. 2 — Intermezzo in A major
\\include "include/global-layout.ily"

rightHand = \\relative c'' {
  \\key a \\major
  \\time 3/4
  \\tempo "Andante teneramente" 4 = 66
  cis4( b8 a b cis |
  e4 d8 cis d e |
  a,2.) |
}

leftHand = \\relative c {
  \\clef bass
  \\key a \\major
  <a e' a>2. |
  <e b' e>2. |
}

\\score {
  \\new PianoStaff <<
    \\new Staff = "up" \\rightHand
    \\new Staff = "down" \\leftHand
  >>
  \\layout { }
}
`;

/** The second open tab: short, and different enough from `SOURCE` that a screenshot shows two
 * distinguishable documents rather than the same file twice. */
export const GLOBAL_LAYOUT_SOURCE = `\\version "2.24.4"

\\layout {
  indent = 0\\mm
  ragged-last = ##f
  \\context {
    \\Score
    \\override SpacingSpanner.uniform-stretching = ##t
  }
}
`;
