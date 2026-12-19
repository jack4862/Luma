import type { ReactNode } from 'react';
import { cx } from '../cx';
import type { Tone } from '../labels';

export interface BadgeProps {
  tone?: Tone;
  /** 状态点：在线/稳定用海玻璃绿，待确认用黄铜。 */
  dot?: boolean;
  icon?: ReactNode;
  children: ReactNode;
  className?: string;
}

export function Badge({ tone = 'neutral', dot = false, icon, children, className }: BadgeProps) {
  return (
    <span className={cx('badge', `badge--${tone}`, className)}>
      {dot ? <span className="badge__dot" aria-hidden="true" /> : null}
      {icon}
      <span className="badge__text">{children}</span>
    </span>
  );
}
