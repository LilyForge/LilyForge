// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The Problems panel: every diagnostic across every
 * open file, aggregated from the exact same merged static-plus-build stream Monaco's own markers
 * render (`diagnosticsMerge.ts`), grouped by file or severity, filterable, click-to-navigate, with
 * an inline quick fix for whichever entries carry one.
 */

import { useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useBridgeClient } from '../../bridge/BridgeContext.js';
import { useLspClient } from '../../editor/lsp/LspClientContext.js';
import { useDiagnosticsStore } from '../../stores/diagnosticsStore.js';
import { useBuildStore } from '../../stores/buildStore.js';
import { useProjectStore } from '../../stores/projectStore.js';
import { useTabsStore } from '../../editor/tabs/tabsStore.js';
import { openFileAtPosition } from '../../editor/sync/fileSync.js';
import { Button, Select } from '../../design-system/primitives/index.js';
import { ICONS } from '../../design-system/icons.js';
import { mergeProblems, groupProblems, type ProblemEntry } from './diagnosticsMerge.js';
import { applyFix } from './applyFix.js';
import { log } from '../../log.js';
import { EmptyState } from '../../design-system/composites/index.js';
import { openContextualHelp } from '../../docs/contextualHelp.js';
import './ProblemsPanel.css';

const SEVERITIES = ['all', 'error', 'warning', 'information', 'hint'] as const;

/** A literal `t()` call per severity — not a template-literal key — for the same reason
 * `build/statusPresentation.ts::statusLabel` uses a switch: `i18next-cli`'s static extractor
 * cannot see a dynamically constructed key. Presentation-only (a label lookup, no branch changes
 * what data means) — see `eslint.config.js`'s own `no-restricted-syntax` comment. */
function severityLabel(t: (key: string) => string, severity: (typeof SEVERITIES)[number]): string {
  /* eslint-disable no-restricted-syntax -- presentation-only: a label lookup over a closed,
     already-decided severity vocabulary (`crates/lilycore/src/diagnostic.rs`'s own `Severity`),
     not a classification decision made here. */
  switch (severity) {
    case 'all':
      return t('build.problems.severityLabel.all');
    case 'error':
      return t('build.problems.severityLabel.error');
    case 'warning':
      return t('build.problems.severityLabel.warning');
    case 'information':
      return t('build.problems.severityLabel.information');
    case 'hint':
      return t('build.problems.severityLabel.hint');
    default:
      return severity;
  }
  /* eslint-enable no-restricted-syntax */
}

function shortUri(uri: string): string {
  try {
    return decodeURIComponent(uri.split('/').pop() ?? uri);
  } catch {
    return uri;
  }
}

const SEVERITY_ICONS = {
  error: ICONS.error,
  warning: ICONS.warning,
  information: ICONS.info,
  hint: ICONS.unresolved,
} as const;

/** The severity, as the one coloured mark on a problem row. `aria-hidden`: the row carries the
 * severity's translated name beside it for assistive technology, so announcing the glyph too would
 * say it twice — and colour is never the sole carrier, which is what keeps this readable in the
 * high-contrast theme. */
function SeverityIcon({ severity }: { severity: keyof typeof SEVERITY_ICONS }): React.JSX.Element {
  const Icon = SEVERITY_ICONS[severity];
  return <Icon aria-hidden="true" className={`lf-problems__severity lf-problems__severity--${severity}`} />;
}

