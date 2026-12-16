// SPDX-License-Identifier: GPL-3.0-or-later

import {
  Table as AriaTable,
  type TableProps as AriaTableProps,
  type ColumnProps,
  TableHeader,
  Column,
  TableBody,
  Row,
  Cell,
  Virtualizer,
  TableLayout,
} from 'react-aria-components';
import './Table.css';

/** `react-aria-components` re-exports `ColumnProps` but not the `ColumnSize` its width props are
 * typed as (`number | \`${number}%\` | \`${number}fr\``); deriving it from the prop itself keeps
 * this module off `react-stately`, which is a transitive dependency here, never a declared one
 * (`docs/DEPENDENCIES.md`). The floors are a narrower type than the width itself upstream: an
 * `fr` share is a share of what is left over, so it cannot also be a minimum. */
type ColumnWidth = NonNullable<ColumnProps['width']>;
type ColumnStaticWidth = NonNullable<ColumnProps['minWidth']>;

export interface TableColumn {
  id: string;
  label: string;
  /**
   * A fixed pixel width, or a `%`/`fr` share of the table's own width. `TableLayout` honours
   * `width`/`minWidth`/`maxWidth` even with no `ResizableTableContainer` around the table: with no
   * resize state in context it falls back to `TableColumnLayout.buildColumnWidths` over exactly
   * these props (`@react-stately`'s `TableLayout.update`).
   *
   * The default it falls back to is `1fr` per column with a 75px floor — an equal share for every
   * column, which is why an eight-column table used to hand a three-character severity exactly as
   * much room as a pair of grob context paths, and then let the paths wrap out of their own
   * fixed-height row (see `.lf-table__cell` in the stylesheet).
   */
  width?: ColumnWidth;
  minWidth?: ColumnStaticWidth;
  maxWidth?: ColumnStaticWidth;
  /** Draw no heading text while keeping `label` as the column's name, for a column of controls
   * whose heading would only repeat them: an empty heading names nothing to a screen reader. */
  isLabelHidden?: boolean;
  /** `end` right-aligns header and cells — for numeric columns, where a common decimal position
   * is what makes a column scannable. */
  align?: 'start' | 'end';
}

export interface TableRow {
  id: string;
  cells: Record<string, React.ReactNode>;
}

export interface TableProps extends Omit<AriaTableProps, 'children'> {
  columns: readonly TableColumn[];
  rows: readonly TableRow[];
  rowHeight?: number;
  /**
   * Whether to draw the column header. Off for a single-column list whose one column heading can
   * only ever restate the table's own accessible name — a build log's "Output" column, sitting
   * under a panel tab already saying "Output". The header row stays in the DOM and in the
   * accessibility tree either way; `false` only collapses the space it occupies, since a table with
   * no `TableHeader` at all is not a table `react-aria-components` will render.
   */
  showHeader?: boolean;
  'aria-label': string;
}

function alignClass(prefix: string, align: TableColumn['align']): string {
  return align === 'end' ? `${prefix}--end` : '';
}

/** An accessible, virtualised table. See `Table.test.tsx` for the 50,000-row proof that
 * `Virtualizer` + `TableLayout` keep the mounted DOM node count bounded regardless of `rows.length`. */
export function Table({
  columns,
  rows,
  rowHeight = 28,
  showHeader = true,
  className,
  ...props
}: TableProps): React.JSX.Element {
  return (
    <Virtualizer
      layout={TableLayout}
      layoutOptions={{ rowHeight, headingHeight: showHeader ? rowHeight : 0 }}
    >
      <AriaTable
        {...props}
        className={['lf-table', showHeader ? null : 'lf-table--headerless', className]
          .filter(Boolean)
          .join(' ')}
      >
        {/* `headingHeight`/`rowHeight` above are what the virtualizer positions every row by —
            an explicit `height` here, matched to the same value, is what keeps the CSS box
            (padding + line-height) from silently disagreeing with that math and overlapping
            the first body row onto the header (`box-sizing: border-box` on both classes below
            is what makes the padding fit inside this height rather than add to it). */}
        <TableHeader
          columns={columns}
          className="lf-table__header"
          style={{ height: showHeader ? rowHeight : 0 }}
        >
          {(column: TableColumn) => (
            <Column
              id={column.id}
              isRowHeader={column === columns[0]}
              width={column.width}
              minWidth={column.minWidth}
              maxWidth={column.maxWidth}
              className={['lf-table__column', alignClass('lf-table__column', column.align)]
                .filter(Boolean)
                .join(' ')}
            >
              <span className={column.isLabelHidden ? 'lf-visually-hidden' : 'lf-table__cell-content'}>
                {column.label}
              </span>
            </Column>
          )}
        </TableHeader>
        <TableBody items={rows} className="lf-table__body">
          {(row: TableRow) => (
            <Row id={row.id} columns={columns} className="lf-table__row" style={{ height: rowHeight }}>
              {(column: TableColumn) => {
                const value = row.cells[column.id];
                return (
                  <Cell
                    className={['lf-table__cell', alignClass('lf-table__cell', column.align)]
                      .filter(Boolean)
                      .join(' ')}
                  >
                    {/* Every row is positioned by the virtualizer at exactly `rowHeight`, so a
                        cell that outgrows it does not push the table taller — it paints over its
                        neighbours. The content wrapper is what `text-overflow: ellipsis` needs to
                        apply to (the flex cell itself cannot ellipsise an anonymous text child),
                        and `title` keeps the full value of a truncated string reachable rather
                        than merely lost. */}
                    <span
                      className="lf-table__cell-content"
                      title={typeof value === 'string' ? value : undefined}
                    >
                      {value}
                    </span>
                  </Cell>
                );
              }}
            </Row>
          )}
        </TableBody>
      </AriaTable>
    </Virtualizer>
  );
}
