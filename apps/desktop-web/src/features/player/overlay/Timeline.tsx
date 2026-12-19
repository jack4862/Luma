import { useEffect, useRef, useState } from 'react';
import type { KeyboardEvent, PointerEvent } from 'react';
import { useQuery } from '@tanstack/react-query';
import type { ChapterInfo } from '../../../bindings';
import { cx } from '../../../shared/cx';
import { formatTimecode } from '../../../shared/format';
import { ipc } from '../../../shared/ipc';
import { positionOfRatio, progressValueText, ratioOf } from '../../../shared/progress';
import { queryKeys } from '../../../shared/queryKeys';

export interface TimelineProps {
  /** 当前播放会话；用于按时间点抓取预览帧。 */
  sessionId: string | null;
  /** 当前显示位置：拖动中为拖动值，seek 确认前为意图值，否则为后端确认值。 */
  displayMs: number;
  durationMs: number | null;
  chapters: ChapterInfo[];
  onScrubStart: () => void;
  onScrub: (positionMs: number) => void;
  /** 松开才发 seek。 */
  onScrubEnd: (positionMs: number) => void;
}

const PREVIEW_SETTLE_MS = 90;
const PREVIEW_BUCKET_MS = 1000;

/**
 * 进度条：命中高度 ≥ 28px，支持点击、拖动与键盘微调；
 * 悬停/拖动时按时间点实时显示视频预览帧与时间提示，显示章节标记。
 * 只用 transform 改变填充与滑块位置。
 */
