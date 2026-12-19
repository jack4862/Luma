import { useRef } from 'react';
import type { ReactNode } from 'react';
import { X } from 'lucide-react';
import { cx } from '../cx';
import { useFocusTrap } from '../hooks/useFocusTrap';
import { IconButton } from './Button';

export interface DrawerProps {
  open: boolean;
  title: string;
  onClose: () => void;
  children: ReactNode;
  id: string;
  side?: 'left' | 'right';
  /** overlay 抽屉使用透明遮罩，不压暗视频。 */
  transparentBackdrop?: boolean;
  footer?: ReactNode;
}

/** 侧边抽屉：打开时焦点圈定，关闭后焦点归还触发按钮。 */
export function Drawer({
  open,
  title,
  onClose,
  children,
  id,
  side = 'right',
  transparentBackdrop = false,
  footer,
}: DrawerProps) {
  const panelRef = useRef<HTMLElement>(null);
  useFocusTrap(panelRef, open);

  if (!open) return null;

  return (
    <div
      className={cx('drawer-backdrop', transparentBackdrop && 'drawer-backdrop--clear')}
      onPointerDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <aside
        ref={panelRef}
        className={cx('drawer', `drawer--${side}`)}
        role="dialog"
        aria-modal="true"
        aria-labelledby={`${id}-title`}
        id={id}
      >
        <header className="drawer__head">
          <h2 className="drawer__title" id={`${id}-title`}>
            {title}
          </h2>
          <IconButton label="关闭抽屉" onClick={onClose}>
            <X size={18} aria-hidden="true" />
          </IconButton>
        </header>
        <div className="drawer__body">{children}</div>
        {footer ? <footer className="drawer__foot">{footer}</footer> : null}
      </aside>
    </div>
  );
}
