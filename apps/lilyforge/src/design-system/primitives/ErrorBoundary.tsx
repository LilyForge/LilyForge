// SPDX-License-Identifier: GPL-3.0-or-later

import { Component, type ComponentType, type ErrorInfo, type ReactNode } from 'react';
import { withTranslation, type WithTranslation } from 'react-i18next';
import { BridgeRequestError } from '@lilyforge/lilybridge-client';
import { log } from '../../log.js';
import { Button } from './Button.js';
import './ErrorBoundary.css';

interface Props extends WithTranslation {
  children: ReactNode;
  /** A short, translated name for the region this boundary guards — included in the log line so
   * a report says which part of the shell broke, never merely "something did". */
  area: string;
}

interface State {
  error: Error | null;
}

/**
 * "An error boundary at the application root, and at each major panel region, rendering a
 * `BridgeError`... in a way a user can act on, never a raw stack trace or an unhandled-promise
 * console error." A class component because React's own error-boundary contract
 * (`getDerivedStateFromError`) has no hook equivalent.
 */
class ErrorBoundaryImpl extends Component<Props, State> {
  override state: State = { error: null };

  static getDerivedStateFromError(error: Error): State {
    return { error };
  }

  override componentDidCatch(error: Error, info: ErrorInfo): void {
    log.error('error-boundary', `caught in ${this.props.area}`, { error, info });
  }

  private readonly retry = (): void => {
    this.setState({ error: null });
  };

  override render(): ReactNode {
    const { error } = this.state;
    if (!error) {
      return this.props.children;
    }

    const { t } = this.props;
    const message =
      error instanceof BridgeRequestError
        ? t(`bridgeError.code.${error.code}`, { defaultValue: error.message })
        : t('errorBoundary.genericMessage');

    return (
      <div className="lf-error-boundary" role="alert">
        <p className="lf-error-boundary__title">{t('errorBoundary.title')}</p>
        <p className="lf-error-boundary__message">{message}</p>
        <Button variant="secondary" onPress={this.retry}>
          {t('errorBoundary.retry')}
        </Button>
      </div>
    );
  }
}

export interface ErrorBoundaryProps {
  children: ReactNode;
  area: string;
}

export const ErrorBoundary: ComponentType<ErrorBoundaryProps> = withTranslation()(
  ErrorBoundaryImpl,
);
