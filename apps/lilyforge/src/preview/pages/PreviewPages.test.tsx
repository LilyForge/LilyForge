// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The context-menu wiring end to end: a
 * real right-click on a real, inlined page's real DOM, through `PreviewPage`'s own handler and
 * `pointclick/svgAnchors.ts`'s anchor walk, into the menu `contextmenu/` builds. Both halves have
 * their own unit tests; what this file proves is that they are actually connected — the failure
 * mode neither half can see on its own.
 */

import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import type { build } from '@lilyforge/lilybridge-client';
import { createMockBridgeClient } from '../../test/mockBridgeClient.js';
import { DEFAULT_PREVIEW_SESSION, usePreviewStore } from '../previewStore.js';
import { useOverlayStore } from '../../overlay/overlayStore.js';
import { PreviewPages } from './PreviewPages.js';

const PAGE_SVG = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 140" width="100" height="140">
  <a xlink:href="textedit:///score.ly:1:0:0"><g><rect data-part="notehead" x="10" y="20" width="2" height="2" /></g></a>
  <a xlink:href="https://example.org/"><g data-part="web-link"></g></a>
</svg>`;

/** `preview/artifacts/fetchArtifact.ts`'s documented fallback path: jsdom resolves no
 * `lilyforge-artifact://` protocol, so that fetch fails and the dispatcher answers instead —
 * base64-in-JSON, exactly as `build/fetch-artifact` does on the wire. */
const ARTIFACT_BYTES = { 'content-type': 'image/svg+xml', 'bytes-base64': btoa(PAGE_SVG) };

const ARTIFACTS = [
  { id: 'artifact-svg-1', format: 'svg', kind: { kind: 'score' } },
] as unknown as build.ArtifactHandleDto[];

function renderPages(handlers: Record<string, unknown>): void {
  render(
    <PreviewPages
      artifacts={ARTIFACTS}
      buildId="build-1"
      client={createMockBridgeClient(handlers)}
      lsp={undefined}
      projectRoot="/scores"
      groupId="group-1"
    />,
  );
}

function mustQuery(selector: string): Element {
  const element = document.querySelector(selector);
  if (!element) {
    throw new Error(`the page fixture has not rendered ${selector}`);
  }
  return element;
}

/** Give the rendered page the one browser capability jsdom lacks — the screen CTM
 * `contextmenu/svgUserPoint.ts` delegates the client→user-unit transform to. Here: user units
 * scaled 2× on screen, the page's own box offset by (40, 60), so a press at (60, 100) client is
 * (10, 20) in the page's own units — where this fixture's notehead sits. */
function stubScreenCtm(): void {
  const root = mustQuery('svg');
  const inverse = { a: 0.5, d: 0.5, e: -20, f: -30 };
  Reflect.set(root, 'getScreenCTM', () => ({ inverse: () => inverse }));
  Reflect.set(root, 'createSVGPoint', () => ({
    x: 0,
    y: 0,
    matrixTransform(matrix: typeof inverse) {
      return { x: this.x * matrix.a + matrix.e, y: this.y * matrix.d + matrix.f };
    },
  }));
}

async function renderLoadedPage(handlers: Record<string, unknown>): Promise<void> {
  renderPages(handlers);
  await waitFor(() => {
    expect(document.querySelector('[data-part="notehead"]')).not.toBeNull();
  });
}

describe('PreviewPages, right-clicked', () => {
  beforeEach(() => {
    usePreviewStore.setState({
      session: { ...DEFAULT_PREVIEW_SESSION, layoutMode: 'single' },
      highlightedRegions: [],
    });
  });

  it('opens the grob context menu over the pressed page, with its source entry', async () => {
    await renderLoadedPage({ 'build/fetch-artifact': ARTIFACT_BYTES, 'grob/hit-test': { grobs: [] } });

    fireEvent.contextMenu(mustQuery('[data-part="notehead"]'), { clientX: 60, clientY: 100 });

    expect(await screen.findByRole('menu')).toBeInTheDocument();
    expect(screen.getByRole('menuitem', { name: 'Go to source' })).toBeInTheDocument();
  });

  it('hit-tests the point pressed, on that page, in the page’s own units', async () => {
    const hitTest = vi.fn().mockReturnValue({ grobs: [] });
    await renderLoadedPage({ 'build/fetch-artifact': ARTIFACT_BYTES, 'grob/hit-test': hitTest });
    stubScreenCtm();

    fireEvent.contextMenu(mustQuery('[data-part="notehead"]'), { clientX: 60, clientY: 100 });
    await screen.findByRole('menu');

    await waitFor(() => {
      expect(hitTest).toHaveBeenCalledWith({
        build: 'build-1',
        page: 1,
        point: { x: 10, y: 20 },
        radius: 1,
      });
    });
  });

  it('suppresses the webview’s own menu, which would cover this one', async () => {
    await renderLoadedPage({ 'build/fetch-artifact': ARTIFACT_BYTES, 'grob/hit-test': { grobs: [] } });

    const event = new MouseEvent('contextmenu', { bubbles: true, cancelable: true });
    mustQuery('[data-part="notehead"]').dispatchEvent(event);

    expect(event.defaultPrevented).toBe(true);
  });
});

