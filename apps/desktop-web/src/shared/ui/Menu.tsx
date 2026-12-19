import { useRef } from 'react';
import type { ReactNode } from 'react';
import { cx } from '../cx';
import { useFocusTrap } from '../hooks/useFocusTrap';

export interface MenuProps {
  open: boolean;
  title: string;
  onClose: () => void;
  children: ReactNode;
  id: string;
  /** 菜单在控件上方弹出（播放器底栏）。 */
  placement?: 'above' | 'below';
  className?: string;
}

/** 弹出菜单：role=menu，打开时焦点圈定。 */
export function Menu({ open, title, onClose, children, id, placement = 'above', className }: MenuProps) {
  const panelRef = useRef<HTMLDivElement>(null);
  useFocusTrap(panelRef, open);

  if (!open) return null;

  return (
    <div
      className={cx('menu-backdrop', `menu-backdrop--${placement}`)}
      onPointerDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div
        ref={panelRef}
        className={cx('menu', className)}
        role="menu"
        aria-label={title}
        id={id}
      >
        <p className="menu__title">{title}</p>
        {children}
      </div>
    </div>
  );
}

export interface MenuItemProps {
  selected?: boolean;
  onSelect: () => void;
  children: ReactNode;
  description?: string;
}

/** 单选菜单项。 */
export function MenuItem({ selected = false, onSelect, children, description }: MenuItemProps) {
  return (
    <button
      type="button"
      className={cx('menu__item', selected && 'menu__item--selected')}
      role="menuitemradio"
      aria-checked={selected}
      onClick={onSelect}
    >
      <span className="menu__item-label">{children}</span>
      {description ? <span className="menu__item-desc">{description}</span> : null}
    </button>
  );
}
