// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Which of a build's artifacts the preview shows as pages.
 */

interface PageCandidate {
  format: string;
  kind: { kind: string };
}

/**
 * The positions, in the build's own artifact list, of the SVG files the preview shows.
 *
 * Those are the score and its pages. `-dcrop` and `-dpreview` write further SVG files beside them,
 * a cut of the whole book and one of its beginning, which are not pages: they are shown only by a
 * build that wrote nothing else to show.
 */
export function scorePageIndices(artifacts: readonly PageCandidate[]): number[] {
  const svg = artifacts.flatMap((artifact, index) =>
    artifact.format === 'svg' ? [{ index, kind: artifact.kind.kind }] : [],
  );
  const pages = svg.filter(({ kind }) => kind === 'score' || kind === 'page');
  return (pages.length > 0 ? pages : svg).map(({ index }) => index);
}