describe('PreviewPages, hovered', () => {
  const NOTE_HEAD = {
    'grob-type': 'NoteHead',
    'context-path': ['Staff=one', 'Voice=one'],
    moment: { main: { numer: 3, denom: 4 }, grace: { numer: 0, denom: 1 } },
    ordinal: 0,
  };
  const STAFF_SYMBOL = { ...NOTE_HEAD, 'grob-type': 'StaffSymbol', 'context-path': ['Staff=one'] };
  const HITS = {
    grobs: [NOTE_HEAD, STAFF_SYMBOL],
    boxes: [
      { min: { x: 9, y: 19 }, max: { x: 11, y: 21 } },
      { min: { x: 0, y: 15 }, max: { x: 100, y: 25 } },
    ],
  };
  const DETAIL = {
    detail: {
      summary: {
        id: NOTE_HEAD,
        kind: 'NoteHead',
        interfaces: [],
        'cause-engraver': 'NoteEvent',
        system: 2,
        page: 1,
      },
    },
  };

  beforeEach(() => {
    usePreviewStore.setState({
      session: { ...DEFAULT_PREVIEW_SESSION, layoutMode: 'single' },
      highlightedRegions: [],
    });
    useOverlayStore.setState({ hoverInfo: true });
  });

  function rest(clientX = 60, clientY = 100): void {
    fireEvent.pointerMove(mustQuery('[data-part="notehead"]'), { pointerType: 'mouse', clientX, clientY });
  }

  it('names the grob the pointer rests on, once it has rested', async () => {
    const hitTest = vi.fn().mockReturnValue(HITS);
    await renderLoadedPage({
      'build/fetch-artifact': ARTIFACT_BYTES,
      'grob/hit-test': hitTest,
      'grob/inspect': DETAIL,
    });
    stubScreenCtm();

    rest();
    expect(hitTest).not.toHaveBeenCalled();

    const card = await screen.findByRole('tooltip', {}, { timeout: 2000 });
    expect(hitTest).toHaveBeenCalledExactlyOnceWith({
      build: 'build-1',
      page: 1,
      point: { x: 10, y: 20 },
      radius: 0.5,
    });
    expect(card).toHaveTextContent('NoteHead');
    expect(card).toHaveTextContent('Staff=one/Voice=one');
    expect(card).toHaveTextContent('3/4');
    expect(card).toHaveTextContent('1 more grob here');
    await waitFor(() => {
      expect(card).toHaveTextContent('NoteEvent');
    });
  });

  it('outlines the named grob’s own box on the page', async () => {
    await renderLoadedPage({
      'build/fetch-artifact': ARTIFACT_BYTES,
      'grob/hit-test': HITS,
      'grob/inspect': DETAIL,
    });
    stubScreenCtm();

    rest();
    await screen.findByRole('tooltip', {}, { timeout: 2000 });

    const box = mustQuery('.lf-grob-hover-highlight__box');
    expect(box.getAttribute('x')).toBe('9');
    expect(box.getAttribute('y')).toBe('19');
    expect(box.getAttribute('width')).toBe('2');
    expect(box.getAttribute('height')).toBe('2');
  });

  it('hides the card as soon as the pointer moves on', async () => {
    await renderLoadedPage({
      'build/fetch-artifact': ARTIFACT_BYTES,
      'grob/hit-test': HITS,
      'grob/inspect': DETAIL,
    });
    stubScreenCtm();

    rest();
    await screen.findByRole('tooltip', {}, { timeout: 2000 });

    rest(90, 100);
    expect(screen.queryByRole('tooltip')).toBeNull();
    expect(document.querySelector('.lf-grob-hover-highlight')).toBeNull();
  });

  it('shows nothing where there is no grob data', async () => {
    const hitTest = vi.fn().mockReturnValue({ grobs: [], boxes: [] });
    await renderLoadedPage({ 'build/fetch-artifact': ARTIFACT_BYTES, 'grob/hit-test': hitTest });
    stubScreenCtm();

    rest();
    await waitFor(() => {
      expect(hitTest).toHaveBeenCalled();
    }, { timeout: 2000 });
    expect(screen.queryByRole('tooltip')).toBeNull();
  });

  it('asks nothing at all while hover info is switched off', async () => {
    useOverlayStore.setState({ hoverInfo: false });
    const hitTest = vi.fn().mockReturnValue(HITS);
    await renderLoadedPage({ 'build/fetch-artifact': ARTIFACT_BYTES, 'grob/hit-test': hitTest });
    stubScreenCtm();

    rest();
    await new Promise((resolve) => setTimeout(resolve, 700));
    expect(hitTest).not.toHaveBeenCalled();
  });
});

