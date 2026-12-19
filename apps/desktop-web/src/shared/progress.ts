import { formatTimecode } from './format';

/** 纯进度计算：比例、seek 目标、aria 文本。 */

/** 把任意数值夹到 0..1。 */
export function clampRatio(value: number): number {
  if (!Number.isFinite(value)) return 0;
  return Math.min(1, Math.max(0, value));
}

/** 播放比例：时长未知或为 0 时返回 0。 */
export function ratioOf(positionMs: number, durationMs: number | null | undefined): number {
  if (durationMs === null || durationMs === undefined || !Number.isFinite(durationMs)) return 0;
  if (durationMs <= 0) return 0;
  return clampRatio(positionMs / durationMs);
}

/** 由比例反推位置（用于点击/拖动进度条）。 */
export function positionOfRatio(ratio: number, durationMs: number | null | undefined): number {
  if (durationMs === null || durationMs === undefined || !Number.isFinite(durationMs)) return 0;
  if (durationMs <= 0) return 0;
  return Math.round(clampRatio(ratio) * durationMs);
}

/** 相对 seek 的目标位置：夹在 [0, duration]。 */
export function seekTarget(
  currentMs: number,
  deltaMs: number,
  durationMs: number | null | undefined,
): number {
  const base = Number.isFinite(currentMs) ? currentMs : 0;
  const raw = base + deltaMs;
  const lower = Math.max(0, raw);
  if (durationMs === null || durationMs === undefined || !Number.isFinite(durationMs)) {
    return Math.round(lower);
  }
  return Math.round(Math.min(Math.max(0, durationMs), lower));
}

/** 绝对 seek 的目标位置：夹在 [0, duration]。 */
export function clampPosition(
  positionMs: number,
  durationMs: number | null | undefined,
): number {
  const lower = Math.max(0, Number.isFinite(positionMs) ? positionMs : 0);
  if (durationMs === null || durationMs === undefined || !Number.isFinite(durationMs)) {
    return Math.round(lower);
  }
  return Math.round(Math.min(Math.max(0, durationMs), lower));
}

/** 音量夹取：0..100。 */
export function clampVolume(volume: number): number {
  if (!Number.isFinite(volume)) return 0;
  return Math.min(100, Math.max(0, volume));
}

/** 进度条 aria-valuetext：已格式化时间。 */
export function progressValueText(positionMs: number, durationMs: number | null | undefined): string {
  if (durationMs === null || durationMs === undefined || !Number.isFinite(durationMs) || durationMs <= 0) {
    return formatTimecode(positionMs);
  }
  return `${formatTimecode(positionMs)}，共 ${formatTimecode(durationMs)}`;
}

/** 完成率：已完成 / 总数，分母为 0 时返回 0。 */
export function completionRatio(done: number, total: number): number {
  if (!Number.isFinite(done) || !Number.isFinite(total) || total <= 0) return 0;
  return clampRatio(done / total);
}
