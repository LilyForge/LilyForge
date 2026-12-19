// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The opening system of the score a template writes, drawn small: its staves, and the bracket or
 * brace LilyPond prints for its `StaffGroup`, `ChoirStaff` or `PianoStaff`. The shapes follow
 * `crates/lilyproject/templates/<id>/score.ly`; a template not listed here gets no drawing rather
 * than a wrong one.
 */

const WIDTH = 72;
const HEIGHT = 56;
const LEFT = 16.5;
const STAFF_WIDTH = 44;

interface Delimiter {
  kind: 'bracket' | 'brace';
  from: number;
  to: number;
}

interface System {
  staves: number;
  delimiters?: readonly Delimiter[];
  /** Chord symbols above the staff and a line of words below it. */
  leadSheet?: boolean;
}

const SYSTEMS: Readonly<Record<string, System>> = {
  solo: { staves: 1 },
  piano: { staves: 2, delimiters: [{ kind: 'brace', from: 0, to: 1 }] },
  quartet: { staves: 4, delimiters: [{ kind: 'bracket', from: 0, to: 3 }] },
  satb: { staves: 4, delimiters: [{ kind: 'bracket', from: 0, to: 1 }, { kind: 'brace', from: 2, to: 3 }] },
  leadsheet: { staves: 1, leadSheet: true },
  orchestral: { staves: 2, delimiters: [{ kind: 'bracket', from: 0, to: 1 }] },
};

function bracketPath(x: number, top: number, bottom: number): string {
  return `M${String(x + 3)} ${String(top - 3)}q-1 1.5 -3 1.5V${String(bottom + 1.5)}q2 0 3 1.5`;
}

function bracePath(x: number, top: number, bottom: number): string {
  const middle = (top + bottom) / 2;
  const reach = (bottom - top) / 4;
  return `M${String(x + 2)} ${String(top)}c-4 ${String(reach)} 1 ${String(reach)} -3 ${String(middle - top)}`
    + `c4 ${String(reach)} -1 ${String(reach)} 3 ${String(bottom - middle)}`;
}

export function TemplateThumbnail({ templateId }: { templateId: string }): React.JSX.Element {
  const system = SYSTEMS[templateId];
  if (!system) {
    return <span className="lf-new-project-wizard__thumb" aria-hidden="true" />;
  }
  const { staves, delimiters = [], leadSheet = false } = system;
  // Two whole pixels between lines, each centred on a pixel: anything else turns a staff into a
  // grey bar on a display without subpixels to spare.
  const line = 2;
  const staffHeight = line * 4;
  const pitch = staves > 2 ? 13 : 17;
  const top = Math.floor((HEIGHT - (staffHeight + pitch * (staves - 1))) / 2) + 0.5;
  const topOf = (staff: number): number => top + staff * pitch;
  const bottomOf = (staff: number): number => topOf(staff) + staffHeight;
  const lines = Array.from({ length: staves }, (_, staff) =>
    [0, 1, 2, 3, 4].map((index) => `M${String(LEFT)} ${String(topOf(staff) + index * line)}h${String(STAFF_WIDTH)}`).join(''),
  ).join('');
  // A bar line runs through a group's staves and stops between groups, as LilyPond draws it.
  const spans = delimiters.length > 0 ? delimiters : [{ from: 0, to: staves - 1 }];
  const bars = spans
    .flatMap(({ from, to }) => [LEFT + STAFF_WIDTH / 2, LEFT + STAFF_WIDTH]
      .map((x) => `M${String(x)} ${String(topOf(from))}V${String(bottomOf(to))}`))
    .join('');

  return (
    <span className="lf-new-project-wizard__thumb" aria-hidden="true">
      <svg width={WIDTH} height={HEIGHT} viewBox={`0 0 ${String(WIDTH)} ${String(HEIGHT)}`} fill="none" stroke="currentColor">
        <path d={lines} strokeWidth="0.6" />
        <path d={bars} strokeWidth="0.75" />
        {staves > 1 ? <path d={`M${String(LEFT)} ${String(top)}V${String(bottomOf(staves - 1))}`} strokeWidth="0.75" /> : null}
        {delimiters.map(({ kind, from, to }) => (
          <path
            key={from}
            d={(kind === 'brace' ? bracePath : bracketPath)(LEFT - 4, topOf(from), bottomOf(to))}
            strokeWidth={kind === 'brace' ? 1 : 1.5}
          />
        ))}
        {leadSheet ? (
          <>
            <g fill="currentColor" stroke="none" fontSize="7">
              <text x={LEFT} y={top - 4}>C</text>
              <text x={LEFT + STAFF_WIDTH / 2 + 2} y={top - 4}>F</text>
            </g>
            <path d={`M${String(LEFT)} ${String(top + staffHeight + 6)}h${String(STAFF_WIDTH)}`} strokeDasharray="7 3" />
          </>
        ) : null}
      </svg>
    </span>
  );
}
