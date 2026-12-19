import { cx } from '../cx';
import { clampRatio } from '../progress';

export interface ProgressBarProps {
  /** 0..1 */
  ratio: number;
  className?: string;
  /** 纯展示（卡片底部进度）时对读屏隐藏，含义由卡片名称承载。 */
  decorative?: boolean;
  label?: string;
}

export function ProgressBar({ ratio, className, decorative = true, label }: ProgressBarProps) {
  const value = clampRatio(ratio);
  return (
    <span
      className={cx('progress', className)}
      role={decorative ? undefined : 'progressbar'}
      aria-hidden={decorative ? true : undefined}
      aria-label={decorative ? undefined : label}
      aria-valuemin={decorative ? undefined : 0}
      aria-valuemax={decorative ? undefined : 100}
      aria-valuenow={decorative ? undefined : Math.round(value * 100)}
    >
      <span className="progress__fill" style={{ transform: `scaleX(${value})` }} />
    </span>
  );
}
