// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The Metadata Explorer: every `\header` at every
 * level, the `\book`/`\bookpart`/`\score` structure, the statically inferred context hierarchy,
 * and the artifacts the most recent build actually produced — all read-only, all a direct
 * rendering of `project/metadata`'s own `ProjectMetadataDto` (structure/context) and the existing
 * `useBuildStore` history (artifacts; no new artifact fetch, per this domain's own build-outcome
 * data already being tracked there).
 *
 * The source file is always "whichever tab is focused in the editor" (`useActiveSourceUri`, the
 * same convention `trace/provenance`'s own panels already use) — this panel offers no file picker
 * of its own.
 */

import { useEffect } from 'react';
import { useTranslation } from 'react-i18next';
import type { IDockviewPanelProps } from 'dockview-react';
import { useBridgeClient } from '../bridge/BridgeContext.js';
import { useActiveSourceUri } from '../editor/sync/activeSourceUri.js';
import { useBuildStore } from '../stores/buildStore.js';
import { Tree } from '../design-system/primitives/index.js';
import { useMetadataExplorerStore } from './metadataExplorerStore.js';
import { buildStructureTree, buildContextTree } from './metadataTree.js';
import { EmptyState } from '../design-system/composites/index.js';
import './MetadataExplorerPanel.css';

function formatBytes(size: number): string {
  if (size < 1024) {
    return `${String(size)} B`;
  }
  const kib = size / 1024;
  if (kib < 1024) {
    return `${kib.toFixed(1)} KiB`;
  }
  return `${(kib / 1024).toFixed(1)} MiB`;
}

export function MetadataExplorerPanel(_props: IDockviewPanelProps): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const source = useActiveSourceUri();
  const mostRecentBuild = useBuildStore((store) => store.history[0]);

  const storeSource = useMetadataExplorerStore((store) => store.source);
  const setSource = useMetadataExplorerStore((store) => store.setSource);
  const status = useMetadataExplorerStore((store) => store.status);
  const metadata = useMetadataExplorerStore((store) => store.metadata);
  const load = useMetadataExplorerStore((store) => store.load);

  useEffect(() => {
    setSource(source ?? null);
  }, [source, setSource]);

  useEffect(() => {
    if (storeSource && client) {
      void load(client);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [storeSource, client]);

  if (!source) {
    return (
      <EmptyState icon="tags" message={t('debugger.metadata.noFile')} />
    );
  }

  return (
    <div className="lf-metadata-explorer">
      {status === 'loading' ? (
        <p>{t('debugger.metadata.loading')}</p>
      ) : status === 'unparseable' ? (
        <p>{t('debugger.metadata.unparseable')}</p>
      ) : status === 'error' ? (
        <p>{t('debugger.metadata.error')}</p>
      ) : metadata ? (
        <>
          <section className="lf-metadata-explorer__section">
            <h3 className="lf-label-micro">{t('debugger.metadata.structureTitle')}</h3>
            {buildStructureTree(metadata).length === 0 ? (
              <EmptyState variant="inline" message={t('debugger.metadata.structureEmpty')} />
            ) : (
              <div className="lf-metadata-explorer__tree">
                <Tree
                  aria-label={t('debugger.metadata.structureTitle')}
                  items={buildStructureTree(metadata)}
                  selectionMode="none"
                />
              </div>
            )}
          </section>

          <section className="lf-metadata-explorer__section">
            <h3 className="lf-label-micro">{t('debugger.metadata.contextTitle')}</h3>
            {!metadata['context-tree'] ? (
              <EmptyState variant="inline" message={t('debugger.metadata.contextUnavailable')} />
            ) : metadata['context-tree'].nodes.length === 0 ? (
              <EmptyState variant="inline" message={t('debugger.metadata.contextEmpty')} />
            ) : (
              <div className="lf-metadata-explorer__tree">
                <Tree
                  aria-label={t('debugger.metadata.contextTitle')}
                  items={buildContextTree(metadata['context-tree'].nodes)}
                  selectionMode="none"
                />
              </div>
            )}
          </section>

          <section className="lf-metadata-explorer__section">
            <h3 className="lf-label-micro">{t('debugger.metadata.artifactsTitle')}</h3>
            {!mostRecentBuild || mostRecentBuild.outcome.artifacts.length === 0 ? (
              <EmptyState variant="inline" message={t('debugger.metadata.artifactsEmpty')} />
            ) : (
              <ul className="lf-metadata-explorer__artifacts">
                {mostRecentBuild.outcome.artifacts.map((artifact) => (
                  <li key={artifact.id}>
                    <span className="lf-metadata-explorer__artifact-kind">{artifact.kind.kind}</span>
                    <span className="lf-metadata-explorer__artifact-format">{artifact.format}</span>
                    <span className="lf-metadata-explorer__artifact-size">
                      {formatBytes(artifact.size)}
                    </span>
                  </li>
                ))}
              </ul>
            )}
          </section>
        </>
      ) : (
        <EmptyState icon="tags" message={t('debugger.metadata.empty')} />
      )}
    </div>
  );
}
