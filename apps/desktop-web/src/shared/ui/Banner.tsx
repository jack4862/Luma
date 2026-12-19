import type { ReactNode } from 'react';
import { cx } from '../cx';
import type { Tone } from '../labels';

export interface BannerProps {
  tone?: Tone;
  icon?: ReactNode;
  title: string;
  description?: string;
  actions?: ReactNode;
  className?: string;
}

/** 页头小横幅：TMDB 离线、来源离线、只读模式等非阻塞提醒。 */
export function Banner({ tone = 'brass', icon, title, description, actions, className }: BannerProps) {
  return (
    <div className={cx('banner', `banner--${tone}`, className)} role="status">
      {icon ? <span className="banner__icon">{icon}</span> : null}
      <div className="banner__body">
        <p className="banner__title">{title}</p>
        {description ? <p className="banner__desc">{description}</p> : null}
      </div>
      {actions ? <div className="banner__actions">{actions}</div> : null}
    </div>
  );
}
