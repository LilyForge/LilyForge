// SPDX-License-Identifier: GPL-3.0-or-later

import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import './i18n/index.js';
import './design-system/index.css';
import { markFirstPaintBoundary, markPerformance } from './performance.js';

async function bootstrap(): Promise<void> {
  // Dynamic sequencing is intentional. Static ESM evaluation walks every dependency before any
  // importer body, which allowed `App`'s `editor.api` dependency to snapshot standalone services
  // before sibling side-effect imports had executed.
  await import('./editor/monaco/registerServices.js');
  const { App } = await import('./app.js');

  markPerformance('frontend-module-ready');
  const container = document.getElementById('root');
  if (!container) {
    throw new Error('lilyforge: #root element is missing from index.html');
  }

  createRoot(container).render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
  markPerformance('react-render-requested');
  markFirstPaintBoundary();
}

void bootstrap();
