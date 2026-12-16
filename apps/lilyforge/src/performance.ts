// SPDX-License-Identifier: GPL-3.0-or-later

/** Developer-only local timing and ownership probe for desktop performance runs. */

export interface PerformanceSnapshot {
  marks: Record<string, number>;
  measures: Record<string, number>;
  paint: Record<string, number>;
  domNodes: number;
}

declare global {
  interface Window {
    __LILYFORGE_PERF__?: () => PerformanceSnapshot;
  }
}

function snapshot(): PerformanceSnapshot {
  return {
    marks: Object.fromEntries(
      performance.getEntriesByType('mark').map((entry) => [entry.name, entry.startTime]),
    ),
    measures: Object.fromEntries(
      performance.getEntriesByType('measure').map((entry) => [entry.name, entry.duration]),
    ),
    paint: Object.fromEntries(
      performance.getEntriesByType('paint').map((entry) => [entry.name, entry.startTime]),
    ),
    domNodes: document.getElementsByTagName('*').length,
  };
}

/** Time one privacy-safe stage without recording arguments, source text, handles or paths. */
export function beginPerformanceMeasurement(name: string): () => void {
  const start = `lilyforge:${name}:start`;
  const end = `lilyforge:${name}:end`;
  const measure = `lilyforge:${name}`;
  markPerformance(`${name}:start`);
  let finished = false;
  return () => {
    if (finished) {
      return;
    }
    finished = true;
    markPerformance(`${name}:end`);
    performance.measure(measure, start, end);
  };
}

/** Record a negligible browser mark; expose the snapshot only in a development build. */
export function markPerformance(name: string): void {
  performance.mark(`lilyforge:${name}`);
  if (import.meta.env.DEV) {
    window.__LILYFORGE_PERF__ = snapshot;
  }
}

/** Mark the first animation frame after React has committed, and the following paint boundary. */
export function markFirstPaintBoundary(): void {
  requestAnimationFrame(() => {
    markPerformance('first-animation-frame');
    requestAnimationFrame(() => {
      markPerformance('first-paint-boundary');
    });
  });
}
