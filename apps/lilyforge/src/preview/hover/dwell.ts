// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * When the pointer has *stopped* over the score — the trigger for the hover card. Kept apart
 * from the React hook that uses it so the timing rules are testable with fake timers and no DOM.
 *
 * The rules, all of them: every move further than `tolerancePx` from where the pointer last
 * settled restarts the wait and reports `onMoveAway` (hiding a card already shown); a move
 * within it is a hand's tremor and changes nothing; once the pointer has stayed put for
 * `delayMs`, `onDwell` fires once, with the point it settled at. Nothing is ever asked of the
 * backend while the pointer is moving — only `onDwell` leads to a request.
 */

/** How long the pointer has to rest before the card appears — about what native tooltips wait. */
export const DWELL_MS = 500;

/** How far, in CSS pixels, the pointer may drift while resting without counting as a move. */
export const DWELL_TOLERANCE_PX = 3;

export interface DwellPoint {
  clientX: number;
  clientY: number;
}

export interface DwellCallbacks<T extends DwellPoint> {
  onDwell: (point: T) => void;
  onMoveAway: () => void;
}

export class DwellTracker<T extends DwellPoint> {
  private anchor: T | undefined;
  private timer: ReturnType<typeof setTimeout> | undefined;

  constructor(
    private readonly callbacks: DwellCallbacks<T>,
    private readonly delayMs: number = DWELL_MS,
    private readonly tolerancePx: number = DWELL_TOLERANCE_PX,
  ) {}

  move(point: T): void {
    if (this.anchor && this.isWithinTolerance(this.anchor, point)) {
      return;
    }
    this.cancel();
    this.callbacks.onMoveAway();
    this.anchor = point;
    this.timer = setTimeout(() => {
      this.timer = undefined;
      this.callbacks.onDwell(point);
    }, this.delayMs);
  }

  /** Forget the resting point and any pending wait, without reporting anything — the caller is
   * hiding the card itself (the pointer left, a click, a scroll). The next `move` starts over. */
  cancel(): void {
    if (this.timer !== undefined) {
      clearTimeout(this.timer);
      this.timer = undefined;
    }
    this.anchor = undefined;
  }

  private isWithinTolerance(a: DwellPoint, b: DwellPoint): boolean {
    return (
      Math.abs(a.clientX - b.clientX) <= this.tolerancePx &&
      Math.abs(a.clientY - b.clientY) <= this.tolerancePx
    );
  }
}
