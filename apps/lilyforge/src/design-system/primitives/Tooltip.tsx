// SPDX-License-Identifier: GPL-3.0-or-later

import {
  TooltipTrigger,
  Tooltip as AriaTooltip,
  type TooltipProps as AriaTooltipProps,
  OverlayArrow,
} from 'react-aria-components';
import './Tooltip.css';

export interface TooltipProps extends Omit<AriaTooltipProps, 'children'> {
  content: React.ReactNode;
  children: React.ReactElement;
  delay?: number;
}

export function Tooltip({ content, children, delay = 400, ...props }: TooltipProps): React.JSX.Element {
  return (
    <TooltipTrigger delay={delay}>
      {children}
      <AriaTooltip {...props} className="lf-tooltip">
        <OverlayArrow>
          <svg width={8} height={8} viewBox="0 0 8 8" className="lf-tooltip__arrow">
            <path d="M0 0 L4 4 L8 0" />
          </svg>
        </OverlayArrow>
        {content}
      </AriaTooltip>
    </TooltipTrigger>
  );
}
