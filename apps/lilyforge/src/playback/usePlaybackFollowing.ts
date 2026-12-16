// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Score following in the editor and the preview, and the edits and anchor
 * rebuild continuity needs.
 *
 * Everything shown comes from `playback/state`'s `following`: the bridge decided which origins are
 * sounding and how well each is supported. This hook only draws them —
 *
 * - **Editor**: every origin in a file open in any group gets a decoration on its model, so every
 *   group showing the file shows it. An exact origin is drawn solid; a partial or ambiguous one is
 *   drawn dashed, and the panel says why. Nothing is drawn for `unavailable`: no guessed cursor
 *   movement is ever presented as synchronisation.
 * - **Preview**: the same origins' rendered regions, through the point-and-click map of the build
 *   the session plays — only while the session is current, because a stale session's build is not
 *   the one the preview shows.
 * - **Edits**: a change to any open document is reported once per session with `noteEdit`; the
 *   bridge decides whether the file belongs to the artifact.
 * - **Anchor**: the first origin sounding is also a decoration Monaco moves with the text; it stops
 *   following playback when the session goes stale, and its position then is what `resume`
 *   remaps by.
 */

import { useEffect, useRef } from 'react';
import type * as monaco from 'monaco-editor';

import { useBridgeClient } from '../bridge/BridgeContext.js';
import { useActiveEditorStore } from '../editor/tabs/activeEditorStore.js';
import { useTabsStore } from '../editor/tabs/tabsStore.js';
import { usePreviewStore } from '../preview/previewStore.js';
import { resolveSourceToRegions } from '../preview/pointclick/pointClickActions.js';
import { useProjectStore } from '../stores/projectStore.js';
import { log } from '../log.js';
import { usePlaybackStore, type PlaybackState, type SourcePosition } from './playbackStore.js';
import './usePlaybackFollowing.css';

/** How many origins are asked of the point-and-click map per update: a tutti chord is enough. */
const PREVIEW_ORIGIN_LIMIT = 12;

/** `monaco.editor.TrackedRangeStickiness.NeverGrowsWhenTypingAtEdges`, without importing Monaco's
 * runtime into a module the tests load without it. */
const NEVER_GROWS = 1;

/** `root` joined with a tab's relative path, the way `editor/sync/fileSync.ts` builds URIs. */
export function joinPath(root: string, relative: string): string {
  if (relative.startsWith('/') || /^[A-Za-z]:[\\/]/.test(relative)) {
    return relative;
  }
  const separator = root.includes('\\') && !root.includes('/') ? '\\' : '/';
  return `${root.replace(/[\\/]+$/, '')}${separator}${relative}`;
}

/** Whether two absolute paths name the same file: separators unified, Windows drive paths
 * compared without case. Symbolic links are the bridge's concern — it canonicalises. */
export function samePath(left: string, right: string): boolean {
  const normalise = (path: string) => {
    const slashes = path.replace(/\\/g, '/');
    return /^[A-Za-z]:\//.test(slashes) ? slashes.toLowerCase() : slashes;
  };
  return normalise(left) === normalise(right);
}

/** A `file://` URI for an absolute path, as `pointclick/at-source` expects. */
export function fileUri(path: string): string {
  const slashes = path.replace(/\\/g, '/');
  return `file://${slashes.startsWith('/') ? '' : '/'}${encodeURI(slashes)}`;
}

/** The range an origin decorates: from the origin to the end of the word it starts, or its one
 * character when it starts none (`<`, `#`). */
export function originRange(model: monaco.editor.ITextModel, position: SourcePosition): monaco.IRange {
  const lineNumber = position.line + 1;
  const column = position.character + 1;
  const word = model.getWordAtPosition({ lineNumber, column });
  const endColumn = word && word.startColumn <= column && word.endColumn > column ? word.endColumn : column + 1;
  return { startLineNumber: lineNumber, startColumn: column, endLineNumber: lineNumber, endColumn };
}

interface Anchor {
  path: string;
  model: monaco.editor.ITextModel;
  id: string;
}

