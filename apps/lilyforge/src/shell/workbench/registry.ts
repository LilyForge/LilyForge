// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The single source of truth for every
 * major workbench panel's presentation metadata — id, title, the command that focuses it, its
 * navigation group and default dock location, and an optional icon. Everything that used to be a
 * separate hand-written list (`shell/panels/PanelHost.tsx`'s `PANEL_COMPONENTS` keys, its
 * `defaultLayout()` title strings, the new `NavRail`, the new focus commands) reads this instead,
 * so the panel set cannot drift between them (`shell/workbench/registry.test.ts` enforces this).
 *
 * Deliberately Dockview-free: this module owns *what a panel is called and where it belongs*, not
 * *how Dockview lays it out*. `shell/panels/PanelHost.tsx`'s own `DEFAULT_PANEL_LAYOUT` (Dockview
 * `position`/`AddPanelOptions` shapes) is the sibling table that combines with this one by id —
 * keeping Dockview's API surface out of a module `NavRail`/commands also import.
 */

import type { IconName } from '../../design-system/icons.js';

export type WorkbenchGroup = 'project' | 'authoring' | 'inspection' | 'debugging';

export type WorkbenchPanelId =
  | 'sidebar'
  | 'editorArea'
  | 'bottomPanel'
  | 'problems'
  | 'buildManager'
  | 'previewArea'
  | 'grobInspector'
  | 'collisions'
  | 'spacing'
  | 'schemeConsole'
  | 'explanation'
  | 'metadataExplorer'
  | 'search'
  | 'structure'
  | 'artifacts'
  | 'catalog'
  | 'documentation'
  | 'playback';

export interface WorkbenchPanelDescriptor {
  id: WorkbenchPanelId;
  /** An i18n key already used as this panel's Dockview tab title in
   * `shell/panels/PanelHost.tsx` — no new title key invented for this work. */
  titleKey: string;
  commandId: string;
  group: WorkbenchGroup;
  defaultLocation: 'left' | 'main' | 'right' | 'bottom';
  icon?: IconName;
}

function focusCommandId(id: WorkbenchPanelId): string {
  return `workbench.focusPanel.${id}`;
}

/** The minimum: "Project/Search, Authoring/Build, Inspection, and Debugging distinguishable."
 * Order here is the order `NavRail` renders groups in. */
export const WORKBENCH_GROUPS: readonly { id: WorkbenchGroup; titleKey: string }[] = [
  { id: 'project', titleKey: 'shell.navRail.group.project' },
  { id: 'authoring', titleKey: 'shell.navRail.group.authoring' },
  { id: 'inspection', titleKey: 'shell.navRail.group.inspection' },
  { id: 'debugging', titleKey: 'shell.navRail.group.debugging' },
];

