// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The preview panel's own client-side UI state: zoom, fit mode, continuous/single layout, the
 * "sync" toggle, current scroll position, and the point-and-click highlight set.
 *
 * The shell's established store convention is "stores hold exactly bridge-
 * DTO shapes; no selector computes a decision" — this store is the documented, legitimate
 * exception the preview itself calls out: zoom/scroll/layout-mode is
 * genuinely client-only presentation state that was never a decision any backend DTO carries (no
 * `lilybridge` domain has an opinion about how far zoomed in a user's preview pane is), so holding
 * it in a plain store here is not the kind of "a selector computes a decision" drift that
 * convention exists to prevent. `highlightedRegions` is closer to the line — it is the *result* of
 * a real `pointclick/at-source` request — but it is still copied here verbatim, never recomputed
 * or filtered by this store itself.
 */

import { create } from 'zustand';
import type { pointclickAtSourceResult } from '@lilyforge/lilybridge-client';
import type { ScrollPosition } from './pages/remapScrollPosition.js';

/** The zoom range the preview will go to — qpageview's `View.MIN_ZOOM`/`MAX_ZOOM`. Lives beside
 * {@link clampZoom} and {@link PreviewStore.setZoomFactor} rather than in the component, so that
 * *every* caller is clamped by the same rule: the toolbar's own +/- buttons write to this store
 * directly, and a clamp applied only at the gesture handler would leave them able to escape it. */
export const MIN_ZOOM = 0.1;
export const MAX_ZOOM = 8;

/** Confine a zoom factor to `[MIN_ZOOM, MAX_ZOOM]`. */
export function clampZoom(zoom: number): number {
  return Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, zoom));
}

export type FitMode = 'width' | 'page' | 'free';
export type LayoutMode = 'continuous' | 'single';

/** Everything persisted through the preview's *Persistence* section — see
 * `stores/layoutStore.ts`'s `LayoutState.previewSessions` for where this actually lives on disk. */
export interface PreviewSessionState {
  zoom: number;
  fitMode: FitMode;
  layoutMode: LayoutMode;
  scrollPosition: ScrollPosition;
  /** Whether the editor's cursor position scrolls the preview into view ("scrolling the
   * preview into view only when an explicit 'sync' toggle is on"). Defaults off. */
  syncEnabled: boolean;
}

export const DEFAULT_PREVIEW_SESSION: PreviewSessionState = {
  zoom: 1,
  fitMode: 'width',
  layoutMode: 'continuous',
  scrollPosition: { page: 1, fraction: 0 },
  syncEnabled: false,
};

function isFitMode(value: unknown): value is FitMode {
  return value === 'width' || value === 'page' || value === 'free';
}

function isLayoutMode(value: unknown): value is LayoutMode {
  return value === 'continuous' || value === 'single';
}

function isScrollPosition(value: unknown): value is ScrollPosition {
  return (
    typeof value === 'object' &&
    value !== null &&
    typeof (value as ScrollPosition).page === 'number' &&
    typeof (value as ScrollPosition).fraction === 'number'
  );
}

/** Parse a value that came back from `stores/layoutStore.ts`'s opaque `previewSessions[entryKey]`
 * slot, falling back field-by-field to the documented default — the same defensive-parsing
 * convention `stores/layoutStore.ts::parseLayoutState` itself uses, applied to this module's own
 * narrower shape. A corrupt or unrecognised persisted value must never crash the preview panel;
 * it degrades to "start at the default zoom/layout," which is always a safe, working state. */
