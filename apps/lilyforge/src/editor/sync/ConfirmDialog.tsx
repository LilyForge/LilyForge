// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * A confirmation dialog opened *imperatively* (closing a dirty tab, an external-change conflict)
 * rather than by the user pressing a visible trigger — `../../design-system/primitives/
 * Dialog.tsx`'s `DialogTrigger`-coupled API assumes the opposite (trigger and dialog rendered
 * together, opened by pressing the trigger itself), which does not fit "only show this when the
 * tab turns out to be dirty." Built from the same underlying `react-aria-components` primitives
 * `Dialog.tsx` itself uses, just wired for a controlled `isOpen`/`onOpenChange` instead.
 */

import { Dialog as AriaDialog, Heading, Modal, ModalOverlay } from 'react-aria-components';
import { Button } from '../../design-system/primitives/index.js';
import '../../design-system/primitives/Dialog.css';

export interface ConfirmDialogProps {
  isOpen: boolean;
  title: string;
  message: string;
  confirmLabel: string;
  cancelLabel?: string;
  onConfirm: () => void;
  onCancel: () => void;
}

export function ConfirmDialog({
  isOpen,
  title,
  message,
  confirmLabel,
  cancelLabel,
  onConfirm,
  onCancel,
}: ConfirmDialogProps): React.JSX.Element {
  return (
    <ModalOverlay className="lf-dialog__overlay" isOpen={isOpen} isDismissable onOpenChange={(open) => {
      if (!open) {
        onCancel();
      }
    }}>
      <Modal className="lf-dialog__modal">
        <AriaDialog className="lf-dialog">
          <div className="lf-dialog__header">
            <Heading slot="title" className="lf-dialog__title">
              {title}
            </Heading>
          </div>
          <div className="lf-dialog__body">
            <p>{message}</p>
            <div style={{ display: 'flex', justifyContent: 'flex-end', gap: 'var(--space-2)', marginTop: 'var(--space-4)' }}>
              {cancelLabel ? (
                <Button variant="secondary" onPress={onCancel}>
                  {cancelLabel}
                </Button>
              ) : null}
              <Button variant="primary" onPress={onConfirm}>
                {confirmLabel}
              </Button>
            </div>
          </div>
        </AriaDialog>
      </Modal>
    </ModalOverlay>
  );
}
