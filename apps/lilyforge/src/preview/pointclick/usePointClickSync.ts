// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The "source → highlight": debounce the active editor's selection and ask
 * `pointclick/at-source` what to highlight in the preview — a collapsed selection (the ordinary
 * moving-cursor case) queries a single point, exactly as before; a real, non-empty selection
 * queries the whole range, so every note the musician has *selected* highlights, not only
 * whichever one the caret happens to sit on. The click-to-source direction lives in
 * `pointClickActions.ts`/`PreviewPage.tsx` instead — this hook is only the cursor/selection-driven
 * half, since it is the one with a debounce and a live subscription to manage.
 */

import { useEffect, useRef } from 'react';
import { useActiveEditorStore } from '../../editor/tabs/activeEditorStore.js';
import { useTabsStore } from '../../editor/tabs/tabsStore.js';
import { useProjectStore } from '../../stores/projectStore.js';
import { useBridgeClient } from '../../bridge/BridgeContext.js';
import { documentUri } from '../../editor/sync/fileSync.js';
import { toLspRange } from '../../editor/lsp/positions.js';
import { usePreviewStore } from '../previewStore.js';
import { resolveSourceToRegions } from './pointClickActions.js';
import { log } from '../../log.js';

/**
 * No established frontend debounce constant exists for "an editor change should trigger a backend
 * query" to reuse (the closest real precedents in this codebase: `lilyls::server`'s own document-
 * sync debounce is `Duration::from_millis(25)` — tuned for reparse cost, not for a round trip that
 * then re-renders SVG highlights, and would fire far too often here; `shell/panels/PanelHost.tsx`'s
 * `SAVE_DEBOUNCE_MS = 500` is tuned for a much less latency-sensitive save-on-idle). This value is
 * instead taken directly from the preview's own *Performance* table —
 * "Cursor move → preview highlight: < 150 ms" end to end — leaving no margin of its own on top of
 * that budget, a deliberate choice that keeps the highlight feeling responsive; revisit if a real
 * measurement (`apps/lilyforge/README.md`'s performance section) shows it needs to grow.
 */
const CURSOR_SYNC_DEBOUNCE_MS = 150;

/** Subscribe the active editor's cursor/selection movement to `pointclick/at-source`, for as long
 * as `buildId` names a build with an indexed point-and-click map. Call once, from
 * `PreviewPanel`. */
export function usePointClickSync(buildId: string | undefined): void {
  const client = useBridgeClient();
  const projectRoot = useProjectStore((store) => store.project?.root);
  const activeGroupId = useTabsStore((store) => store.activeGroupId);
  const groups = useTabsStore((store) => store.groups);
  const editors = useActiveEditorStore((store) => store.editors);
  const setHighlightedRegions = usePreviewStore((store) => store.setHighlightedRegions);
  const debounceRef = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

  useEffect(() => {
    if (!client || !buildId || !projectRoot) {
      // Nothing to sync against yet — and any highlight left over from a previous build must not
      // linger once that build is no longer the one being viewed.
      setHighlightedRegions([]);
      return;
    }
    const editor = editors[activeGroupId];
    const activeTab = groups.find((group) => group.id === activeGroupId)?.activeTab;
    if (!editor || !activeTab) {
      return;
    }

    log.debug('preview-pointclick', 'listener attached', { activeTab, buildId });

    const disposable = editor.onDidChangeCursorSelection((event) => {
      if (debounceRef.current) {
        clearTimeout(debounceRef.current);
      }
      debounceRef.current = setTimeout(() => {
        const uri = documentUri(projectRoot, activeTab).toString();
        const range = toLspRange(event.selection);
        // Monaco/LSP ranges are always start<=end in document order regardless of which way the
        // selection was dragged, so an empty range (`start` equal to `end`) is exactly "no real
        // selection, just the caret".
        const isCollapsed =
          range.start.line === range.end.line && range.start.character === range.end.character;

        // A collapsed cursor still queries the *word* it sits in, not only its own exact column:
        // LilyPond's point-and-click data names one exact character per grob (usually a token's
        // first), so a plain point query misses "c4" the moment the caret drifts onto the "4", or
        // anywhere past the first letter of a name like "sustainOn". Monaco's own word boundaries
        // (`model.getWordAtPosition`) are a presentation-layer concept — not domain geometry the
        // NFR forbids computing — and widening to them reuses the exact same range query a real
        // selection already sends below. `null` (the caret sits on punctuation/whitespace, no
        // word there at all) falls back to the original exact-point query unchanged.
        let queryPosition = range.start;
        let queryEnd: typeof range.end | undefined = isCollapsed ? undefined : range.end;
        if (isCollapsed) {
          const model = editor.getModel();
          const cursor = event.selection.getPosition();
          const word = model?.getWordAtPosition(cursor);
          if (word) {
            // Monaco's own word boundaries stop at `\` (it's in `USUAL_WORD_SEPARATORS`), so
            // `\sustainOn` widens only to `sustainOn` — missing the backslash LilyPond actually
            // anchors a command to (`{ c4\sustainOn }`'s own `textedit:` measured directly:
            // `\` at char 4, `c` at char 2, never the letter after `\`). One character of lookback
            // for a literal `\` immediately before the word closes that gap without needing a
            // language-specific word pattern for every other separator LilyPond uses.
            let startColumn = word.startColumn;
            const lineContent = model?.getLineContent(range.start.line + 1);
            if (lineContent?.charAt(startColumn - 2) === '\\') {
              startColumn -= 1;
            }
            // Monaco's own word detection matches a position touching a word from *either* side —
            // the cursor right after "c4", immediately before a slur's own "(", still counts as
            // touching "c4" (its last character, "4", is right there). Querying only the word's
            // own span would then silently drop the slur's own, separate anchor sitting exactly at
            // that boundary (measured directly: LilyPond gives a slur's "(" its own source
            // position, distinct from the note it attaches to). Extending the queried range to
            // also cover the raw cursor column — not only the word's span — keeps that boundary
            // anchor in the result instead of losing it to the word that merely happens to touch
            // the same column. The "ambiguous correspondence... highlights all returned
            // regions" already covers getting both the note and the slur back at once; this is not
            // a case that needs picking one winner.
            queryPosition = {
              line: range.start.line,
              character: Math.min(startColumn, cursor.column) - 1,
            };
            queryEnd = {
              line: range.start.line,
              character: Math.max(word.endColumn, cursor.column + 1) - 1,
            };
          }
        }

        log.debug('preview-pointclick', 'querying', { uri, position: queryPosition, end: queryEnd });
        resolveSourceToRegions(client, buildId, { uri, position: queryPosition }, queryEnd)
          .then((regions) => {
            log.debug('preview-pointclick', 'resolved', { count: regions.length, regions });
            setHighlightedRegions(regions);
          })
          .catch((error: unknown) => {
            // The *Error handling*: a query with no result clears the highlight, silently —
            // this is that same degrade-to-empty path applied to an actual request failure
            // (a stale `buildId`, a disconnected bridge), logged rather than surfaced as an
            // error toast, since a missed highlight update is not something worth interrupting
            // the musician's typing for.
            log.warn('preview-pointclick', 'pointclick/at-source failed', error);
            setHighlightedRegions([]);
          });
      }, CURSOR_SYNC_DEBOUNCE_MS);
    });

    return () => {
      disposable.dispose();
      if (debounceRef.current) {
        clearTimeout(debounceRef.current);
      }
    };
  }, [client, buildId, projectRoot, activeGroupId, groups, editors, setHighlightedRegions]);
}
