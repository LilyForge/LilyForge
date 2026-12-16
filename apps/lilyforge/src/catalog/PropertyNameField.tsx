// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * A property-name field with **completion and validation from the installed catalogue**.
 *
 * # Why the two fields that take a property name need this
 *
 * "Trace property by name" (`property-viewer/snapshot/PropertySnapshotTable.tsx`) and the Override
 * Generator's own intent form both ask the user to type a LilyPond property from memory, and both
 * answered a typo the same way they answered a real property: with an empty result. The
 * information that would have said "there is no such property on this grob at 2.24.4" was already
 * in the installed database; nothing routed it to the field.
 *
 * # Validation says, it does not block
 *
 * An unknown name is reported and the field still submits. A property may be legitimate on a
 * LilyPond newer than the database this build matched, or on a grob whose interface closure the
 * catalogue records imperfectly; refusing the query would make the tool wrong in exactly the cases
 * where the user knows more than the catalogue does. The wording is "clear unsupported/
 * unknown states", not "reject".
 *
 * # The suggestions are the grob's own
 *
 * When a grob is in scope, `catalog/search { grob }` returns its interface closure — what
 * `\override` actually accepts — rather than every property in the release. That is the difference
 * between a useful completion list and a thousand-row one.
 */

import { useEffect, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ListBox, ListBoxItem } from 'react-aria-components';
import type { catalogSearch, catalogSearchResult } from '@lilyforge/lilybridge-client';

import { useBridgeClient } from '../bridge/BridgeContext.js';
import { Input } from '../design-system/primitives/index.js';
import { StatusChip } from '../design-system/composites/index.js';
import { log } from '../log.js';
import './PropertyNameField.css';

/** How long the field must be quiet before asking. The database is embedded and the search is
 * in-process, so this only avoids a request per keystroke. */
const DEBOUNCE_MS = 150;

/** How many suggestions to show. A closure is dozens of properties; a list longer than this is
 * scrolled rather than read, and the user should type one more character instead. */
const LIMIT = 12;

export interface PropertyNameFieldProps {
  label: string;
  description?: string;
  placeholder?: string;
  value: string;
  onChange: (value: string) => void;
  /** Scope suggestions and validation to one grob's interface closure. Omit for the whole
   * release's property vocabulary. */
  grob?: string;
  className?: string;
}

export function PropertyNameField({
  label,
  description,
  placeholder,
  value,
  onChange,
  grob,
  className,
}: PropertyNameFieldProps): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const listId = useId();
  const [suggestions, setSuggestions] = useState<readonly catalogSearchResult.CatalogEntryDto[]>([]);
  const [version, setVersion] = useState('');
  const [open, setOpen] = useState(false);
  const closeTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => { clearTimeout(closeTimer.current); }, []);

  // The *first* dotted segment is the property; `bound-details.left.text` is one property with a
  // path into its value, and the catalogue knows `bound-details`, not the path.
  const head = value.split('.')[0] ?? '';

  useEffect(() => {
    if (!client || head.trim() === '') {
      return;
    }
    const timer = setTimeout(() => {
      client
        .request<catalogSearch.CatalogSearchParamsDto, catalogSearchResult.CatalogSearchResultDto>(
          'catalog/search',
          { text: head, kind: 'property', grob: grob ?? null, limit: LIMIT },
        )
        .then((result) => {
          setSuggestions(result.entries);
          setVersion(result.version);
        })
        .catch((error: unknown) => {
          // No catalogue is an ordinary state — no toolchain resolved yet, no embedded database
          // for the pinned release. The field keeps working without completion.
          log.debug('catalog', 'no property suggestions available', error);
          setSuggestions([]);
        });
    }, DEBOUNCE_MS);
    return () => { clearTimeout(timer); };
  }, [client, head, grob]);

  const exact = suggestions.some((entry) => entry.name === head);
  // Only claim "not in the catalogue" once there is an answer to claim it from: before the first
  // response, silence is honest and a red chip is not.
  const judged = head.trim() !== '' && version !== '';

  return (
    <div className={['lf-property-field', className].filter(Boolean).join(' ')}>
      <Input
        label={label}
        description={description}
        placeholder={placeholder}
        value={value}
        onChange={(next) => {
          clearTimeout(closeTimer.current);
          onChange(next);
          setOpen(true);
        }}
        onBlur={() => {
          // Deferred so a click on a suggestion lands before the list is removed from the DOM.
          clearTimeout(closeTimer.current);
          closeTimer.current = setTimeout(() => { setOpen(false); }, 120);
        }}
      />
      {judged ? (
        <StatusChip
          tone={exact ? 'verified' : 'unresolved'}
          label={
            exact
              ? t('catalog.propertyKnown', { version })
              : t('catalog.propertyUnknown', { version })
          }
          detail={exact ? undefined : t('catalog.propertyUnknownDetail')}
        />
      ) : null}
      {open && suggestions.length > 0 && !exact ? (
        <ListBox
          id={listId}
          aria-label={t('catalog.suggestions')}
          items={suggestions}
          selectionMode="none"
          className="lf-property-field__suggestions"
          onAction={(key) => {
            onChange(String(key));
            setOpen(false);
          }}
        >
          {(entry) => (
            <ListBoxItem id={entry.name} textValue={entry.name} className="lf-property-field__suggestion">
              <span className="lf-property-field__suggestion-name">{entry.name}</span>
              {entry.summary ? (
                <span className="lf-property-field__suggestion-summary">{entry.summary}</span>
              ) : null}
            </ListBoxItem>
          )}
        </ListBox>
      ) : null}
    </div>
  );
}
