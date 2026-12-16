// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The two `pointclick` bridge requests, and the click-to-source glue. Both directions are thin: `resolveRegionToSource`/
 * `resolveSourceToRegions` are direct projections of `pointclick/at-region`/`pointclick/at-source`
 * (`crates/lilybridge/src/dto/pointclick.rs`), and `openRegionAtSource` reuses
 * `editor/sync/fileSync.ts::openFileAtPosition` exactly as `build/problems/applyFix.ts` already
 * does for a diagnostic's own fix locations — this file never re-implements "open a file at a
 * position," only turns a `pointclick/at-region` result's `file://` URI into the project-relative
 * path that helper expects.
 */

import * as monaco from 'monaco-editor/editor/editor.api';
import type {
  pointclickAtRegion,
  pointclickAtRegionResult,
  pointclickAtSource,
  pointclickAtSourceResult,
} from '@lilyforge/lilybridge-client';
import type { BridgeClient } from '../../bridge/client.js';
import type { LspClient } from '../../editor/lsp/LspClient.js';
import { openFileAtPosition } from '../../editor/sync/fileSync.js';
import { relativeToRoot } from '../../build/output/logLines.js';

/** `pointclick/at-region` (the "click → source"): the source position that produced `region`,
 * for `build`'s point-and-click map — `null` for the documented, ordinary "no correspondence"
 * case (an unattributed grob, an evicted build), never thrown as an error. */
export async function resolveRegionToSource(
  client: BridgeClient,
  build: string,
  region: pointclickAtRegion.SvgRegionDto,
): Promise<pointclickAtRegionResult.SourcePositionDto | null> {
  const result = await client.request<
    pointclickAtRegion.AtRegionParamsDto,
    pointclickAtRegionResult.AtRegionResultDto
  >('pointclick/at-region', { build, region });
  return result.position ?? null;
}

/** `pointclick/at-source` (the "source → highlight"): every rendered region whose recorded
 * source position is `position` — or, when `end` is given, every region within the half-open
 * selection `[position, end)`, `usePointClickSync.ts`'s own counterpart of a real editor
 * selection, not only its collapsed single-point case — for `build`'s point-and-click map. Empty
 * for the documented, ordinary "nothing here" case, never thrown as an error. */
export async function resolveSourceToRegions(
  client: BridgeClient,
  build: string,
  position: pointclickAtSource.SourcePositionDto,
  end?: pointclickAtSource.PositionDto,
): Promise<pointclickAtSourceResult.SvgRegionDto[]> {
  const result = await client.request<
    pointclickAtSource.AtSourceParamsDto,
    pointclickAtSourceResult.AtSourceResultDto
  >('pointclick/at-source', end ? { build, position, end } : { build, position });
  return result.regions;
}

/**
 * The "click → source": resolve `region` to a source position and open it in the editor — a
 * new tab if the target file is not already open, the existing tab focused and scrolled to
 * position if it is (`openFileAtPosition`'s own contract, reused exactly as-is). Through-include
 * support (the "a click inside music defined in an included file opens that included file")
 * needs nothing extra here: `position.uri` already names whichever file `SourceMap` itself
 * resolved the span against — the included file, not necessarily `build`'s entry point — because
 * `lilybuild::pointclick::TexteditUri::to_span` already made that resolution once, in Rust.
 *
 * A `null` result (no correspondence for this region) is a silent no-op, matching the *Error
 * handling*: "a normal, expected `None`, not an error" — there is nothing to navigate to, and
 * nothing to report as having gone wrong.
 */
export async function openRegionAtSource(
  client: BridgeClient,
  lsp: LspClient,
  root: string,
  build: string,
  region: pointclickAtRegion.SvgRegionDto,
  groupId: string,
): Promise<void> {
  const position = await resolveRegionToSource(client, build, region);
  if (!position) {
    return;
  }
  const path = relativeToRoot(monaco.Uri.parse(position.uri).fsPath, root);
  await openFileAtPosition(root, path, position.position, groupId, client, lsp);
}
