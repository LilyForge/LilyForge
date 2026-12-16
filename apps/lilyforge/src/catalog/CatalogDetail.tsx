// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The catalogue's detail pane: everything the installed database records about one entry
 * (canonical name and kind, documentation, expected type, default
 * value and whether it is computed, declaring interface/grob/context, and related entries).
 *
 * # A cross-reference is a link, not a word
 *
 * Every related name here — the interfaces a grob declares, the grobs an interface is on, the
 * contexts a context accepts — selects that entry. That is what makes this a *catalogue* rather
 * than four disconnected tables: the question after "what is `NoteHead`?" is almost always "what is
 * `font-interface`?", and typing it back into the search field is the version of that question the
 * user should not have to ask.
 *
 * # Absent is not empty
 *
 * A description the installation does not carry renders as a stated absence, never as blank space:
 * blank reads as a rendering bug, and "the database has no text for this" is a fact worth saying.
 */

import { useTranslation } from 'react-i18next';
import type { catalogEntryResult } from '@lilyforge/lilybridge-client';

import { useBridgeClient } from '../bridge/BridgeContext.js';
import { Button } from '../design-system/primitives/index.js';
import { EmptyState, StatusChip } from '../design-system/composites/index.js';
import { searchManualsFor } from '../docs/contextualHelp.js';
import { useCatalogStore, type CatalogKind } from '../stores/catalogStore.js';
import './CatalogDetail.css';

export function CatalogDetail(): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const selection = useCatalogStore((store) => store.selection);
  const detail = useCatalogStore((store) => store.detail);
  const select = useCatalogStore((store) => store.select);
  const setQuery = useCatalogStore((store) => store.setQuery);

  function go(kind: CatalogKind, name: string): void {
    if (client) {
      void select(client, { kind, name });
    }
  }

  if (!selection) {
    return (
      <div className="lf-catalog-detail">
        <EmptyState
          icon="info"
          message={t('catalog.noSelection')}
          hint={t('catalog.noSelectionHint')}
        />
      </div>
    );
  }

  if (!detail) {
    return (
      <div className="lf-catalog-detail">
        <p className="lf-catalog-detail__loading">{t('catalog.loading')}</p>
      </div>
    );
  }

  const grob = detail.grob;
  const property = detail.property;
  const iface = detail.interface;
  const context = detail.context;
  // Every field is null when the name is not of the kind that was asked for — an honest "the
  // catalogue does not have this" rather than an invented shell.
  if (!grob && !property && !iface && !context) {
    return (
      <div className="lf-catalog-detail">
        <EmptyState
          icon="unresolved"
          message={t('catalog.unknown', { name: selection.name })}
          hint={t('catalog.unknownHint', { version: detail.version })}
        />
      </div>
    );
  }

  return (
    <div className="lf-catalog-detail">
      <header className="lf-catalog-detail__header">
        <h3 className="lf-catalog-detail__name">{selection.name}</h3>
        <StatusChip tone="info" label={t(KIND_LABEL[selection.kind])} icon={null} />
        <Button
          variant="ghost"
          size="sm"
          onPress={() => {
            searchManualsFor(selection.name);
          }}
        >
          {t('catalog.searchManuals')}
        </Button>
      </header>

      {grob ? (
        <>
          <Description text={grob.description} />
          <Field label={t('catalog.class')} value={grob.class} />
          <Names
            label={t('catalog.interfaces')}
            names={grob.interfaces}
            onSelect={(name) => { go('interface', name); }}
          />
          <Button
            variant="secondary"
            size="sm"
            onPress={() => { setQuery({ grob: grob.name, kind: 'property', text: '' }); }}
          >
            {t('catalog.showAccepted', { count: grob.accepts.length })}
          </Button>
          <Defaults defaults={grob.properties} onSelect={(name) => { go('property', name); }} />
        </>
      ) : null}

      {property ? (
        <>
          <Description text={property.description} />
          <Field label={t('catalog.typePredicate')} value={property['type-predicate']} mono />
          <Names
            label={t('catalog.interfaces')}
            names={property.interfaces}
            onSelect={(name) => { go('interface', name); }}
          />
          <Names
            label={t('catalog.onGrobs')}
            names={property.grobs}
            onSelect={(name) => { go('grob', name); }}
          />
        </>
      ) : null}

      {iface ? (
        <>
          <Description text={iface.description} />
          <Names
            label={t('catalog.bundledProperties')}
            names={iface.properties}
            onSelect={(name) => { go('property', name); }}
          />
          <Names
            label={t('catalog.declaredBy')}
            names={iface.grobs}
            onSelect={(name) => { go('grob', name); }}
          />
        </>
      ) : null}

      {context ? (
        <>
          <Description text={context.description} />
          <Names
            label={t('catalog.accepts')}
            names={context.accepts}
            onSelect={(name) => { go('context', name); }}
          />
          {context['default-child'] ? (
            <Names
              label={t('catalog.defaultChild')}
              names={[context['default-child']]}
              onSelect={(name) => { go('context', name); }}
            />
          ) : null}
          <Field label={t('catalog.aliases')} value={context.aliases.join(', ')} />
        </>
      ) : null}
    </div>
  );
}

