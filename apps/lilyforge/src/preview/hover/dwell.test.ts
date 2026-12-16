// SPDX-License-Identifier: GPL-3.0-or-later

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DWELL_MS, DwellTracker } from './dwell.js';

describe('DwellTracker', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  function tracker() {
    const onDwell = vi.fn();
    const onMoveAway = vi.fn();
    return { dwell: new DwellTracker({ onDwell, onMoveAway }), onDwell, onMoveAway };
  }

  it('fires once the pointer has rested for the full delay, with the point it rested at', () => {
    const { dwell, onDwell } = tracker();
    dwell.move({ clientX: 10, clientY: 20 });

    vi.advanceTimersByTime(DWELL_MS - 1);
    expect(onDwell).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(onDwell).toHaveBeenCalledExactlyOnceWith({ clientX: 10, clientY: 20 });
  });

  it('restarts the wait on a real move, so a pointer in motion never fires', () => {
    const { dwell, onDwell } = tracker();
    for (let step = 0; step < 10; step += 1) {
      dwell.move({ clientX: step * 10, clientY: 0 });
      vi.advanceTimersByTime(DWELL_MS - 100);
    }
    expect(onDwell).not.toHaveBeenCalled();

    vi.advanceTimersByTime(100);
    expect(onDwell).toHaveBeenCalledExactlyOnceWith({ clientX: 90, clientY: 0 });
  });

  it('ignores a tremor within the tolerance, both before and after firing', () => {
    const { dwell, onDwell, onMoveAway } = tracker();
    dwell.move({ clientX: 10, clientY: 10 });
    onMoveAway.mockClear();

    vi.advanceTimersByTime(DWELL_MS / 2);
    dwell.move({ clientX: 12, clientY: 8 });
    vi.advanceTimersByTime(DWELL_MS / 2);
    expect(onDwell).toHaveBeenCalledTimes(1);

    dwell.move({ clientX: 13, clientY: 13 });
    expect(onMoveAway).not.toHaveBeenCalled();
  });

  it('reports a move away from where the pointer rested', () => {
    const { dwell, onMoveAway } = tracker();
    dwell.move({ clientX: 10, clientY: 10 });
    vi.advanceTimersByTime(DWELL_MS);
    onMoveAway.mockClear();

    dwell.move({ clientX: 30, clientY: 10 });
    expect(onMoveAway).toHaveBeenCalledTimes(1);
  });

  it('cancel drops a pending wait without reporting anything', () => {
    const { dwell, onDwell, onMoveAway } = tracker();
    dwell.move({ clientX: 10, clientY: 10 });
    onMoveAway.mockClear();

    dwell.cancel();
    vi.advanceTimersByTime(DWELL_MS * 2);
    expect(onDwell).not.toHaveBeenCalled();
    expect(onMoveAway).not.toHaveBeenCalled();
  });
});
