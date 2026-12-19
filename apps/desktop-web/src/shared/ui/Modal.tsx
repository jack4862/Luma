import { useEffect, useRef } from 'react';
import type { ReactNode } from 'react';
import { cx } from '../cx';
import { useFocusTrap } from '../hooks/useFocusTrap';

export interface ModalProps {
  open: boolean;
  title: string;
  onClose: () => void;
  children: ReactNode;
  footer?: ReactNode;
  id: string;
  /** 危险操作：标题旁用暖橙强调。 */
  tone?: 'default' | 'risk';
}

/** 模态对话框：焦点圈定，Esc 关闭，关闭后焦点归还。 */
export function Modal({ open, title, onClose, children, footer, id, tone = 'default' }: ModalProps) {
  const panelRef = useRef<HTMLDivElement>(null);
  useFocusTrap(panelRef, open);

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== 'Escape' || event.isComposing) return;
      event.stopPropagation();
      onClose();
    };
    document.addEventListener('keydown', onKeyDown, true);
    return () => document.removeEventListener('keydown', onKeyDown, true);
  }, [open, onClose]);

  if (!open) return null;

  return (
    <div
      className="modal-backdrop"
      onPointerDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div
        ref={panelRef}
        className={cx('modal', tone === 'risk' && 'modal--risk')}
        role="dialog"
        aria-modal="true"
        aria-labelledby={`${id}-title`}
        id={id}
      >
        <h2 className="modal__title" id={`${id}-title`}>
          {title}
        </h2>
        <div className="modal__body">{children}</div>
        {footer ? <div className="modal__foot">{footer}</div> : null}
      </div>
    </div>
  );
}
