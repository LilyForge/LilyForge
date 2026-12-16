// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * A list of strings, edited one row at a time (the include paths, exclusions and tags).
 *
 * # Why rows rather than a comma-separated field
 *
 * Every one of these lists holds values that can legitimately contain a comma or a space — a glob
 * like `{a,b}/*.ly`, a tag with a space in it, a path on Windows. A single text field would have to
 * pick a separator and then be wrong about it, and the manifest's own representation is a TOML
 * array of strings, not a joined string. One row per value is the shape the data already has.
 */

import { useTranslation } from 'react-i18next';

import { Button, Input } from '../design-system/primitives/index.js';
import './StringListField.css';

export interface StringListFieldProps {
  label: string;
  description?: string;
  values: readonly string[];
  onChange: (values: string[]) => void;
}

export function StringListField({
  label,
  description,
  values,
  onChange,
}: StringListFieldProps): React.JSX.Element {
  const { t } = useTranslation();
  return (
    <div className="lf-string-list" role="group" aria-label={label}>
      <span className="lf-label-micro">{label}</span>
      {description ? <p className="lf-string-list__description">{description}</p> : null}
      <ul className="lf-string-list__rows">
        {values.map((value, index) => (
          // Indexed keys, deliberately: the values are not identities — two rows may legitimately
          // hold the same string while the user is typing, and keying by value would collapse them.
          <li key={index} className="lf-string-list__row">
            <Input
              label={t('manifest.listItem', { label, index: index + 1 })}
              value={value}
              onChange={(next) => {
                const copy = [...values];
                copy[index] = next;
                onChange(copy);
              }}
            />
            <Button
              variant="ghost"
              size="sm"
              onPress={() => { onChange(values.filter((_, at) => at !== index)); }}
            >
              {t('manifest.removeItem')}
            </Button>
          </li>
        ))}
      </ul>
      <Button variant="secondary" size="sm" onPress={() => { onChange([...values, '']); }}>
        {t('manifest.addItem')}
      </Button>
    </div>
  );
}
