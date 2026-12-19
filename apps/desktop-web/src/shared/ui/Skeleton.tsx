import type { CSSProperties } from 'react';
import { cx } from '../cx';

export interface SkeletonProps {
  className?: string;
  style?: CSSProperties;
}

/** 骨架块：尺寸由外层布局决定，保证与真实布局同尺寸。 */
export function Skeleton({ className, style }: SkeletonProps) {
  return <span className={cx('skeleton', className)} style={style} aria-hidden="true" />;
}

export interface SkeletonLinesProps {
  count: number;
  className?: string;
}

export function SkeletonLines({ count, className }: SkeletonLinesProps) {
  return (
    <span className={cx('skeleton-lines', className)} aria-hidden="true">
      {Array.from({ length: count }, (_, index) => (
        <Skeleton key={index} className="skeleton-lines__line" />
      ))}
    </span>
  );
}
