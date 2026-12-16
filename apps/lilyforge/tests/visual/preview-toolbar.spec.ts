// SPDX-License-Identifier: GPL-3.0-or-later

import { test } from '@playwright/test';

/**
 * The sixth required category: "preview toolbar/overlay controls." Deliberately not
 * implemented in this pass — `PreviewPanel`'s zoom/fit/sync/overlay toolbar only renders once a
 * build with real SVG artifacts exists, which needs `test/mockBridgeClient.ts` fixture responses
 * for `build/run`/`build/fetch-artifact` (real SVG bytes) plus a `useBuildStore`/`useProjectStore`
 * fixture project — meaningfully more fixture-DTO surface than the other five specs in this
 * directory, and not yet verified against the real wire shapes those two methods actually return.
 *
 * `test.fixme` rather than silently omitting the file: this shows up as an acknowledged, tracked
 * gap in every `test:visual` run instead of an absence nothing points at.
 * It is the next scenario to add.
 */
test.fixme('preview toolbar/overlay controls with a real SVG build fixture', () => {
  // Intentionally empty — see the file-level doc comment above.
});
