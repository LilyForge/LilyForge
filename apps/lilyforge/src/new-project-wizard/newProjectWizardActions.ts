// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The new-project wizard's own bridge requests — thin
 * projections, matching `grob/grobActions.ts`'s own established discipline.
 */

import type {
  projectTemplatesResult,
  projectCreateFromTemplate,
  projectCreateFromTemplateResult,
} from '@lilyforge/lilybridge-client';
import type { BridgeClient } from '../bridge/client.js';

/** `project/templates` — every real `lilyproject::template::templates()` entry. */
export async function listTemplates(
  client: BridgeClient,
): Promise<projectTemplatesResult.TemplateDto[]> {
  const result = await client.request<undefined, projectTemplatesResult.ListTemplatesResultDto>(
    'project/templates',
    undefined,
  );
  return result.templates;
}

/** `project/create-from-template` — throws a `BridgeRequestError` on refusal (no such template,
 * `into` already exists and is not empty), never silently swallowed: the wizard's own caller must
 * show the exact reason (the error-handling requirement). */
export async function createFromTemplate(
  client: BridgeClient,
  id: string,
  into: string,
  vars: projectCreateFromTemplate.TemplateVarsDto,
): Promise<string[]> {
  const result = await client.request<
    projectCreateFromTemplate.CreateFromTemplateParamsDto,
    projectCreateFromTemplateResult.CreateFromTemplateResultDto
  >('project/create-from-template', { id, into, vars });
  return result.files;
}
