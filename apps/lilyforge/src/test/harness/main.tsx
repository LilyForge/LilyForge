// SPDX-License-Identifier: GPL-3.0-or-later

import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import '../../design-system/index.css';

async function bootstrap(): Promise<void> {
  await import('../../editor/monaco/registerServices.js');
  const { WorkbenchHarness } = await import('./WorkbenchHarness.js');
  const container = document.getElementById('root');
  if (!container) {
    throw new Error('lilyforge harness: #root element is missing from harness.html');
  }

  createRoot(container).render(
    <StrictMode>
      <WorkbenchHarness />
    </StrictMode>,
  );
}

void bootstrap();
