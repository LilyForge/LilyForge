// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The Metadata Explorer's own bridge request — a thin
 * projection, matching every other feature's `*Actions.ts` file.
 */

import type { projectMetadata, projectMetadataResult } from '@lilyforge/lilybridge-client';
import type { BridgeClient } from '../bridge/client.js';

/** `project/metadata` — `null` when `source` cannot be read or does not parse at all. */
export async function queryProjectMetadata(
  client: BridgeClient,
  source: string,
): Promise<projectMetadataResult.ProjectMetadataDto | null> {
  const result = await client.request<
    projectMetadata.ProjectMetadataParamsDto,
    projectMetadataResult.ProjectMetadataResultDto
  >('project/metadata', { source });
  return result.metadata ?? null;
}
