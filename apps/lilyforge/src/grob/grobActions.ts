// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The `grob`/`geometry` bridge requests: thin
 * projections, no logic beyond parameter passing — the backend does the hit-testing, filtering and
 * source resolution, exactly the same discipline `preview/pointclick/pointClickActions.ts` already
 * established for the point-and-click domain.
 */

import * as monaco from 'monaco-editor/editor/editor.api';
import type {
  geometryScene,
  geometrySceneResult,
  grobHitTest,
  grobHitTestResult,
  grobInspect,
  grobInspectResult,
  grobQuery,
  grobQueryResult,
  grobSource,
  grobSourceResult,
} from '@lilyforge/lilybridge-client';
import type { BridgeClient } from '../bridge/client.js';
import type { LspClient } from '../editor/lsp/LspClient.js';
import { openFileAtPosition } from '../editor/sync/fileSync.js';
import { relativeToRoot } from '../build/output/logLines.js';
import i18next from '../i18n/index.js';
import { useNotificationsStore } from '../stores/notificationsStore.js';

/** `grob/hit-test` — every grob at `point` (in the same SVG-user-unit coordinate space the
 * preview's own overlay primitives already use), nearest/most-relevant first. */
export async function hitTestGrobs(
  client: BridgeClient,
  build: string,
  page: number,
  point: grobHitTest.PointDto,
  radius: number,
): Promise<grobHitTestResult.GrobIdDto[]> {
  const result = await client.request<
    grobHitTest.HitTestParamsDto,
    grobHitTestResult.HitTestResultDto
  >('grob/hit-test', { build, page, point, radius });
  return result.grobs;
}

/** One `grob/hit-test` hit: the grob, and its absolute bounding box when the backend sent one. */
export interface GrobHit {
  grob: grobHitTestResult.GrobIdDto;
  box: grobHitTestResult.RectDto | undefined;
}

/** `grob/hit-test`, keeping each hit's bounding box — for a caller that draws what was hit. The
 * response's `boxes` list is index-aligned with its `grobs` (`HitTestResultDto`'s own doc). */
export async function hitTestGrobHits(
  client: BridgeClient,
  build: string,
  page: number,
  point: grobHitTest.PointDto,
  radius: number,
): Promise<GrobHit[]> {
  const result = await client.request<
    grobHitTest.HitTestParamsDto,
    grobHitTestResult.HitTestResultDto
  >('grob/hit-test', { build, page, point, radius });
  return result.grobs.map((grob, index) => ({ grob, box: result.boxes?.[index] }));
}

/** `grob/inspect` — the full detail view for one grob, `null` for the documented, ordinary "no
 * instrumented data for this build, or this grob is not in it" case, never thrown as an error. */
export async function inspectGrob(
  client: BridgeClient,
  build: string,
  id: grobInspect.GrobIdDto,
): Promise<grobInspectResult.GrobDetailDto | null> {
  const result = await client.request<
    grobInspect.GrobInspectParamsDto,
    grobInspectResult.GrobInspectResultDto
  >('grob/inspect', { build, id });
  return result.detail ?? null;
}

/** `grob/query`'s own filter parameters — every field optional, matching
 * `crates/lilybridge/src/dto/grob.rs::GrobQueryParamsDto`'s own shape (`page`/`measure`/`moment`
 * stay separate from `kind`/`interface` since `groblens::query::QueryFilter` itself has no `page`
 * field). */
export interface GrobQueryFilters {
  kind?: string;
  interface?: string;
  page?: number;
  measure?: number;
  moment?: grobQuery.ProbeMomentDto;
}

/** `grob/query` — every grob matching `filters`, in `GrobId` order. */
export async function queryGrobs(
  client: BridgeClient,
  build: string,
  filters: GrobQueryFilters,
): Promise<grobQueryResult.GrobSummaryDto[]> {
  const result = await client.request<grobQuery.GrobQueryParamsDto, grobQueryResult.GrobQueryResultDto>(
    'grob/query',
    { build, ...filters },
  );
  return result.grobs;
}

/** `grob/source`, the jump to source — `null` for a grob with no known source attachment,
 * never thrown as an error. `via` names the related grob the position was borrowed from, for a
 * grob LilyPond attributes to no source of its own. */
export async function findGrobSource(
  client: BridgeClient,
  build: string,
  id: grobSource.GrobIdDto,
): Promise<grobSourceResult.GrobSourceResultDto> {
  return client.request<grobSource.GrobSourceParamsDto, grobSourceResult.GrobSourceResultDto>(
    'grob/source',
    { build, id },
  );
}

/** Takes the translated title, so that each `i18next.t` call keeps its literal key where the
 * extractor can find it. */
function notify(title: string): void {
  useNotificationsStore.getState().push({ level: 'info', title });
}

/** The jump-to-source, reusing `preview/pointclick/pointClickActions.ts::openRegionAtSource`'s
 * exact pattern: resolve, then hand off to `editor/sync/fileSync.ts::openFileAtPosition` — this
 * function never re-implements "open a file at a position." Unlike a click on empty paper, this is
 * a named command, so it says what happened when it cannot go exactly where it was asked to. */
export async function openGrobAtSource(
  client: BridgeClient,
  lsp: LspClient,
  root: string,
  build: string,
  id: grobSource.GrobIdDto,
  groupId: string,
): Promise<void> {
  const { position, via } = await findGrobSource(client, build, id);
  const grob = id['grob-type'];
  if (!position) {
    notify(i18next.t('grob.source.none', { grob }));
    return;
  }
  if (via) {
    notify(i18next.t('grob.source.borrowed', { grob, via: via['grob-type'] }));
  }
  const path = relativeToRoot(monaco.Uri.parse(position.uri).fsPath, root);
  await openFileAtPosition(root, path, position.position, groupId, client, lsp);
}

/** `geometry/scene` — every overlay primitive for `page`, already culled to `viewport` server-side
 * when one is given (never a client-side filter of an
 * already-fetched full scene). */
export async function fetchOverlayScene(
  client: BridgeClient,
  build: string,
  page: number,
  viewport?: geometryScene.RectDto,
): Promise<geometrySceneResult.OverlaySceneDto> {
  return client.request<geometryScene.GeometrySceneParamsDto, geometrySceneResult.OverlaySceneDto>(
    'geometry/scene',
    { build, page, viewport },
  );
}
