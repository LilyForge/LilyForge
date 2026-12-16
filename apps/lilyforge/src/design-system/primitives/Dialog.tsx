// SPDX-License-Identifier: GPL-3.0-or-later

import {
  DialogTrigger,
  Dialog as AriaDialog,
  Modal,
  ModalOverlay,
  Heading,
  Button,
  type DialogProps as AriaDialogProps,
} from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { ICONS } from '../icons.js';
import './Dialog.css';

const CloseIcon = ICONS.close;

export interface DialogProps extends Omit<AriaDialogProps, 'children'> {
  title: string;
  trigger: React.ReactElement;
  children: React.ReactNode | ((close: () => void) => React.ReactNode);
  isDismissable?: boolean;
}

/** The × in a dialog's header, shared with the dialogs that compose their own overlay (they open
 * from a store rather than from a trigger), so every dialog closes from the same place. */
export function DialogCloseButton({ onPress }: { onPress: () => void }): React.JSX.Element {
  const { t } = useTranslation();
  return (
    <Button className="lf-dialog__close" onPress={onPress} aria-label={t('common.close', 'Close')}>
      <CloseIcon aria-hidden="true" className="lf-dialog__close-icon" />
    </Button>
  );
}

export function Dialog({
  title,
  trigger,
  children,
  isDismissable = true,
  ...props
}: DialogProps): React.JSX.Element {
  return (
    <DialogTrigger>
      {trigger}
      <ModalOverlay className="lf-dialog__overlay" isDismissable={isDismissable}>
        <Modal className="lf-dialog__modal">
          <AriaDialog {...props} className="lf-dialog">
            {({ close }) => (
              <>
                <div className="lf-dialog__header">
                  <Heading slot="title" className="lf-dialog__title">
                    {title}
                  </Heading>
                  <DialogCloseButton onPress={close} />
                </div>
                <div className="lf-dialog__body">
                  {typeof children === 'function' ? children(close) : children}
                </div>
              </>
            )}
          </AriaDialog>
        </Modal>
      </ModalOverlay>
    </DialogTrigger>
  );
}
