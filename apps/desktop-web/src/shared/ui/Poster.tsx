import { useEffect, useState } from 'react';
import { cx } from '../cx';
import { buildImageUrl, fallbackColor, initialOf } from '../image';

export type PosterRatio = '2/3' | '16/9';

/** 图片下载任务与列表刷新存在先后竞争：首次 404 后按退避重试，下载完成后自动显示。 */
const RETRY_DELAYS_MS = [700, 1200, 2000, 3500, 5000];

export interface PosterProps {
  imageBaseUrl: string;
  posterKey: string | null;
  title: string;
  dominantColor: string | null;
  ratio?: PosterRatio;
  className?: string;
}

/**
 * 封面：只走自定义协议；加载失败或无 key 时用主色块 + 首字占位，
 * 不出现破图 icon。aspect-ratio 固定，列表不因图片加载而跳动。
 */
export function Poster({
  imageBaseUrl,
  posterKey,
  title,
  dominantColor,
  ratio = '2/3',
  className,
}: PosterProps) {
  const url = buildImageUrl(imageBaseUrl, posterKey);
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    setFailed(false);
    setAttempt(0);
  }, [url]);

  useEffect(() => {
    if (!failed || url === null || attempt >= RETRY_DELAYS_MS.length) return;
    const timer = window.setTimeout(() => {
      setAttempt((n) => n + 1);
      setFailed(false);
    }, RETRY_DELAYS_MS[attempt]);
    return () => window.clearTimeout(timer);
  }, [failed, url, attempt]);

  const showImage = url !== null && !failed;
  const src = url === null ? null : attempt > 0 ? `${url}?retry=${attempt}` : url;

  return (
    <span
      className={cx('poster', `poster--${ratio === '2/3' ? 'portrait' : 'landscape'}`, className)}
      style={{ backgroundColor: fallbackColor(dominantColor) }}
    >
      {showImage ? (
        <img
          className="poster__img"
          src={src ?? undefined}
          alt=""
          loading="lazy"
          decoding="async"
          draggable={false}
          onError={() => setFailed(true)}
        />
      ) : (
        <span className="poster__initial" aria-hidden="true">
          {initialOf(title)}
        </span>
      )}
    </span>
  );
}