export function Timeline({
  sessionId,
  displayMs,
  durationMs,
  chapters,
  onScrubStart,
  onScrub,
  onScrubEnd,
}: TimelineProps) {
  const railRef = useRef<HTMLDivElement>(null);
  const [dragging, setDragging] = useState(false);
  const [hoverMs, setHoverMs] = useState<number | null>(null);
  const [settledMs, setSettledMs] = useState<number | null>(null);

  const known = durationMs !== null && Number.isFinite(durationMs) && durationMs > 0;
  const ratio = ratioOf(displayMs, durationMs);

  // 悬停位置稳定一小段时间后再请求预览帧，避免快速扫过进度条时连续启动 ffmpeg。
  useEffect(() => {
    if (hoverMs === null || !known) {
      setSettledMs(null);
      return;
    }
    const timer = window.setTimeout(() => setSettledMs(hoverMs), PREVIEW_SETTLE_MS);
    return () => window.clearTimeout(timer);
  }, [hoverMs, known]);

  useEffect(() => {
    setHoverMs(null);
    setSettledMs(null);
  }, [sessionId]);

  const maxPreviewMs =
    durationMs !== null && durationMs > 0 ? Math.max(0, durationMs - 100) : null;
  const bucketMs =
    settledMs !== null && maxPreviewMs !== null
      ? Math.min(Math.floor(Math.max(0, settledMs) / PREVIEW_BUCKET_MS) * PREVIEW_BUCKET_MS, maxPreviewMs)
      : null;

  const previewQuery = useQuery({
    queryKey: queryKeys.playbackPreview(sessionId ?? '', bucketMs ?? -1),
    queryFn: () => ipc.playbackPreviewFrame(sessionId ?? '', bucketMs ?? 0),
    enabled: known && sessionId !== null && bucketMs !== null,
    staleTime: Infinity,
    gcTime: 5 * 60 * 1000,
    retry: false,
    refetchOnWindowFocus: false,
  });

  const positionFromPointer = (event: PointerEvent<HTMLDivElement>): number => {
    const rect = railRef.current?.getBoundingClientRect();
    if (!rect || rect.width <= 0) return displayMs;
    return positionOfRatio((event.clientX - rect.left) / rect.width, durationMs);
  };

  const handlePointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0 || !known) return;
    // 指针捕获可能在某些窗口状态下失败（例如窗口刚切换全屏）；失败也不影响拖动。
    try {
      event.currentTarget.setPointerCapture(event.pointerId);
    } catch {
      /* 捕获不可用时仍按普通指针移动处理 */
    }
    event.preventDefault();
    const target = positionFromPointer(event);
    setDragging(true);
    setHoverMs(target);
    onScrubStart();
    onScrub(target);
  };

  const handlePointerMove = (event: PointerEvent<HTMLDivElement>) => {
    if (!known) return;
    const target = positionFromPointer(event);
    if (dragging) {
      setHoverMs(target);
      onScrub(target);
      return;
    }
    setHoverMs(target);
  };

  const handlePointerLeave = () => {
    if (!dragging) setHoverMs(null);
  };

  const finishDrag = (event: PointerEvent<HTMLDivElement>) => {
    if (!dragging) return;
    setDragging(false);
    try {
      if (event.currentTarget.hasPointerCapture(event.pointerId)) {
        event.currentTarget.releasePointerCapture(event.pointerId);
      }
    } catch {
      /* 已释放 */
    }
    const target = positionFromPointer(event);
    if (known) setHoverMs(target);
    onScrubEnd(target);
  };

  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (!known || durationMs === null) return;
    if (event.key === 'Home') {
      event.preventDefault();
      event.stopPropagation();
      onScrubEnd(0);
    } else if (event.key === 'End') {
      event.preventDefault();
      event.stopPropagation();
      onScrubEnd(durationMs);
    }
  };

  const previewRatio = hoverMs === null ? 0 : ratioOf(hoverMs, durationMs);
  const previewLeft = Math.min(93, Math.max(7, previewRatio * 100));
  // 即时悬停位置对应的时间桶；防抖尚未结束时与 bucketMs 不一致，此时只显示占位而不展示旧帧。
  const hoverBucketMs =
    hoverMs !== null && maxPreviewMs !== null
      ? Math.min(Math.floor(Math.max(0, hoverMs) / PREVIEW_BUCKET_MS) * PREVIEW_BUCKET_MS, maxPreviewMs)
      : null;
  const previewData =
    bucketMs !== null &&
    hoverBucketMs === bucketMs &&
    previewQuery.data !== undefined &&
    previewQuery.data.timeMs === bucketMs
      ? previewQuery.data
      : null;
  const previewDataUrl = previewData?.dataUrl ?? null;
  const previewState = previewQuery.isError ? '暂无预览' : '生成预览…';
  const showPreview = known && hoverMs !== null;

  return (
    <div
      ref={railRef}
      className={cx('ov-timeline', dragging && 'ov-timeline--dragging', !known && 'ov-timeline--unknown')}
      role="slider"
      tabIndex={0}
      aria-label="播放进度"
      aria-valuemin={0}
      aria-valuemax={known && durationMs !== null ? Math.round(durationMs / 1000) : 0}
      aria-valuenow={Math.round(displayMs / 1000)}
      aria-valuetext={progressValueText(displayMs, durationMs)}
      aria-disabled={!known}
      onPointerDown={handlePointerDown}
      onPointerMove={handlePointerMove}
      onPointerLeave={handlePointerLeave}
      onPointerUp={finishDrag}
      onPointerCancel={finishDrag}
      onKeyDown={handleKeyDown}
    >
      {showPreview ? (
        <div
          className="ov-timeline__preview"
          style={{ left: `${previewLeft}%` }}
          aria-hidden="true"
        >
          <div className="ov-timeline__preview-frame">
            {previewDataUrl ? (
              <img
                className="ov-timeline__preview-img"
                src={previewDataUrl}
                alt=""
                draggable={false}
              />
            ) : (
              <span className="ov-timeline__preview-state">{previewState}</span>
            )}
          </div>
          <span className="ov-timeline__preview-time ov-timeline__tip mono">
            {formatTimecode(hoverMs)}
          </span>
        </div>
      ) : null}

      <span className="ov-timeline__track">
        {chapters.map((chapter, index) => (
          <span
            key={`${chapter.startMs}-${index}`}
            className="ov-timeline__mark"
            style={{ left: `${ratioOf(chapter.startMs, durationMs) * 100}%` }}
            aria-hidden="true"
          />
        ))}
        <span className="ov-timeline__fill" style={{ transform: `scaleX(${ratio})` }} />
      </span>
      <span
        className="ov-timeline__cursor"
        style={{ transform: `translateX(${(ratio - 1) * 100}%)` }}
      >
        <span className="ov-timeline__thumb" aria-hidden="true" />
      </span>
    </div>
  );
}
