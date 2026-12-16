#!/usr/bin/env node
// SPDX-License-Identifier: GPL-3.0-or-later

// The two automated security checks, against a real built instance in a real browser (not
// jsdom, which has no CSP enforcement at all):
//
//   1. "No CDN, no remote fonts, no remote code... a network-request audit of a built, running
//      instance (an automated check that the application makes zero outbound network requests
//      during a normal session)."
//   2. "The CSP and allowlist configuration tested against a deliberately crafted malicious
//      payload attempt (an injected script tag in a rendered string, for instance) proving it is
//      blocked."
//
// Run against `npm run preview` (the production build, `vite preview`), not the dev server: a
// production build is what actually ships, and `index.html`'s CSP `meta` tag (mirroring
// `src-tauri/tauri.conf.json`) is what makes check 2 test a real, enforced policy rather than an
// unenforced stand-in — see that file's own comment for why the tag exists at all.

import { chromium } from 'playwright';
import { spawn } from 'node:child_process';
import { setTimeout as delay } from 'node:timers/promises';

const PORT = 4319;
const ORIGIN = `http://localhost:${PORT}`;

// `detached` so `server.pid` is a process-group leader: `npx` is a wrapper, `vite` is its child,
// and killing only the wrapper leaves `vite` alive holding both the port and the inherited stdio
// pipes — which keeps this script's event loop alive with nothing left to do.
function spawnPreviewServer() {
  return spawn('npx', ['vite', 'preview', '--port', String(PORT), '--strictPort'], {
    stdio: ['ignore', 'pipe', 'pipe'],
    detached: true,
  });
}

// Kills the whole group, tolerating a server that has already gone: `ESRCH` here means the thing
// we wanted dead is dead.
function stopPreviewServer(server) {
  if (!server || server.exitCode !== null || server.signalCode !== null) return;
  try {
    process.kill(-server.pid, 'SIGTERM');
  } catch (error) {
    if (error.code !== 'ESRCH') throw error;
  }
}

