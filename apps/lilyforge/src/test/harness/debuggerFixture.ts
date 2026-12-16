// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Canned responses for every bridge method the six diagnostic panels query, so the harness can
 * screenshot them with something in them.
 *
 * These panels were the last surfaces in the application with no visual-regression coverage at all,
 * for a structural reason rather than an oversight: each one refuses to render until it finds an
 * *instrumented* build (`grob/mostRecentInstrumentedBuild.ts` — a history entry carrying a
 * `manifest` artifact), and then loads its own domain data over the bridge. An empty harness could
 * never get past the first gate, so every screenshot of them was of the same "no instrumented build
 * yet" empty state, and their interiors were never looked at.
 *
 * Presentation inputs only: canned bridge *responses*, never a claim that the
 * domain would produce exactly these values. What they are shaped for is coverage of the
 * presentation cases that matter — several severities, a partial-evidence completeness alongside a
 * complete one, values present and absent in the same column, and strings long enough to have to
 * truncate somewhere.
 */

import type {
  grobQueryResult,
  projectMetadataResult,
  traceCollisionsResult,
  traceExplainResult,
  tracePlatformCapabilityResult,
  traceSpacingResult,
} from '@lilyforge/lilybridge-client';

type GrobIdDto = grobQueryResult.GrobIdDto;

/** Every grob id in these fixtures, from the four fields that actually distinguish one. */
function grobId(type: string, contextPath: string[], numer: number, ordinal: number): GrobIdDto {
  return {
    'grob-type': type,
    'context-path': contextPath,
    moment: { main: { numer, denom: 4 }, grace: { numer: 0, denom: 1 } },
    ordinal,
  };
}

const UP = ['Score', 'PianoStaff', 'Staff:up', 'Voice:one'];
const DOWN = ['Score', 'PianoStaff', 'Staff:down', 'Voice:one'];

// ---------------------------------------------------------------------------------------------
// Collisions

function collision(
  severity: traceCollisionsResult.CollisionSeverityDto,
  kind: traceCollisionsResult.CollisionDto['kind'],
  contact: traceCollisionsResult.CollisionDto['contact'],
  penetration: number,
  completeness: traceCollisionsResult.CollisionDto['completeness'],
  participants: readonly [GrobIdDto, GrobIdDto],
  responsible?: GrobIdDto,
): traceCollisionsResult.CollisionDto {
  return {
    severity,
    kind,
    contact,
    penetration,
    interval: { start: 0.8, end: 1.4 },
    // Two participants, always: the Participants and Responsible columns are the widest in the
    // findings table and the ones whose long grob labels decide how the whole table lays out, so a
    // fixture that left them empty would prove nothing about the layout that matters.
    participants: [...participants],
    responsible,
    evidence: [],
    completeness,
  };
}

export const COLLISIONS: traceCollisionsResult.CollisionsResultDto = {
  collisions: [
    collision(
      'high', { kind: 'note-accidental' }, 'collision', -0.42, { kind: 'complete' },
      [grobId('Accidental', UP, 2, 0), grobId('NoteHead', UP, 2, 0)],
      grobId('Accidental', UP, 2, 0),
    ),
    collision(
      'medium', { kind: 'articulation-curve' }, 'contact', -0.11, { kind: 'complete' },
      [grobId('Script', UP, 1, 0), grobId('Slur', UP, 0, 0)],
      grobId('Slur', UP, 0, 0),
    ),
    // A partial result beside complete ones: the evidence vocabulary's whole point is that a
    // finding can be honest about what it could not see, and that state had never been rendered.
    // This one also has no responsible participant, which is its own presentation case.
    collision(
      'low', { kind: 'text-staff' }, 'proximity', 0.06,
      {
        kind: 'partial',
        gaps: [{ capability: 'skyline-probe', reason: 'this LilyPond build exposes no skyline data' }],
      },
      [grobId('TextScript', DOWN, 1, 0), grobId('StaffSymbol', DOWN, 0, 0)],
    ),
    collision(
      'info', { kind: 'note-stem' }, 'proximity', 0.31, { kind: 'complete' },
      [grobId('NoteHead', DOWN, 0, 0), grobId('Stem', DOWN, 0, 0)],
      grobId('Stem', DOWN, 0, 0),
    ),
  ],
};

