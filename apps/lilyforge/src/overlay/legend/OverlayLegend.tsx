// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The Geometry Overlay's legend and per-layer toggles:
 * one row per layer, a swatch matching `GeometryOverlayLayer.css`'s own colours, and a checkbox
 * driving `overlayStore`'s visibility state — the same store `GeometryOverlayLayer` reads from, so
 * toggling here is exactly and only a presentation change (no re-fetch: the full scene is already
 * in hand, only which of it is drawn changes). The last row switches the preview's hover card
 * (`preview/hover/`) on and off — not a layer, but the same kind of "what the overlay shows" choice.
 */

import { useTranslation } from 'react-i18next';
import { Checkbox } from '../../design-system/primitives/index.js';
import { OVERLAY_LAYERS, useOverlayStore, type OverlayLayer } from '../overlayStore.js';
import './OverlayLegend.css';

const LAYER_LABEL_KEYS: Record<OverlayLayer, string> = {
  extents: 'overlay.layer.extents',
  skylines: 'overlay.layer.skylines',
  parentage: 'overlay.layer.parentage',
  references: 'overlay.layer.references',
};

export function OverlayLegend(): React.JSX.Element {
  const { t } = useTranslation();
  const visible = useOverlayStore((store) => store.visible);
  const toggleLayer = useOverlayStore((store) => store.toggleLayer);
  const hoverInfo = useOverlayStore((store) => store.hoverInfo);
  const toggleHoverInfo = useOverlayStore((store) => store.toggleHoverInfo);

  return (
    <ul className="lf-overlay-legend" aria-label={t('overlay.legend.title')}>
      {OVERLAY_LAYERS.map((layer) => (
        <li key={layer} className="lf-overlay-legend__row">
          <Checkbox
            isSelected={visible[layer]}
            onChange={() => {
              toggleLayer(layer);
            }}
            label={
              <>
                <span className={`lf-overlay-legend__swatch lf-overlay-legend__swatch--${layer}`} />
                {t(LAYER_LABEL_KEYS[layer])}
              </>
            }
          />
        </li>
      ))}
      <li className="lf-overlay-legend__row lf-overlay-legend__row--hover">
        <Checkbox
          isSelected={hoverInfo}
          onChange={toggleHoverInfo}
          label={t('overlay.hoverInfo')}
        />
      </li>
    </ul>
  );
}
