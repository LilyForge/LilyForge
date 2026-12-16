// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import {
  DEFAULT_PREVIEW_SESSION,
  MAX_ZOOM,
  MIN_ZOOM,
  parsePreviewSession,
  usePreviewStore,
} from './previewStore.js';

describe('parsePreviewSession', () => {
  it('falls back to the default for a non-object value', () => {
    expect(parsePreviewSession(null)).toEqual(DEFAULT_PREVIEW_SESSION);
    expect(parsePreviewSession(undefined)).toEqual(DEFAULT_PREVIEW_SESSION);
    expect(parsePreviewSession('nope')).toEqual(DEFAULT_PREVIEW_SESSION);
  });

  it('round-trips a well-formed value exactly', () => {
    const value = {
      zoom: 1.5,
      fitMode: 'page' as const,
      layoutMode: 'single' as const,
      scrollPosition: { page: 40, fraction: 0.25 },
      syncEnabled: true,
    };
    expect(parsePreviewSession(value)).toEqual(value);
  });

  it('falls back field-by-field for a partially corrupt value', () => {
    const result = parsePreviewSession({ zoom: -5, fitMode: 'not-a-mode', syncEnabled: true });
    expect(result.zoom).toBe(DEFAULT_PREVIEW_SESSION.zoom);
    expect(result.fitMode).toBe(DEFAULT_PREVIEW_SESSION.fitMode);
    expect(result.syncEnabled).toBe(true);
  });
});

describe('usePreviewStore', () => {
  it('setters update only their own field', () => {
    usePreviewStore.getState().hydrate(DEFAULT_PREVIEW_SESSION);
    usePreviewStore.getState().setZoom(2);
    usePreviewStore.getState().setFitMode('free');
    expect(usePreviewStore.getState().session.zoom).toBe(2);
    expect(usePreviewStore.getState().session.fitMode).toBe('free');
    expect(usePreviewStore.getState().session.layoutMode).toBe(DEFAULT_PREVIEW_SESSION.layoutMode);
  });

  it('setZoomFactor leaves the fit mode in one write, as qpageview\u2019s setZoomFactor does', () => {
    usePreviewStore.getState().hydrate({ ...DEFAULT_PREVIEW_SESSION, fitMode: 'width' });
    usePreviewStore.getState().setZoomFactor(1.75);
    // Both in the same update: `pages/PreviewPages.tsx` corrects the scroll position once per zoom
    // change, and two separate writes would present it with two of them.
    expect(usePreviewStore.getState().session).toMatchObject({ zoom: 1.75, fitMode: 'free' });
  });

  it('setZoomFactor clamps, so no caller can escape the range by writing the store directly', () => {
    usePreviewStore.getState().setZoomFactor(-3);
    expect(usePreviewStore.getState().session.zoom).toBe(MIN_ZOOM);
    usePreviewStore.getState().setZoomFactor(1000);
    expect(usePreviewStore.getState().session.zoom).toBe(MAX_ZOOM);
  });

  it('setHighlightedRegions replaces the whole set, including back to empty', () => {
    usePreviewStore.getState().setHighlightedRegions([
      { 'artifact-index': 0, 'element-index': 1 },
      { 'artifact-index': 0, 'element-index': 2 },
    ]);
    expect(usePreviewStore.getState().highlightedRegions).toHaveLength(2);
    usePreviewStore.getState().setHighlightedRegions([]);
    expect(usePreviewStore.getState().highlightedRegions).toEqual([]);
  });
});
