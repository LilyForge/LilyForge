// SPDX-License-Identifier: GPL-3.0-or-later

/** A single-text-field prompt, opened imperatively — same reasoning and the same underlying
 * `react-aria-components` primitives as `../../editor/sync/ConfirmDialog.tsx`, generalised with
 * one `Input`. Used for every file operation that needs a name: create, rename, move. */

import { useState } from 'react';
import { Dialog as AriaDialog, Heading, Modal, ModalOverlay } from 'react-aria-components';
import { Button, Input } from '../../design-system/primitives/index.js';
import '../../design-system/primitives/Dialog.css';

export interface PromptDialogProps {
  isOpen: boolean;
  title: string;
  label: string;
  initialValue?: string;
  confirmLabel: string;
  cancelLabel: string;
  onConfirm: (value: string) => void;
  onCancel: () => void;
}

export function PromptDialog({
  isOpen,
  title,
  label,
  initialValue = '',
  confirmLabel,
  cancelLabel,
  onConfirm,
  onCancel,
}: PromptDialogProps): React.JSX.Element {
  const [value, setValue] = useState(initialValue);

  return (
    <ModalOverlay
      className="lf-dialog__overlay"
      isOpen={isOpen}
      isDismissable
      onOpenChange={(open) => {
        if (!open) {
          onCancel();
        }
      }}
    >
      <Modal className="lf-dialog__modal">
        <AriaDialog className="lf-dialog">
          <div className="lf-dialog__header">
            <Heading slot="title" className="lf-dialog__title">
              {title}
            </Heading>
          </div>
          <form
            className="lf-dialog__body"
            onSubmit={(event) => {
              event.preventDefault();
              if (value.trim()) {
                onConfirm(value.trim());
                setValue(initialValue);
              }
            }}
          >
            <Input label={label} value={value} onChange={setValue} autoFocus />
            <div
              style={{
                display: 'flex',
                justifyContent: 'flex-end',
                gap: 'var(--space-2)',
                marginTop: 'var(--space-4)',
              }}
            >
              <Button variant="secondary" onPress={onCancel} type="button">
                {cancelLabel}
              </Button>
              <Button variant="primary" type="submit">
                {confirmLabel}
              </Button>
            </div>
          </form>
        </AriaDialog>
      </Modal>
    </ModalOverlay>
  );
}