// Vite colours its ready banner, and the reset lands *between* the word and its colon:
// `ESC[1mLocal ESC[22m:`, with the port wrapped too (`localhost: ESC[1m4319`). Neither `Local:`
// nor the origin is then a literal substring of the raw stream, so the readiness match never
// fired on CI even though the server was up and serving — the 10s timeout below was reporting a
// banner it had already received. Locally the same command is piped, vite suppresses colour, and
// the match succeeds, which is why this only ever failed on a runner.
function stripAnsi(text) {
  // eslint-disable-next-line no-control-regex
  return text.replace(/\u001B\[[0-9;]*[A-Za-z]/g, '');
}

function waitForPreviewServer(server) {
  return new Promise((resolve, reject) => {
    let output = '';
    let timer;
    const settle = (fn, value) => {
      clearTimeout(timer);
      server.stdout.off('data', onData);
      fn(value);
    };
    const onData = (chunk) => {
      output += stripAnsi(chunk.toString());
      if (output.includes('Local:') || output.includes(ORIGIN)) {
        settle(resolve, server);
      }
    };
    server.stdout.on('data', onData);
    server.stderr.on('data', (chunk) => {
      output += stripAnsi(chunk.toString());
    });
    // Also covers a clean `exit 0` that never printed a banner, which would otherwise leave this
    // promise pending forever.
    server.on('exit', (code, signal) => {
      settle(reject, new Error(`vite preview exited with ${code ?? signal}:\n${output}`));
    });
    // A generous, environment-tolerant ceiling — the server itself typically reports ready in
    // well under a second. A plain `setTimeout` rather than `timers/promises`: a promise-based
    // delay stays pending, and keeps the loop alive, even once the server is up.
    timer = setTimeout(() => {
      settle(reject, new Error(`vite preview did not report ready within 10s:\n${output}`));
    }, 10_000);
  });
}

async function auditNetworkRequests(page) {
  /** @type {string[]} */
  const externalRequests = [];
  page.on('request', (request) => {
    const url = new URL(request.url());
    const sameOrigin = url.origin === ORIGIN;
    const isInertScheme = url.protocol === 'data:' || url.protocol === 'blob:';
    if (!sameOrigin && !isInertScheme) {
      externalRequests.push(request.url());
    }
  });

  await page.goto(ORIGIN, { waitUntil: 'networkidle' });
  // Give the app's own startup sequence (bridge connection attempt, which fails gracefully with
  // no Tauri host present — see `src/bridge/client.ts`) a moment to fully settle, since a failed
  // `invoke()` call is exactly the kind of thing that must not silently retry against some other
  // origin.
  await delay(1000);

  if (externalRequests.length > 0) {
    throw new Error(
      `found ${String(externalRequests.length)} request(s) to a non-same-origin destination:\n` +
        externalRequests.map((url) => `  - ${url}`).join('\n'),
    );
  }
  console.log('security-audit: no outbound network requests during a normal session — OK');
}

async function auditCspBlocksInjectedScript(page) {
  const executed = await page.evaluate(() => {
    return new Promise((resolve) => {
      const marker = 'lilyforge-security-audit-xss-marker';
      window[marker] = false;
      const script = document.createElement('script');
      script.textContent = `window['${marker}'] = true;`;
      document.body.appendChild(script);
      // CSP violations are asynchronous (reported as a `securitypolicyviolation` event); a
      // failing script never runs at all, so there is nothing to await except giving the engine
      // a moment to have tried and failed.
      setTimeout(() => {
        resolve(Boolean(window[marker]));
      }, 200);
    });
  });

  if (executed) {
    throw new Error(
      'an injected inline <script> executed — the CSP (index.html / tauri.conf.json) is not blocking it',
    );
  }
  console.log('security-audit: an injected inline <script> was blocked by CSP — OK');
}

async function auditCspAllowsDocumentationFrames(page) {
  const sources = await page.locator('meta[http-equiv="Content-Security-Policy"]').evaluate((meta) => {
    const policy = meta.getAttribute('content') ?? '';
    const frameDirective = policy
      .split(';')
      .map((directive) => directive.trim())
      .find((directive) => directive.startsWith('frame-src '));
    return frameDirective?.split(/\s+/).slice(1) ?? [];
  });
  const required = [
    'lilyforge-docs:',
    'lilyforge-docs://localhost',
    'http://lilyforge-docs.localhost',
  ];
  const missing = required.filter((source) => !sources.includes(source));
  if (missing.length > 0) {
    throw new Error(
      `the CSP meta tag blocks documentation frames; missing frame-src source(s): ${missing.join(', ')}`,
    );
  }
  console.log('security-audit: documentation frame origins are allowed by CSP — OK');
}

async function main() {
  // Spawned before the `try`, awaited inside it: a readiness failure must still reach the
  // `finally` that kills the server, which the previous shape — awaiting the spawn helper on the
  // way in — could not do, because `server` did not exist yet when it threw.
  const server = spawnPreviewServer();
  let browser;
  try {
    await waitForPreviewServer(server);
    browser = await chromium.launch();
    const page = await browser.newPage();
    const cspViolations = [];
    // Chromium logs a blocked directive in prose ("Refused to execute inline script because it
    // violates the following Content Security Policy directive: ..."), not as the hyphenated HTTP
    // header name — matched case-insensitively against both forms so this does not silently stop
    // catching real violations over a future Chromium wording change.
    page.on('console', (message) => {
      if (/content[\s-]security[\s-]policy/i.test(message.text())) {
        cspViolations.push(message.text());
      }
    });

    await auditNetworkRequests(page);
    await auditCspAllowsDocumentationFrames(page);
    await auditCspBlocksInjectedScript(page);

    if (cspViolations.length === 0) {
      throw new Error(
        'expected at least one Content-Security-Policy violation to be reported (from the ' +
          'injected <script> above); none was — the CSP meta tag may not be applied at all.',
      );
    }
  } finally {
    await browser?.close();
    stopPreviewServer(server);
  }
}

main()
  .then(() => process.exit(0))
  .catch((error) => {
    console.error(`security-audit: ${error instanceof Error ? error.message : String(error)}`);
    // `process.exit`, not `process.exitCode`. A gate that hangs is worse than a gate that fails:
    // it reports nothing, and goes on reporting nothing for as long as the job timeout allows.
    process.exit(1);
  });