function Description({ text }: { text: string }): React.JSX.Element {
  const { t } = useTranslation();
  return text.trim() === '' ? (
    <p className="lf-catalog-detail__absent">{t('catalog.noDescription')}</p>
  ) : (
    <p className="lf-catalog-detail__description">{text}</p>
  );
}

function Field({ label, value, mono }: { label: string; value: string; mono?: boolean }): React.JSX.Element | null {
  if (value.trim() === '') {
    return null;
  }
  return (
    <p className="lf-catalog-detail__field">
      <span className="lf-label-micro">{label}</span>
      <span className={mono ? 'lf-catalog-detail__mono' : undefined}>{value}</span>
    </p>
  );
}

function Names({
  label,
  names,
  onSelect,
}: {
  label: string;
  names: readonly string[];
  onSelect: (name: string) => void;
}): React.JSX.Element | null {
  if (names.length === 0) {
    return null;
  }
  return (
    <section className="lf-catalog-detail__names">
      <h4 className="lf-label-micro">{label}</h4>
      <ul className="lf-catalog-detail__name-list">
        {names.map((name) => (
          <li key={name}>
            <button
              type="button"
              className="lf-catalog-detail__link"
              onClick={() => { onSelect(name); }}
            >
              {name}
            </button>
          </li>
        ))}
      </ul>
    </section>
  );
}

/** A grob's own defaults, with `is-callback` shown rather than folded into the value: the
 * difference between a default a user can reason about statically and one only the engraver
 * knows is exactly what the design asks to be visible. */
function Defaults({
  defaults,
  onSelect,
}: {
  defaults: readonly catalogEntryResult.PropertyDefaultDto[];
  onSelect: (name: string) => void;
}): React.JSX.Element | null {
  const { t } = useTranslation();
  if (defaults.length === 0) {
    return null;
  }
  return (
    <section className="lf-catalog-detail__names">
      <h4 className="lf-label-micro">{t('catalog.defaults')}</h4>
      <ul className="lf-catalog-detail__defaults">
        {defaults.map((entry) => (
          <li key={entry.name}>
            <button
              type="button"
              className="lf-catalog-detail__link"
              onClick={() => { onSelect(entry.name); }}
            >
              {entry.name}
            </button>
            <code className="lf-catalog-detail__mono">{entry.value}</code>
            {entry['is-callback'] ? (
              <StatusChip tone="inferred" label={t('catalog.computed')} />
            ) : null}
          </li>
        ))}
      </ul>
    </section>
  );
}

const KIND_LABEL: Record<CatalogKind, string> = {
  grob: 'catalog.kindGrob',
  property: 'catalog.kindProperty',
  interface: 'catalog.kindInterface',
  context: 'catalog.kindContext',
};
