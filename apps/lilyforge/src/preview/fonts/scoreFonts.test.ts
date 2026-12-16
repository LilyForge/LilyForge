// SPDX-License-Identifier: GPL-3.0-or-later

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { BridgeClient } from '../../bridge/client.js';
import { clearScoreFontCache, withScoreFonts } from './scoreFonts.js';

const SVG = [
  '<svg><text font-family="LilyPond Serif" font-size="2"><tspan>a</tspan></text>',
  '<text font-family="OCR-X" font-weight="bold"><tspan>b</tspan></text>',
  '<text font-family="sans"><tspan>c</tspan></text></svg>',
].join('');

const added: { family: string; weight: string | undefined }[] = [];

class FakeFontFace {
  constructor(
    readonly family: string,
    _source: Uint8Array,
    readonly descriptors: FontFaceDescriptors,
  ) {}

  load(): Promise<this> {
    return Promise.resolve(this);
  }
}

function clientAnswering(request: (families: string[]) => Promise<unknown>): {
  client: BridgeClient;
  calls: string[][];
} {
  const calls: string[][] = [];
  const client = {
    request: (_method: string, params: { families: string[] }) => {
      calls.push(params.families);
      return request(params.families);
    },
  } as unknown as BridgeClient;
  return { client, calls };
}

const faceFor = (family: string) => ({ family, weight: 400, italic: false, 'bytes-base64': 'AAE=' });

beforeEach(() => {
  clearScoreFontCache();
  added.length = 0;
  vi.stubGlobal('FontFace', FakeFontFace);
  Object.defineProperty(document, 'fonts', {
    configurable: true,
    value: {
      add: (face: FakeFontFace) =>
        added.push({ family: face.family, weight: face.descriptors.weight }),
    },
  });
});

afterEach(() => {
  vi.unstubAllGlobals();
  Reflect.deleteProperty(document, 'fonts');
});

describe('withScoreFonts', () => {
  it('loads the fonts the page names and points its text at them', async () => {
    const { client, calls } = clientAnswering((names) =>
      Promise.resolve({
        faces: names.filter((name) => name === 'LilyPond Serif').map(faceFor),
      }),
    );

    const svg = await withScoreFonts(SVG, client);

    expect(calls).toEqual([['LilyPond Serif', 'OCR-X', 'sans']]);
    expect(added).toHaveLength(1);
    const [serif] = added.map((face) => face.family);
    expect(svg).toContain(
      `<text font-family="${String(serif)}, 'LilyPond Serif'" font-size="2">`,
    );
    // An installed font stays under its own name.
    expect(svg).toContain(`<text font-family="'OCR-X'" font-weight="bold">`);
    // `sans` alone is not a family CSS knows.
    expect(svg).toContain('<text font-family="sans-serif">');
  });

  it('asks once for a family however many pages name it', async () => {
    const { client, calls } = clientAnswering((names) =>
      Promise.resolve({ faces: names.map(faceFor) }),
    );

    const [first, second] = await Promise.all([
      withScoreFonts(SVG, client),
      withScoreFonts(SVG, client),
    ]);

    expect(calls).toHaveLength(1);
    expect(first).toBe(second);
  });

  it('keeps the page when the fonts cannot be had, and asks again next time', async () => {
    const { client, calls } = clientAnswering(() => Promise.reject(new Error('no bridge')));

    const svg = await withScoreFonts(SVG, client);
    await withScoreFonts(SVG, client);

    expect(svg).toContain('<tspan>b</tspan>');
    expect(svg).toContain('<text font-family="sans-serif">');
    expect(calls).toHaveLength(2);
  });
});