describe('PreviewPages, clicked on a textedit anchor', () => {
  beforeEach(() => {
    usePreviewStore.setState({
      session: { ...DEFAULT_PREVIEW_SESSION, layoutMode: 'single' },
      highlightedRegions: [],
    });
  });

  // Found on real hosted Linux/WebKitGTK: the anchor's `href` is
  // a `textedit:` URI with no protocol handler, so an unsuppressed click's default action is a
  // real navigation attempt. Chromium/WKWebView happened to swallow it silently; WebKitGTK
  // actually performed it, tearing down the whole rendered app — every tab, every panel — leaving
  // an empty document. Relying on that engine difference was never correct, which is why this
  // checks the same `defaultPrevented` contract the context-menu test above already established,
  // not merely that the app still displays correctly on the engines that happened to survive.
  it('suppresses the anchor’s own navigation, which no protocol exists to handle', async () => {
    await renderLoadedPage({ 'build/fetch-artifact': ARTIFACT_BYTES, 'grob/hit-test': { grobs: [] } });

    const event = new MouseEvent('click', { bubbles: true, cancelable: true });
    mustQuery('[data-part="notehead"]').dispatchEvent(event);

    expect(event.defaultPrevented).toBe(true);
  });

  it('never follows a web link the score carries, with any button', async () => {
    await renderLoadedPage({ 'build/fetch-artifact': ARTIFACT_BYTES, 'grob/hit-test': { grobs: [] } });

    for (const type of ['click', 'auxclick']) {
      const event = new MouseEvent(type, { bubbles: true, cancelable: true });
      mustQuery('[data-part="web-link"]').dispatchEvent(event);
      expect(event.defaultPrevented).toBe(true);
    }
  });
});

describe('PreviewPages, "sync with editor"', () => {
  const TWO_PAGE_ARTIFACTS = [
    { id: 'artifact-1', format: 'svg', kind: { kind: 'score' } },
    { id: 'artifact-2', format: 'svg', kind: { kind: 'score' } },
  ] as unknown as build.ArtifactHandleDto[];

  beforeEach(() => {
    usePreviewStore.setState({
      session: { ...DEFAULT_PREVIEW_SESSION, syncEnabled: true },
      highlightedRegions: [],
    });
  });

  /** Gives `PreviewPages`' own `ResizeObserver` (`test/setup.ts`'s stub, which reads
   * `getBoundingClientRect()` off the observed element) a real, non-zero viewport — without it,
   * every page lays out at zero height and "off-screen" cannot be distinguished from "in view" at
   * all, which is exactly the case this test exists to tell apart. */
  function stubViewportSize(width: number, height: number): void {
    const container = mustQuery('.lf-preview-pages');
    Reflect.set(container, 'getBoundingClientRect', () => ({
      x: 0,
      y: 0,
      top: 0,
      left: 0,
      right: width,
      bottom: height,
      width,
      height,
      toJSON() {
        return this;
      },
    }));
  }

  it('scrolls a highlighted page on the editor’s cursor into view once its own viewport is known', async () => {
    render(
      <PreviewPages
        artifacts={TWO_PAGE_ARTIFACTS}
        buildId="build-1"
        client={createMockBridgeClient({
          'build/fetch-artifact': () => Promise.reject(new Error('artifact fetch not needed for layout')),
        })}
        lsp={undefined}
        projectRoot="/scores"
        groupId="group-1"
      />,
    );
    stubViewportSize(800, 600);
    // Let the ResizeObserver stub's queued microtask land, carrying the stubbed size into
    // `viewport` state — only then do the two (placeholder-height) pages sit at distinct `top`s.
    await waitFor(() => {
      expect(mustQuery('.lf-preview-pages__scroll-content').getAttribute('style')).toContain('height');
    });
    const container = mustQuery('.lf-preview-pages') as HTMLElement;

    expect(container.scrollTop).toBe(0);

    // The region `usePointClickSync` would have set from `pointclick/at-source`, naming the
    // *second* page — off-screen at the initial `scrollTop: 0`.
    await waitFor(() => {
      usePreviewStore.setState({ highlightedRegions: [{ 'artifact-index': 1, 'element-index': 0 }] });
      expect(container.scrollTop).toBeGreaterThan(0);
    });
  });

  it('follows the cursor to a page when a cropped file the preview leaves out comes first', async () => {
    const artifacts = [
      { id: 'cropped', format: 'svg', kind: { kind: 'cropped' } },
      { id: 'page-1', format: 'svg', kind: { kind: 'page', number: 1 } },
      { id: 'page-2', format: 'svg', kind: { kind: 'page', number: 2 } },
    ] as unknown as build.ArtifactHandleDto[];
    render(
      <PreviewPages
        artifacts={artifacts}
        buildId="build-1"
        client={createMockBridgeClient({
          'build/fetch-artifact': () => Promise.reject(new Error('artifact fetch not needed for layout')),
        })}
        lsp={undefined}
        projectRoot="/scores"
        groupId="group-1"
      />,
    );
    stubViewportSize(800, 600);
    await waitFor(() => {
      expect(mustQuery('.lf-preview-pages__scroll-content').getAttribute('style')).toContain('height');
    });
    const container = mustQuery('.lf-preview-pages') as HTMLElement;
    expect(document.querySelectorAll('[data-artifact-index="0"]')).toHaveLength(0);

    await waitFor(() => {
      usePreviewStore.setState({
        highlightedRegions: [
          { 'artifact-index': 0, 'element-index': 0 },
          { 'artifact-index': 2, 'element-index': 0 },
        ],
      });
      expect(container.scrollTop).toBeGreaterThan(0);
    });
  });

  it('leaves the scroll position alone while sync is off', async () => {
    usePreviewStore.setState({
      session: { ...DEFAULT_PREVIEW_SESSION, syncEnabled: false },
      highlightedRegions: [],
    });
    render(
      <PreviewPages
        artifacts={TWO_PAGE_ARTIFACTS}
        buildId="build-1"
        client={createMockBridgeClient({
          'build/fetch-artifact': () => Promise.reject(new Error('artifact fetch not needed for layout')),
        })}
        lsp={undefined}
        projectRoot="/scores"
        groupId="group-1"
      />,
    );
    stubViewportSize(800, 600);
    await waitFor(() => {
      expect(mustQuery('.lf-preview-pages__scroll-content').getAttribute('style')).toContain('height');
    });
    const container = mustQuery('.lf-preview-pages') as HTMLElement;

    usePreviewStore.setState({ highlightedRegions: [{ 'artifact-index': 1, 'element-index': 0 }] });
    await new Promise((resolve) => setTimeout(resolve, 0));

    expect(container.scrollTop).toBe(0);
  });
});