// ---------------------------------------------------------------------------------------------
// Spacing

function column(
  kind: traceSpacingResult.ColumnSpacingDto['kind'],
  numer: number,
  ideal: number | null,
  minimum: number | null,
  actual: number | null,
): traceSpacingResult.ColumnSpacingDto {
  return {
    kind,
    column: grobId('PaperColumn', ['Score'], numer, numer),
    attached: [grobId('NoteHead', UP, numer, 0)],
    'ideal-distance': ideal,
    'minimum-distance': minimum,
    'actual-distance': actual,
  };
}

export const SPACING: traceSpacingResult.SpacingResultDto = {
  analysis: {
    classification: 'compressed',
    system: 1,
    completeness: { kind: 'complete' },
    columns: [
      column('musical', 0, 12.4, 8.2, 9.1),
      column('non-musical', 1, 4.8, 3.5, 3.5),
      column('musical', 2, 12.4, 8.2, 8.4),
      // Absent measurements alongside present ones: a numeric column has to stay scannable when
      // some of its cells have no value, which is exactly when a table tends to fall apart.
      column('musical', 3, null, null, 7.9),
      column('non-musical', 4, 4.8, 3.5, null),
    ],
  },
};

// ---------------------------------------------------------------------------------------------
// Explanation

export const EXPLANATION: traceExplainResult.ExplainResultDto = {
  explanation: {
    narrative:
      'The accidental on the second beat overlaps the note head it belongs to because the ' +
      'column it sits in was compressed past its minimum distance to fit the system onto one line.',
    completeness: {
      kind: 'partial',
      gaps: [{ capability: 'skyline-probe', reason: 'this LilyPond build exposes no skyline data' }],
    },
    claims: [
      {
        'rule-id': 'spacing.column-compressed',
        predicate: 'was compressed below its minimum distance',
        subject: { kind: 'grob', grob: grobId('PaperColumn', ['Score'], 2, 2) },
        object: { kind: 'number', value: 8.4 },
        evidence: [],
      },
      {
        'rule-id': 'collision.accidental-overlaps-head',
        predicate: 'overlaps',
        subject: {
          kind: 'pair',
          left: grobId('Accidental', UP, 2, 0),
          right: grobId('NoteHead', UP, 2, 0),
        },
        object: { kind: 'tag', value: 'horizontal' },
        evidence: [],
      },
      {
        'rule-id': 'layout.system-count',
        predicate: 'placed the music on',
        subject: { kind: 'build' },
        object: { kind: 'text', value: '1 system' },
        evidence: [],
      },
    ],
    remedies: [
      {
        condition: 'if the compression is acceptable elsewhere in the piece',
        action: { kind: 'adjust-property', property: 'SpacingSpanner.base-shortest-duration' },
        risk: 'medium',
        documentation: {
          url: 'https://lilypond.org/doc/v2.24/Documentation/notation/horizontal-spacing',
          'lilypond-line': 'Horizontal spacing',
        },
      },
      {
        condition: 'if this system may break onto a second line',
        action: { kind: 'change-break-permission' },
        risk: 'low',
      },
      {
        condition: 'to move only this accidental',
        action: { kind: 'request-override-proposal', property: 'Accidental.X-offset' },
        risk: 'high',
      },
    ],
    documentation: [
      {
        url: 'https://lilypond.org/doc/v2.24/Documentation/notation/collision-resolution',
        'lilypond-line': 'Collision resolution',
      },
    ],
  },
};

// ---------------------------------------------------------------------------------------------
// Grob Inspector

