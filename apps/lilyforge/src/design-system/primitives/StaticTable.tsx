// SPDX-License-Identifier: GPL-3.0-or-later

import type { TableColumn, TableRow } from './Table.js';
import './StaticTable.css';

export interface StaticTableProps {
  columns: readonly TableColumn[];
  rows: readonly TableRow[];
  'aria-label': string;
}

/** A plain, non-virtualised table for a small, static dataset whose cells hold wrapped
 * multi-line prose — {@link Table}'s virtualizer positions every row at a fixed, JS-computed
 * offset (`rowHeight`), which cannot grow to fit a cell's actual wrapped content and instead
 * lets it overflow into the next row's space. A native `<table>` has no such row, since the
 * browser's own table layout sizes each row to its tallest cell — the right trade for content
 * that will never be large enough to need virtualisation's bounded-DOM-size benefit in the
 * first place (`debugger/scheme-console/SchemeConsolePanel.tsx`'s platform-isolation matrix,
 * a fixed handful of rows, is this primitive's first caller). */
export function StaticTable({ columns, rows, 'aria-label': ariaLabel }: StaticTableProps): React.JSX.Element {
  return (
    <table className="lf-static-table" aria-label={ariaLabel}>
      <thead>
        <tr>
          {columns.map((column) => (
            <th key={column.id} className="lf-static-table__column" scope="col">
              {column.label}
            </th>
          ))}
        </tr>
      </thead>
      <tbody>
        {rows.map((row) => (
          <tr key={row.id} className="lf-static-table__row">
            {columns.map((column) => (
              <td key={column.id} className="lf-static-table__cell">
                {row.cells[column.id]}
              </td>
            ))}
          </tr>
        ))}
      </tbody>
    </table>
  );
}
