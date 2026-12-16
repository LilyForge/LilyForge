// SPDX-License-Identifier: GPL-3.0-or-later

import {
  Tree as AriaTree,
  type TreeProps as AriaTreeProps,
  TreeItem,
  TreeItemContent,
  Collection,
  Virtualizer,
  VisuallyHidden,
  ListLayout,
  Button as AriaButton,
} from 'react-aria-components';
import { ICONS, type IconName } from '../icons.js';
import { useTranslation } from 'react-i18next';
import './Tree.css';

const ChevronRightIcon = ICONS['chevron-right'];
const ChevronDownIcon = ICONS['chevron-down'];

export interface TreeNode {
  id: string;
  label: string;
  /** Drawn before the label. A tree of indented words makes the reader parse every label to learn
   * what kind of thing each row is; an icon answers that before the label is read at all. A branch
   * that supplies none falls back to the open/closed folder pair, since "it has children" is
   * exactly what a folder icon means. */
  icon?: IconName;
  /** Used in place of {@link TreeNode.icon} while the node is expanded — the folder-open half of
   * the pair. Ignored on a leaf. */
  expandedIcon?: IconName;
  children?: readonly TreeNode[];
  /** Rendered after the label — a status badge, an actions button. Presentation only: this
   * primitive never interprets it (the editor's Project Explorer is
   * the first caller, for VCS/diagnostic decorations and a per-row actions menu). */
  decoration?: React.ReactNode;
}

export interface TreeProps extends Omit<AriaTreeProps<TreeNode>, 'children' | 'items'> {
  items: readonly TreeNode[];
  /**
   * Drag-and-drop behaviour, from `react-aria-components`' own `useDragAndDrop`.
   *
   * Optional and opaque: this primitive neither creates it nor interprets it. The Project
   * Explorer supplies one to move files; every other tree in the application
   * omits it and behaves exactly as before, which is the property that makes adding this
   * additive rather than a change to a shared primitive.
   */
  dragAndDropHooks?: AriaTreeProps<TreeNode>['dragAndDropHooks'];
  /** Fixed, and load-bearing: `ListLayout` positions every row at exactly this height, so any row
   * whose content is taller overlaps its neighbour. `Tree.css` keeps rows to one non-wrapping line
   * for that reason; changing this number without checking that still holds is how a file tree
   * ends up with its labels printed on top of each other. */
  rowHeight?: number;
}

/** Resolves one row's glyph. `aria-hidden` throughout: the icon restates the row's own label and
 * its expanded state, both of which `TreeItem` already exposes to assistive technology. */
function NodeIcon({
  node,
  hasChildItems,
  isExpanded,
}: {
  node: TreeNode;
  hasChildItems: boolean;
  isExpanded: boolean;
}): React.JSX.Element | null {
  const name = hasChildItems
    ? (isExpanded ? node.expandedIcon ?? 'folder-open' : node.icon ?? 'folder')
    : node.icon;
  if (!name) {
    return null;
  }
  const Icon = ICONS[name];
  return <Icon aria-hidden="true" className="lf-tree__icon" />;
}

/**
 * An accessible, virtualised tree ("the virtualised tree and table are proven at scale
 * now"). `Virtualizer` + `ListLayout` mean only the rows within the viewport (plus a small
 * overscan `react-aria-components` manages itself) are ever mounted, regardless of how many
 * `items` this component is given — see `Tree.test.tsx` for the 50,000-node proof.
 */
export function Tree({ items, rowHeight = 24, className, ...props }: TreeProps): React.JSX.Element {
  const { t } = useTranslation();
  return (
    <Virtualizer layout={ListLayout} layoutOptions={{ rowHeight }}>
      <AriaTree
        {...props}
        items={items}
        className={['lf-tree', className].filter(Boolean).join(' ')}
      >
        {function renderNode(node: TreeNode) {
          return (
            <TreeItem
              id={node.id}
              textValue={node.label}
              hasChildItems={Boolean(node.children?.length)}
              className="lf-tree__item"
              // Explicit rather than relying on `react-aria-components` setting one: a consumer
              // that needs to identify a row from a DOM event — the Project Explorer's right-click
              // context menu — should not depend on an implementation detail
              // of the library's collection rendering.
              data-key={node.id}
            >
              <TreeItemContent>
                {({ hasChildItems, isExpanded }) => (
                  <span className="lf-tree__row">
                    {props.dragAndDropHooks?.useDraggableItem ? (
                      <VisuallyHidden>
                        <AriaButton slot="drag" aria-label={t('tree.drag', { name: node.label })} />
                      </VisuallyHidden>
                    ) : null}
                    {hasChildItems ? (
                      // A real, generously-sized hit target: `onAction` on the surrounding
                      // `<Tree>` (this primitive's one consumer opens files with it) claims a
                      // press on the row itself, so a folder row's click silently no-ops instead
                      // of expanding — this button is the only way to toggle expansion by mouse.
                      // `stopPropagation` on pointer-down keeps that same press from also
                      // bubbling up to the row's own press handler.
                      <AriaButton
                        slot="chevron"
                        className="lf-tree__chevron"
                        aria-label={isExpanded ? t('tree.collapse') : t('tree.expand')}
                        excludeFromTabOrder
                        onPointerDown={(event) => { event.stopPropagation(); }}
                      >
                        {isExpanded ? (
                          <ChevronDownIcon aria-hidden="true" className="lf-tree__chevron-icon" />
                        ) : (
                          <ChevronRightIcon aria-hidden="true" className="lf-tree__chevron-icon" />
                        )}
                      </AriaButton>
                    ) : (
                      <span className="lf-tree__chevron-spacer" aria-hidden="true" />
                    )}
                    <NodeIcon node={node} hasChildItems={hasChildItems} isExpanded={isExpanded} />
                    {/* `title`, so a label the row is too narrow to show in full is still readable
                        without widening the panel — the row itself never wraps (`Tree.css`), because
                        the virtualiser positions every row at a fixed height and a wrapped label
                        overlaps the row beneath it. */}
                    <span className="lf-tree__label" title={node.label}>{node.label}</span>
                    {node.decoration ? (
                      <span className="lf-tree__decoration">{node.decoration}</span>
                    ) : null}
                  </span>
                )}
              </TreeItemContent>
              {node.children && node.children.length > 0 ? (
                <Collection items={node.children}>{renderNode}</Collection>
              ) : null}
            </TreeItem>
          );
        }}
      </AriaTree>
    </Virtualizer>
  );
}
