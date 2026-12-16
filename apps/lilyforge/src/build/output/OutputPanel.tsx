// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The Output panel: the running build's log if one is
 * queued or in flight, else the most recent finished build's — virtualised, filterable by stream,
 * searchable, with clickable `file:line:column` links opening the editor. Renders whichever
 * elision marker the source already carries (a live `BuildLogDto.elided` count, or the elision
 * line `RawLog::render` already wrote into a finished build's `outcome.log`); never truncates
 * silently on its own.
 */

import { useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useBridgeClient } from '../../bridge/BridgeContext.js';
import { useLspClient } from '../../editor/lsp/LspClientContext.js';
import { useBuildStore } from '../../stores/buildStore.js';
import { useOutputUiStore } from '../../stores/outputUiStore.js';
import { useProjectStore } from '../../stores/projectStore.js';
import { useTabsStore } from '../../editor/tabs/tabsStore.js';
import { openFileAtPosition } from '../../editor/sync/fileSync.js';
import { Button, Input, Select, Table, type TableRow } from '../../design-system/primitives/index.js';
import { findLogLocation, relativeToRoot, linesFromRenderedLog, logRowIds, type DisplayLogLine } from './logLines.js';
import { log } from '../../log.js';
import { EmptyState } from '../../design-system/composites/index.js';
import './OutputPanel.css';

function matchesLevel(text: string, level: string): boolean {
  if (level === 'all') {
    return true;
  }
  // A heuristic over raw text, not a structured field: `LogLineDto` carries no severity of its
  // own (that structure lives in diagnostics, the Problems panel's domain) — this only helps a
  // reader scan a long build log, it never feeds a decision.
  return text.toLowerCase().includes(level);
}

/** The tone a log line is tinted with, from the same raw-text heuristic `matchesLevel` filters on
 * — deliberately the same one, so what the Level filter selects and what the list highlights can
 * never disagree. Like that filter it is a reading aid over unstructured text, never a decision:
 * the structured severities live in diagnostics, which is the Problems panel's domain. */
function lineTone(text: string): 'error' | 'warning' | undefined {
  const lower = text.toLowerCase();
  if (lower.includes('error')) {
    return 'error';
  }
  return lower.includes('warning') ? 'warning' : undefined;
}

function LogLine({ line, root, groupId }: { line: DisplayLogLine; root: string | undefined; groupId: string }): React.JSX.Element {
  const bridgeClient = useBridgeClient();
  const lspClient = useLspClient();
  const location = findLogLocation(line.text);

  if (!location || !bridgeClient || !lspClient) {
    return <span className="lf-output__line-text">{line.text}</span>;
  }

  return (
    <button
      type="button"
      className="lf-output__line-link"
      onClick={() => {
        const path = relativeToRoot(location.path, root);
        openFileAtPosition(root ?? '', path, location, groupId, bridgeClient, lspClient).catch((error: unknown) => {
          log.warn('output-panel', `could not open ${path} from the build log`, error);
        });
      }}
    >
      {line.text}
    </button>
  );
}

export function OutputPanel(): React.JSX.Element {
  const { t } = useTranslation();
  const project = useProjectStore((store) => store.project);
  const queue = useBuildStore((store) => store.queue);
  const history = useBuildStore((store) => store.history);
  const logs = useBuildStore((store) => store.logs);
  const groups = useTabsStore((store) => store.groups);
  const [streamFilter, setStreamFilter] = useState('all');
  const [levelFilter, setLevelFilter] = useState('all');
  const [search, setSearch] = useState('');

  // An Artifact Manager row links to the log of *the build that produced it*,
  // which is usually not the newest one. A pinned build wins over both the running build and the
  // most recent finished one — the user asked for that one specifically — and the banner below is
  // how they get back to following the newest.
  const pinnedBuildId = useOutputUiStore((store) => store.pinnedBuildId);
  const clearPinnedBuild = useOutputUiStore((store) => store.clear);
  const pinned = pinnedBuildId
    ? history.find((entry) => entry.id === pinnedBuildId)
    : undefined;

  const active = pinned ? undefined : queue[0];
  const finished = pinned ?? (!active ? history[0] : undefined);
  const groupId = groups[0]?.id ?? 'primary';

  const { lines, elided } = useMemo(() => {
    if (active) {
      const liveLog = logs[active.id];
      return {
        lines: (liveLog?.lines ?? []).map((entry) => ({ seq: entry.seq, stream: entry.stream, text: entry.text })),
        elided: liveLog?.elided ?? 0,
      };
    }
    if (finished) {
      return { lines: linesFromRenderedLog(finished.outcome.log), elided: 0 };
    }
    return { lines: [], elided: 0 };
  }, [active, finished, logs]);

  const filtered = lines.filter(
    (line) =>
      (streamFilter === 'all' || line.stream === streamFilter) &&
      matchesLevel(line.text, levelFilter) &&
      (search.trim() === '' || line.text.toLowerCase().includes(search.toLowerCase())),
  );

  const rowIds = logRowIds(filtered);
  const rows: TableRow[] = filtered.map((line, index) => ({
    id: rowIds[index] ?? String(line.seq),
    cells: {
      // The tone rides on a wrapper rather than on `LogLine` itself, which renders either a plain
      // span or a link depending on whether the line names a file — one place to tint, not two.
      text: (
        <span className="lf-output__line" data-tone={lineTone(line.text)}>
          <LogLine line={line} root={project?.root} groupId={groupId} />
        </span>
      ),
    },
  }));

  if (!active && !finished) {
    return <EmptyState icon="terminal" message={t('build.output.empty')} />;
  }

  return (
    <div className="lf-output">
      {pinned ? (
        <div className="lf-output__pinned" role="status">
          {t('build.output.pinnedBuild', { id: pinned.id })}
          <Button variant="ghost" size="sm" onPress={clearPinnedBuild}>
            {t('build.output.showLatest')}
          </Button>
        </div>
      ) : null}
      <div className="lf-panel-toolbar lf-output__toolbar">
        <Input
          variant="bare"
          icon="search"
          className="lf-output__search"
          label={t('build.output.search')}
          placeholder={t('build.output.search')}
          value={search}
          onChange={setSearch}
        />
        <Select
          variant="bare"
          label={t('build.output.stream')}
          items={[
            { id: 'all', label: t('build.output.filterAll') },
            // The two stream names are the operating system's, the same in every language.
            { id: 'stdout', label: 'stdout' },
            { id: 'stderr', label: 'stderr' },
          ]}
          value={streamFilter}
          onChange={(key) => { setStreamFilter(String(key)); }}
        />
        <Select
          variant="bare"
          label={t('build.output.level')}
          items={[
            { id: 'all', label: t('build.output.filterAll') },
            { id: 'error', label: t('build.output.levelErrors') },
            { id: 'warning', label: t('build.output.levelWarnings') },
          ]}
          value={levelFilter}
          onChange={(key) => { setLevelFilter(String(key)); }}
        />
      </div>
      {elided > 0 ? (
        <p className="lf-output__elided">{t('build.output.elided', { count: elided })}</p>
      ) : null}
      {rows.length === 0 ? (
        <EmptyState variant="inline" message={t('build.output.noMatches')} />
      ) : (
        <Table
          aria-label={t('build.output.title')}
          columns={[{ id: 'text', label: t('build.output.title') }]}
          rows={rows}
          rowHeight={20}
          // One column, whose heading could only ever repeat the panel's own name back at the
          // reader — and, in a dock group barely 160px tall, do it in a row worth eight log lines.
          showHeader={false}
        />
      )}
    </div>
  );
}
