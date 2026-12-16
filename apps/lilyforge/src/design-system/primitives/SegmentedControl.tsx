// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * One choice among two to four short options, all visible at once — the rendering a `Select` hides
 * behind a click. For a handful of mutually exclusive values whose names are a word each (a tab
 * width, a backend, a scope); a longer or open-ended list stays a `Select`.
 *
 * Built on `ToggleButtonGroup` with single, non-empty selection: arrow keys move between options,
 * and exactly one is always pressed.
 */

import { ToggleButton, ToggleButtonGroup, type Key } from 'react-aria-components';
import './SegmentedControl.css';

export interface SegmentedOption {
  id: string;
  label: React.ReactNode;
}

export interface SegmentedControlProps {
  /** The group's accessible name. */
  'aria-label': string;
  options: readonly SegmentedOption[];
  value: string;
  onChange: (value: string) => void;
  isDisabled?: boolean;
  className?: string;
}

export function SegmentedControl({
  options,
  value,
  onChange,
  isDisabled,
  className,
  ...aria
}: SegmentedControlProps): React.JSX.Element {
  return (
    <ToggleButtonGroup
      aria-label={aria['aria-label']}
      selectionMode="single"
      disallowEmptySelection
      selectedKeys={[value]}
      isDisabled={isDisabled}
      onSelectionChange={(keys: Set<Key>) => {
        const [next] = [...keys];
        if (next !== undefined && String(next) !== value) {
          onChange(String(next));
        }
      }}
      className={['lf-segmented', className].filter(Boolean).join(' ')}
    >
      {options.map((option) => (
        <ToggleButton key={option.id} id={option.id} className="lf-segmented__option">
          {option.label}
        </ToggleButton>
      ))}
    </ToggleButtonGroup>
  );
}