function grob(
  kind: string,
  contextPath: string[],
  numer: number,
  ordinal: number,
  interfaces: string[],
  causeEngraver: string,
): grobQueryResult.GrobSummaryDto {
  return {
    kind,
    id: grobId(kind, contextPath, numer, ordinal),
    interfaces,
    page: 1,
    system: 1,
    'cause-engraver': causeEngraver,
  };
}

export const GROBS: grobQueryResult.GrobQueryResultDto = {
  grobs: [
    grob('NoteHead', UP, 0, 0, ['grob-interface', 'note-head-interface', 'rhythmic-head-interface'], 'Note_heads_engraver'),
    grob('Accidental', UP, 2, 0, ['grob-interface', 'accidental-interface', 'font-interface'], 'Accidental_engraver'),
    grob('Stem', UP, 0, 0, ['grob-interface', 'stem-interface'], 'Stem_engraver'),
    grob('Slur', UP, 0, 0, ['grob-interface', 'slur-interface', 'spanner-interface'], 'Slur_engraver'),
    grob('NoteHead', DOWN, 0, 0, ['grob-interface', 'note-head-interface', 'rhythmic-head-interface'], 'Note_heads_engraver'),
    grob('Clef', DOWN, 0, 0, ['grob-interface', 'clef-interface', 'break-aligned-interface'], 'Clef_engraver'),
    grob('TimeSignature', ['Score', 'PianoStaff', 'Staff:up'], 0, 0, ['grob-interface', 'time-signature-interface'], 'Time_signature_engraver'),
    grob('BarLine', ['Score'], 3, 0, ['grob-interface', 'bar-line-interface', 'break-aligned-interface'], 'Bar_engraver'),
  ],
};

// ---------------------------------------------------------------------------------------------
// Metadata Explorer

export const METADATA: projectMetadataResult.ProjectMetadataResultDto = {
  metadata: {
    'file-assignments': [
      { name: 'rightHand', value: '\\relative c\'\' { … }' },
      { name: 'leftHand', value: '\\relative c { … }' },
    ],
    books: [
      {
        header: [
          { name: 'title', value: 'Sechs Klavierstücke' },
          { name: 'composer', value: 'Johannes Brahms' },
          { name: 'opus', value: 'Op. 118' },
        ],
        paper: [{ name: 'top-margin', value: '15\\mm' }],
        layout: [{ name: 'indent', value: '0\\mm' }],
        scores: [
          {
            header: [{ name: 'piece', value: 'II. Intermezzo in A major' }],
            paper: [],
            layout: [{ name: 'ragged-last', value: '##f' }],
          },
        ],
        'book-parts': [],
      },
    ],
    'top-level-scores': [
      {
        header: [{ name: 'piece', value: 'II. Intermezzo in A major' }],
        paper: [],
        layout: [{ name: 'ragged-last', value: '##f' }],
      },
    ],
  },
};

// ---------------------------------------------------------------------------------------------
// Scheme Console

export const PLATFORM_CAPABILITY: tracePlatformCapabilityResult.PlatformCapabilityDto = {
  os: 'macos',
  summary: 'Scheme evaluation runs in a sandboxed LilyPond process with no filesystem write access.',
  // Not empty: with no mechanisms the panel renders a table header over nothing at all, which is
  // both the least useful thing it can show and a layout nobody had ever looked at. One row with a
  // caveat and one without also covers the `real-boundary` distinction the column exists for.
  mechanisms: [
    {
      mechanism: 'sandbox-exec',
      stops: 'filesystem writes outside the build directory',
      'enforced-on': 'the LilyPond child process',
      'real-boundary': true,
    },
    {
      mechanism: 'wall-clock timeout',
      stops: 'expressions that never return',
      'enforced-on': 'the evaluating thread',
      'real-boundary': false,
      caveat: 'a Scheme expression can still consume the whole timeout before being cut off',
    },
  ],
};
