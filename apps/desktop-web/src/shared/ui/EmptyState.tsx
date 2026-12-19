import type { ReactNode } from 'react';

export interface EmptyStateProps {
  icon?: ReactNode;
  title: string;
  description: string;
  /** 每种空态只给一个主要动作。 */
  primaryAction?: ReactNode;
  secondaryAction?: ReactNode;
}

export function EmptyState({
  icon,
  title,
  description,
  primaryAction,
  secondaryAction,
}: EmptyStateProps) {
  return (
    <section className="empty-state">
      {icon ? <div className="empty-state__icon">{icon}</div> : null}
      <h2 className="empty-state__title">{title}</h2>
      <p className="empty-state__desc">{description}</p>
      <div className="empty-state__actions">
        {primaryAction}
        {secondaryAction}
      </div>
    </section>
  );
}