export function ProblemsPanel(): React.JSX.Element {
  const { t } = useTranslation();
  const bridgeClient = useBridgeClient();
  const lspClient = useLspClient();
  const project = useProjectStore((store) => store.project);
  const groups = useTabsStore((store) => store.groups);
  const byUri = useDiagnosticsStore((store) => store.byUri);
  const latestBuild = useBuildStore((store) => store.history[0]);
  const [groupBy, setGroupBy] = useState<'file' | 'severity'>('file');
  const [severityFilter, setSeverityFilter] = useState('all');
  const [sourceFilter, setSourceFilter] = useState('all');

  const entries = useMemo(
    () => mergeProblems(byUri, latestBuild?.outcome.diagnostics),
    [byUri, latestBuild],
  );

  const sources = useMemo(
    () => [...new Set(entries.map((entry) => entry.source))].sort((a, b) => a.localeCompare(b)),
    [entries],
  );

  const filtered = entries.filter(
    (entry) =>
      (severityFilter === 'all' || entry.severity === severityFilter) &&
      (sourceFilter === 'all' || entry.source === sourceFilter),
  );

  const groupedEntries = groupProblems(filtered, groupBy);
  const groupId = groups[0]?.id ?? 'primary';

  function navigate(entry: ProblemEntry): void {
    if (!bridgeClient || !lspClient || !project) {
      return;
    }
    const path = entry.uri.startsWith('file://') ? decodeURIComponent(entry.uri.replace('file://', '')) : entry.uri;
    const relative = path.startsWith(project.root) ? path.slice(project.root.length).replace(/^\/+/, '') : path;
    openFileAtPosition(project.root, relative, entry, groupId, bridgeClient, lspClient).catch((error: unknown) => {
      log.warn('problems-panel', `could not open ${relative}`, error);
    });
  }

  function fix(entry: ProblemEntry, index: number): void {
    if (!bridgeClient || !lspClient || !project) {
      return;
    }
    const chosen = entry.fixes[index];
    if (!chosen) {
      return;
    }
    applyFix(chosen, project.root, groupId, bridgeClient, lspClient).catch((error: unknown) => {
      log.warn('problems-panel', `could not apply fix "${chosen.title}"`, error);
    });
  }

  if (entries.length === 0) {
    return <EmptyState icon="verified" message={t('build.problems.empty')} />;
  }

  return (
    <div className="lf-problems">
      <div className="lf-panel-toolbar lf-problems__toolbar">
        <Select
          variant="bare"
          label={t('build.problems.groupBy')}
          items={[
            { id: 'file', label: t('build.problems.groupByFile') },
            { id: 'severity', label: t('build.problems.groupBySeverity') },
          ]}
          value={groupBy}
          onChange={(key) => { setGroupBy(key === 'severity' ? 'severity' : 'file'); }}
        />
        <Select
          variant="bare"
          label={t('build.problems.severity')}
          items={SEVERITIES.map((severity) => ({ id: severity, label: severityLabel(t, severity) }))}
          value={severityFilter}
          onChange={(key) => { setSeverityFilter(String(key)); }}
        />
        <Select
          variant="bare"
          label={t('build.problems.source')}
          items={[{ id: 'all', label: t('build.problems.allSources') }, ...sources.map((source) => ({ id: source, label: source }))]}
          value={sourceFilter}
          onChange={(key) => { setSourceFilter(String(key)); }}
        />
      </div>
      {groupedEntries.length === 0 ? (
        <EmptyState variant="inline" message={t('build.problems.noMatches')} />
      ) : (
        <ul className="lf-problems__groups">
          {groupedEntries.map((group) => (
            <li key={group.key} className="lf-problems__group">
              <h4 className="lf-problems__group-label">
                {groupBy === 'file'
                  ? shortUri(group.label)
                  : severityLabel(t, group.label as (typeof SEVERITIES)[number])}
                {/* How many problems are under a heading is the first thing a reader wants from a
                    grouped list, and it was the one thing the heading did not say. */}
                <span className="lf-problems__group-count lf-numeric">{group.entries.length}</span>
              </h4>
              <ul className="lf-problems__list">
                {group.entries.map((entry) => (
                  <li key={entry.key} className="lf-problems__row">
                    <button
                      type="button"
                      className="lf-problems__entry"
                      onClick={() => { navigate(entry); }}
                    >
                      {/* A glyph, not the word. `ERROR`/`WARNING`/`INFORMATION` set in uppercase
                          and reserved a 4.5rem column on every row — the widest word deciding the
                          indent of every message in the list — while the group heading directly
                          above was often already saying the same word. The severity's name stays
                          in the accessibility tree, where it is the only place it was ever load-
                          bearing. */}
                      <SeverityIcon severity={entry.severity} />
                      <span className="lf-visually-hidden">{severityLabel(t, entry.severity)}</span>
                      <span className="lf-problems__message" title={entry.message}>{entry.message}</span>
                      <span className="lf-problems__location lf-numeric">
                        {shortUri(entry.uri)}:{entry.line + 1}:{entry.character + 1}
                      </span>
                    </button>
                    {entry.fixes.map((availableFix, index) => (
                      <Button
                        key={availableFix.title}
                        variant="ghost"
                        onPress={() => { fix(entry, index); }}
                      >
                        {availableFix.title}
                      </Button>
                    ))}
                    {entry.help ? (
                      <Button
                        variant="ghost"
                        onPress={() => {
                          if (entry.help) {
                            openContextualHelp(entry.help);
                          }
                        }}
                      >
                        {t('docs.openReference')}
                      </Button>
                    ) : null}
                  </li>
                ))}
              </ul>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