export function usePlaybackFollowing(): void {
  const client = useBridgeClient();
  const root = useProjectStore((store) => store.project?.root);
  const documents = useTabsStore((store) => store.documents);
  const state = usePlaybackStore((store) => store.state);
  const session = usePlaybackStore((store) => store.session);
  // The store keeps `following` the same object while it says the same thing, so the effects below
  // run when the sounding notes change — not on every 50 ms position update.
  const following = state?.following;
  const playing = state?.transport === 'playing';
  const stale = Boolean(state?.stale);
  const setHighlightedRegions = usePreviewStore((store) => store.setHighlightedRegions);

  /** Decoration ids per document path. */
  const decorations = useRef(new Map<string, { model: monaco.editor.ITextModel; ids: string[] }>());
  const anchor = useRef<Anchor | null>(null);

  // Draw the sounding origins in every open document.
  useEffect(() => {
    if (!root) {
      return;
    }
    const origins = !following || following.state === 'unavailable' ? [] : following.origins;
    for (const [relative, document] of Object.entries(documents)) {
      const absolute = joinPath(root, relative);
      const mine = origins.filter((origin) => samePath(origin.position.path, absolute));
      const previous = decorations.current.get(relative);
      const oldIds = previous?.model === document.model ? previous.ids : [];
      const ids = document.model.deltaDecorations(
        oldIds,
        mine.map((origin) => ({
          range: originRange(document.model, origin.position),
          options: {
            inlineClassName:
              origin.evidence.kind === 'exact' ? 'lf-playback-follow' : 'lf-playback-follow lf-playback-follow--uncertain',
            stickiness: NEVER_GROWS,
          },
        })),
      );
      decorations.current.set(relative, { model: document.model, ids });
    }
    // Keep the active editor on the sounding note while playing, without opening anything.
    if (playing && following?.state === 'exact') {
      const tabs = useTabsStore.getState();
      const activeTab = tabs.groups.find((group) => group.id === tabs.activeGroupId)?.activeTab;
      const editor = useActiveEditorStore.getState().editors[tabs.activeGroupId];
      const first = activeTab
        ? origins.find((origin) => samePath(origin.position.path, joinPath(root, activeTab)))
        : undefined;
      if (editor && first) {
        editor.revealLineInCenterIfOutsideViewport(first.position.line + 1);
      }
    }
  }, [documents, root, following, playing]);

  // The preview, for a current session only. One resolution at a time: while one is travelling, a
  // newer set of origins waits and replaces any set already waiting, so a fast seek across the
  // score never queues a request per intermediate note.
  const buildId = session?.['build-id'];
  const previewRequest = useRef<{ inFlight: boolean; next: (() => Promise<void>) | null }>({ inFlight: false, next: null });
  useEffect(() => {
    if (!client || !buildId || stale || !following || following.state === 'unavailable') {
      return;
    }
    const origins = following.origins.slice(0, PREVIEW_ORIGIN_LIMIT);
    const run = { cancelled: false };
    const resolve = async () => {
      const results = await Promise.all(
        origins.map((origin) =>
          resolveSourceToRegions(client, buildId, {
            uri: fileUri(origin.position.path),
            position: { line: origin.position.line, character: origin.position.character },
          }).catch(() => []),
        ),
      );
      if (run.cancelled) {
        return;
      }
      const regions = results.flat();
      const current = usePreviewStore.getState().highlightedRegions;
      const unchanged =
        current.length === regions.length &&
        current.every(
          (region, index) =>
            region['artifact-index'] === regions[index]?.['artifact-index'] &&
            region['element-index'] === regions[index]['element-index'],
        );
      if (!unchanged) {
        setHighlightedRegions(regions);
      }
    };
    const queue = previewRequest.current;
    queue.next = resolve;
    if (!queue.inFlight) {
      queue.inFlight = true;
      void (async () => {
        while (queue.next) {
          const run = queue.next;
          queue.next = null;
          await run();
        }
        queue.inFlight = false;
      })();
    }
    return () => {
      run.cancelled = true;
    };
  }, [client, buildId, stale, following, setHighlightedRegions]);

  // Report edits while a session is open.
  useEffect(() => {
    if (!client || !session || !root) {
      return;
    }
    const disposables = Object.entries(documents).map(([relative, document]) =>
      document.model.onDidChangeContent(() => {
        usePlaybackStore.getState().noteEdit(client, joinPath(root, relative));
      }),
    );
    return () => {
      for (const disposable of disposables) disposable.dispose();
    };
  }, [client, session, documents, root]);

  // Capture the anchor when the session first goes stale; release it once a session is current.
  useEffect(() => {
    if (root && following) {
      captureAnchor(root, following, stale, anchor);
    }
  }, [root, following, stale]);

  useEffect(() => {
    usePlaybackStore.getState().setAnchorProvider(() => {
      const current = anchor.current;
      const range = current && !current.model.isDisposed() ? current.model.getDecorationRange(current.id) : null;
      if (!current || !range) {
        return null;
      }
      return { path: current.path, line: range.startLineNumber - 1, character: range.startColumn - 1 };
    });
    return () => {
      usePlaybackStore.getState().setAnchorProvider(null);
    };
  }, []);

  // Clear everything when the session ends.
  useEffect(() => {
    if (session) {
      return;
    }
    for (const { model, ids } of decorations.current.values()) {
      if (!model.isDisposed()) model.deltaDecorations(ids, []);
    }
    decorations.current.clear();
    releaseAnchor(anchor);
  }, [session]);
}

/** The hook, mounted once inside the bridge provider: following must track the transport whether
 * or not the Playback panel is the visible tab. */
export function PlaybackFollowingHost(): null {
  usePlaybackFollowing();
  return null;
}

function releaseAnchor(anchor: { current: Anchor | null }): void {
  const current = anchor.current;
  if (current && !current.model.isDisposed()) {
    current.model.deltaDecorations([current.id], []);
  }
  anchor.current = null;
}

/**
 * While the session is current, move the anchor to the first origin sounding; once it is stale,
 * leave it where it is, so Monaco carries it through the edits that made it stale. Placed before
 * the session goes stale rather than when it does: the edit that makes a session stale has already
 * changed the buffer by the time the bridge says so, and an origin computed from the file on disk
 * would land a keystroke off.
 */
function captureAnchor(
  root: string,
  following: PlaybackState['following'],
  stale: boolean,
  anchor: { current: Anchor | null },
): void {
  if (stale) {
    return;
  }
  const origin = following.origins[0];
  if (!origin) {
    return;
  }
  const current = anchor.current;
  if (current && samePath(current.path, origin.position.path)) {
    const range = current.model.getDecorationRange(current.id);
    if (range?.startLineNumber === origin.position.line + 1 && range.startColumn === origin.position.character + 1) {
      return;
    }
  }
  releaseAnchor(anchor);
  const entry = Object.entries(useTabsStore.getState().documents).find(([relative]) =>
    samePath(joinPath(root, relative), origin.position.path),
  );
  if (!entry) {
    log.debug('playback', 'no open document to anchor the stale position in', origin.position.path);
    return;
  }
  const model = entry[1].model;
  const [id] = model.deltaDecorations([], [{ range: originRange(model, origin.position), options: { stickiness: NEVER_GROWS } }]);
  if (id) {
    anchor.current = { path: origin.position.path, model, id };
  }
}