describe('PreviewPages, zoomed', () => {
  const THREE_PAGE_ARTIFACTS = [1, 2, 3].map((page) => ({
    id: `zoomed-page-${String(page)}`,
    format: 'svg',
    kind: { kind: 'score' },
  })) as unknown as build.ArtifactHandleDto[];

  beforeEach(() => {
    usePreviewStore.setState({ session: DEFAULT_PREVIEW_SESSION, highlightedRegions: [] });
  });

  function offscreenPages(): (string | null)[] {
    return Array.from(document.querySelectorAll('[data-offscreen]'), (slot) =>
      slot.getAttribute('data-artifact-index'),
    );
  }

  /** Three pages in an 800×600 pane: each is over 1000px tall, so only the first is in view and
   * the second is mounted by the overscan alone. */
  async function renderThreePages(): Promise<HTMLElement> {
    render(
      <PreviewPages
        artifacts={THREE_PAGE_ARTIFACTS}
        buildId="build-1"
        client={createMockBridgeClient({ 'build/fetch-artifact': ARTIFACT_BYTES })}
        lsp={undefined}
        projectRoot="/scores"
        groupId="group-1"
      />,
    );
    const container = mustQuery('.lf-preview-pages') as HTMLElement;
    Reflect.set(container, 'getBoundingClientRect', () => new DOMRect(0, 0, 800, 600));
    Object.defineProperty(container, 'clientHeight', { value: 600 });
    await waitFor(() => {
      expect(document.querySelectorAll('[data-artifact-index]')).toHaveLength(2);
    });
    return container;
  }

  it('leaves the pages out of view unpainted until the zoom settles', async () => {
    await renderThreePages();
    expect(offscreenPages()).toEqual([]);

    act(() => {
      usePreviewStore.getState().setZoomFactor(1.2);
    });

    expect(offscreenPages()).toEqual(['1']);
    await waitFor(() => {
      expect(offscreenPages()).toEqual([]);
    });
  });

  it('paints a page scrolled into view before the zoom has settled', async () => {
    const container = await renderThreePages();
    act(() => {
      usePreviewStore.getState().setZoomFactor(1.2);
    });

    // Far enough down that the second page is the one in view.
    container.scrollTop = 1500;
    fireEvent.scroll(container);

    expect(offscreenPages()).toContain('0');
    expect(offscreenPages()).not.toContain('1');
  });
});