export function parsePreviewSession(value: unknown): PreviewSessionState {
  if (typeof value !== 'object' || value === null) {
    return DEFAULT_PREVIEW_SESSION;
  }
  const record = value as Record<string, unknown>;
  return {
    zoom: typeof record.zoom === 'number' && record.zoom > 0 ? record.zoom : DEFAULT_PREVIEW_SESSION.zoom,
    fitMode: isFitMode(record.fitMode) ? record.fitMode : DEFAULT_PREVIEW_SESSION.fitMode,
    layoutMode: isLayoutMode(record.layoutMode) ? record.layoutMode : DEFAULT_PREVIEW_SESSION.layoutMode,
    scrollPosition: isScrollPosition(record.scrollPosition)
      ? record.scrollPosition
      : DEFAULT_PREVIEW_SESSION.scrollPosition,
    syncEnabled: typeof record.syncEnabled === 'boolean' ? record.syncEnabled : DEFAULT_PREVIEW_SESSION.syncEnabled,
  };
}

export interface PreviewStore {
  session: PreviewSessionState;
  /** Every region `pointclick/at-source` most recently returned for the editor's cursor position
   * (the one-to-many case: a chord's notes, a spanner's broken pieces — **every** returned
   * region is highlighted, never an arbitrary first one). Cleared, not left stale, the moment a
   * query returns no regions at all (the *Error handling*: "a normal, expected `None`"). */
  highlightedRegions: pointclickAtSourceResult.SvgRegionDto[];
  setZoom: (zoom: number) => void;
  /** Zoom to an explicit factor, leaving whichever fit mode was active — qpageview's
   * `View.setZoomFactor`, whose own last step is `if self._pageLayout.zoomsToFit():
   * self.setViewMode(FixedScale)`: asking for a specific zoom level is, by definition, no longer
   * asking to fit the width or the page. One `set` call rather than a `setZoom` next to a
   * `setFitMode` because `pages/PreviewPages.tsx`'s scroll-anchoring effect corrects the scroll
   * position once per zoom change — two separate writes would present it with two of them, the
   * second of which no longer has the pre-zoom layout to anchor against. */
  setZoomFactor: (zoom: number) => void;
  setFitMode: (mode: FitMode) => void;
  setLayoutMode: (mode: LayoutMode) => void;
  setScrollPosition: (position: ScrollPosition) => void;
  setSyncEnabled: (enabled: boolean) => void;
  setHighlightedRegions: (regions: pointclickAtSourceResult.SvgRegionDto[]) => void;
  /** Load a session restored from persistence (or the default, for a first-ever preview). */
  hydrate: (session: PreviewSessionState) => void;
  /** Discard highlighted point-and-click regions and reset the session to its default
   * ("invalidate stale preview artifacts and
   * point-and-click mappings" on a project switch/close) — every retained region and build
   * reference here names an artifact from the *previous* project. `PreviewPanel`'s own
   * `layoutStore`-driven `hydrate` call restores the newly opened project's own session
   * immediately afterwards; this only guarantees nothing stale is visible in between. */
  clear: () => void;
}

export const usePreviewStore = create<PreviewStore>((set) => ({
  session: DEFAULT_PREVIEW_SESSION,
  highlightedRegions: [],
  setZoom: (zoom) => {
    set((state) => ({ session: { ...state.session, zoom } }));
  },
  setZoomFactor: (zoom) => {
    set((state) => ({ session: { ...state.session, zoom: clampZoom(zoom), fitMode: 'free' } }));
  },
  setFitMode: (fitMode) => {
    set((state) => ({ session: { ...state.session, fitMode } }));
  },
  setLayoutMode: (layoutMode) => {
    set((state) => ({ session: { ...state.session, layoutMode } }));
  },
  setScrollPosition: (scrollPosition) => {
    set((state) => ({ session: { ...state.session, scrollPosition } }));
  },
  setSyncEnabled: (syncEnabled) => {
    set((state) => ({ session: { ...state.session, syncEnabled } }));
  },
  setHighlightedRegions: (highlightedRegions) => {
    set({ highlightedRegions });
  },
  hydrate: (session) => {
    set({ session });
  },
  clear: () => {
    set({ session: DEFAULT_PREVIEW_SESSION, highlightedRegions: [] });
  },
}));