export const WORKBENCH_PANELS: readonly WorkbenchPanelDescriptor[] = [
  {
    id: 'sidebar',
    titleKey: 'shell.sidebar.title',
    commandId: focusCommandId('sidebar'),
    group: 'project',
    defaultLocation: 'left',
    icon: 'panel-left',
  },
  {
    id: 'editorArea',
    titleKey: 'shell.editorArea.title',
    commandId: focusCommandId('editorArea'),
    group: 'authoring',
    defaultLocation: 'main',
    icon: 'file-code',
  },
  {
    id: 'previewArea',
    titleKey: 'shell.previewArea.title',
    commandId: focusCommandId('previewArea'),
    group: 'authoring',
    defaultLocation: 'right',
    icon: 'eye',
  },
  {
    id: 'bottomPanel',
    titleKey: 'shell.bottomPanel.output.title',
    commandId: focusCommandId('bottomPanel'),
    group: 'authoring',
    defaultLocation: 'bottom',
    icon: 'terminal',
  },
  {
    // A dock panel of its own, not a tab nested inside the Output panel. The two were previously
    // hosted by one dockview panel *named* "Output" containing an inner `Tabs` whose first tab was
    // also named "Output" — a name colliding with its own parent, and three stacked bands of
    // chrome (dock tab, inner tab, toolbar) before the first line of a build log.
    id: 'problems',
    titleKey: 'shell.bottomPanel.problems.title',
    commandId: focusCommandId('problems'),
    group: 'authoring',
    defaultLocation: 'bottom',
    icon: 'alert-triangle',
  },
  {
    id: 'buildManager',
    titleKey: 'shell.buildManager.title',
    commandId: focusCommandId('buildManager'),
    group: 'authoring',
    defaultLocation: 'bottom',
    icon: 'hammer',
  },
  {
    id: 'grobInspector',
    titleKey: 'shell.grobInspector.title',
    commandId: focusCommandId('grobInspector'),
    group: 'inspection',
    defaultLocation: 'bottom',
    icon: 'search-code',
  },
  {
    id: 'collisions',
    titleKey: 'shell.collisions.title',
    commandId: focusCommandId('collisions'),
    group: 'debugging',
    defaultLocation: 'bottom',
    icon: 'intersect',
  },
  {
    id: 'spacing',
    titleKey: 'shell.spacing.title',
    commandId: focusCommandId('spacing'),
    group: 'debugging',
    defaultLocation: 'bottom',
    icon: 'move-horizontal',
  },
  {
    id: 'schemeConsole',
    titleKey: 'shell.schemeConsole.title',
    commandId: focusCommandId('schemeConsole'),
    group: 'debugging',
    defaultLocation: 'bottom',
    icon: 'terminal-square',
  },
  {
    id: 'explanation',
    titleKey: 'shell.explanation.title',
    commandId: focusCommandId('explanation'),
    group: 'debugging',
    defaultLocation: 'bottom',
    icon: 'message-circle-question',
  },
  {
    id: 'metadataExplorer',
    titleKey: 'shell.metadataExplorer.title',
    commandId: focusCommandId('metadataExplorer'),
    group: 'project',
    defaultLocation: 'bottom',
    icon: 'tags',
  },
  {
    id: 'search',
    titleKey: 'shell.search.title',
    commandId: focusCommandId('search'),
    group: 'project',
    defaultLocation: 'bottom',
    icon: 'search',
  },
  {
    // The document outline and the include
    // tree. Left, beside the Project Explorer, because both answer "where am I in this project"
    // and are read while looking at a file rather than at a build's output.
    id: 'structure',
    titleKey: 'shell.structure.title',
    commandId: focusCommandId('structure'),
    group: 'project',
    defaultLocation: 'left',
    icon: 'list-tree',
  },
  {
    // What this project has produced. In the
    // authoring group and the bottom dock beside the Build Manager, because an artifact is a
    // build's outcome and the two are read one after the other.
    id: 'artifacts',
    titleKey: 'shell.artifacts.title',
    commandId: focusCommandId('artifacts'),
    group: 'authoring',
    defaultLocation: 'bottom',
    icon: 'file-output',
  },
  {
    // The version-matched builtin catalogue.
    // Inspection, beside the Grob Inspector: "what is this grob?" and "what can it take?" are the
    // same question asked from two directions.
    id: 'catalog',
    titleKey: 'shell.catalog.title',
    commandId: focusCommandId('catalog'),
    group: 'inspection',
    defaultLocation: 'bottom',
    icon: 'book',
  },
  {
    // The installed manuals. Authoring,
    // not inspection: the catalogue answers "what can this grob take?" about a score you are
    // debugging, while this answers "how do I write it?" about one you are writing.
    id: 'documentation',
    titleKey: 'shell.documentation.title',
    commandId: focusCommandId('documentation'),
    group: 'authoring',
    defaultLocation: 'bottom',
    icon: 'book-open',
  },
  {
    // The proofreading transport.
    // Authoring, beside the Build Manager and the Artifact Manager: what it plays is the MIDI file
    // the last build of the Preview's target wrote.
    id: 'playback',
    titleKey: 'shell.playback.title',
    commandId: focusCommandId('playback'),
    group: 'authoring',
    defaultLocation: 'bottom',
    icon: 'file-music',
  },
];

export const WORKBENCH_PANELS_BY_ID: Readonly<Record<WorkbenchPanelId, WorkbenchPanelDescriptor>> =
  Object.fromEntries(WORKBENCH_PANELS.map((panel) => [panel.id, panel])) as Record<
    WorkbenchPanelId,
    WorkbenchPanelDescriptor
  >;

/** A `t` function narrow enough to call with a bare key — matches `build/statusPresentation.ts`'s
 * own `Translate` type, the established pattern for this kind of presentation helper. */
type Translate = (key: string) => string;

/** Never call `t(descriptor.titleKey)` directly — `i18next-cli`'s static extractor cannot see a
 * key read from a variable and would prune every `shell.*.title` entry as unused. This is the one
 * place a workbench panel's title is actually looked up. */
export function workbenchPanelTitle(t: Translate, id: WorkbenchPanelId): string {
  switch (id) {
    case 'sidebar':
      return t('shell.sidebar.title');
    case 'editorArea':
      return t('shell.editorArea.title');
    case 'bottomPanel':
      return t('shell.bottomPanel.output.title');
    case 'problems':
      return t('shell.bottomPanel.problems.title');
    case 'buildManager':
      return t('shell.buildManager.title');
    case 'previewArea':
      return t('shell.previewArea.title');
    case 'grobInspector':
      return t('shell.grobInspector.title');
    case 'collisions':
      return t('shell.collisions.title');
    case 'spacing':
      return t('shell.spacing.title');
    case 'schemeConsole':
      return t('shell.schemeConsole.title');
    case 'explanation':
      return t('shell.explanation.title');
    case 'metadataExplorer':
      return t('shell.metadataExplorer.title');
    case 'structure':
      return t('shell.structure.title');
    case 'artifacts':
      return t('shell.artifacts.title');
    case 'catalog':
      return t('shell.catalog.title');
    case 'documentation':
      return t('shell.documentation.title');
    case 'playback':
      return t('shell.playback.title');
    case 'search':
      return t('shell.search.title');
    default:
      return id satisfies never;
  }
}

/** Same reasoning as {@link workbenchPanelTitle}, for `WORKBENCH_GROUPS`. */
export function workbenchGroupTitle(t: Translate, id: WorkbenchGroup): string {
  switch (id) {
    case 'project':
      return t('shell.navRail.group.project');
    case 'authoring':
      return t('shell.navRail.group.authoring');
    case 'inspection':
      return t('shell.navRail.group.inspection');
    case 'debugging':
      return t('shell.navRail.group.debugging');
    default:
      return id satisfies never;
  }
}
