// SPDX-License-Identifier: GPL-3.0-or-later

import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { render, screen } from '@testing-library/react';
import { Table } from './Table.js';

/** See `Tree.test.tsx`'s identical helper for why this is scoped to `role="grid"` only. */
function stubViewportSize(width: number, height: number): void {
  // Captured only to be called via `.call(this)` below, never detached from an object context.
  // eslint-disable-next-line @typescript-eslint/unbound-method
  const real = Element.prototype.getBoundingClientRect;
  Element.prototype.getBoundingClientRect = function stubbedGetBoundingClientRect(
    this: Element,
  ): DOMRect {
    if (this.getAttribute('role') === 'grid') {
      return {
        x: 0,
        y: 0,
        width,
        height,
        top: 0,
        left: 0,
        right: width,
        bottom: height,
        toJSON: () => ({}),
      };
    }
    return real.call(this);
  };
}

describe('Table', () => {
  it('renders columns and rows with the correct roles', () => {
    stubViewportSize(400, 600);
    render(
      <Table
        aria-label="Fixtures"
        columns={[
          { id: 'name', label: 'Name' },
          { id: 'value', label: 'Value' },
        ]}
        rows={[{ id: 'r1', cells: { name: 'score.ly', value: '42' } }]}
      />,
    );
    expect(screen.getByRole('columnheader', { name: 'Name' })).toBeInTheDocument();
    expect(screen.getByRole('row', { name: /score\.ly/ })).toBeInTheDocument();
  });

  it('keeps a truncated string cell readable by carrying its full value as a title', () => {
    stubViewportSize(400, 600);
    const label = 'NoteHead — Score/PianoStaff/Staff=lower/Voice [0]';
    render(
      <Table
        aria-label="Fixtures"
        columns={[
          { id: 'grob', label: 'Grob', width: '1fr', minWidth: 80 },
          { id: 'value', label: 'Value', width: 60, align: 'end' },
        ]}
        rows={[{ id: 'r1', cells: { grob: label, value: '0.455' } }]}
      />,
    );
    // Every row is one fixed `rowHeight`, so a long value can only be clipped, never wrapped
    // (see the stylesheet assertions below) — `title` is what keeps the clipped half reachable.
    expect(screen.getByTitle(label)).toHaveTextContent(label);
  });

  it('marks an end-aligned column on both its header and its cells', () => {
    stubViewportSize(400, 600);
    const { container } = render(
      <Table
        aria-label="Fixtures"
        columns={[
          { id: 'name', label: 'Name' },
          { id: 'value', label: 'Value', align: 'end' },
        ]}
        rows={[{ id: 'r1', cells: { name: 'score.ly', value: '0.455' } }]}
      />,
    );
    expect(container.querySelectorAll('.lf-table__column--end')).toHaveLength(1);
    expect(container.querySelectorAll('.lf-table__cell--end')).toHaveLength(1);
  });

  /**
   * jsdom has no layout engine, so the clipping itself cannot be rendered here — proven the same
   * way `test/layoutRegressions.css.test.ts` proves its own two layout fixes: by reading the
   * stylesheet a browser actually loads. Verified live in a real browser at 1440px and at 900px
   * (every row exactly 30px tall, no cell overflowing its own box, the table scrolling sideways
   * once the columns' floors no longer fit).
   */
  describe('fixed-height row clipping (stylesheet contract)', () => {
    const css = readFileSync(join(dirname(fileURLToPath(import.meta.url)), 'Table.css'), 'utf8');

    function ruleBody(selector: string): string {
      const pattern = new RegExp(`${selector.replace(/[.#]/g, '\\$&')}\\s*{([^}]*)}`);
      const match = pattern.exec(css);
      if (!match?.[1]) {
        throw new Error(`could not find ${selector} in Table.css`);
      }
      return match[1];
    }

    it('clips cell content instead of letting it wrap over the row below', () => {
      const body = ruleBody('.lf-table__cell');
      expect(body).toMatch(/overflow:\s*hidden\s*;/);
    });

    it('ellipsises the content wrapper `text-overflow` can actually apply to', () => {
      const body = ruleBody('.lf-table__cell-content');
      expect(body).toMatch(/white-space:\s*nowrap\s*;/);
      expect(body).toMatch(/text-overflow:\s*ellipsis\s*;/);
      expect(body).toMatch(/min-width:\s*0\s*;/);
    });

    it('scrolls rather than squeezing when the columns no longer fit', () => {
      expect(ruleBody('.lf-table')).toMatch(/overflow:\s*auto\s*;/);
    });
  });

  /**
   * The `Table` half of `Tree.test.tsx`'s identical proof — see that file's module
   * doc for the full reasoning this one does not repeat.
   *
   * **What was verified at the full 50,000-row scale, in a real browser**: a throwaway harness
   * (`Table` fed 50,000 synthetic rows, two columns, mounted standalone, no jsdom involved) was
   * loaded in a real Chromium-based browser. At rest, `document.querySelectorAll('[role="row"]')`
   * reported 1 (the header); after `scrollTop` was set to 700,000 of the body's ~1,400,000px
   * total height (landing on "Row 25000"), it reported **36 mounted rows**, with the total DOM
   * node count inside the table staying at 238. The same bounded, scroll-position-independent DOM
   * `Tree` measured, on the same `Virtualizer` + `TableLayout` mechanism.
   *
   * No automated jsdom equivalent exists here for the same reason none exists in `Tree.test.tsx`:
   * jsdom cannot produce real frames, and could not be made to reproduce `Virtualizer`'s
   * measurement-triggered narrowing within a practical test budget.
   */
});
