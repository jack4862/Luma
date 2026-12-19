/** 纯格式化函数：时间码、时长、字节、日期。无副作用，便于单测。 */

const MS_PER_SECOND = 1000;
const MS_PER_MINUTE = 60 * MS_PER_SECOND;
const MS_PER_HOUR = 60 * MS_PER_MINUTE;

function pad2(value: number): string {
  return value < 10 ? `0${value}` : String(value);
}

/** 播放时间码：不足一小时用 m:ss，否则 h:mm:ss。负值按 0 处理。 */
export function formatTimecode(ms: number): string {
  if (!Number.isFinite(ms) || ms <= 0) return '0:00';
  const totalSeconds = Math.floor(ms / MS_PER_SECOND);
  const hours = Math.floor(totalSeconds / 3600);
  const minutes = Math.floor((totalSeconds % 3600) / 60);
  const seconds = totalSeconds % 60;
  if (hours > 0) {
    return `${hours}:${pad2(minutes)}:${pad2(seconds)}`;
  }
  return `${minutes}:${pad2(seconds)}`;
}

/** 时间码区间：start – end。 */
export function formatTimeRange(startMs: number, endMs: number): string {
  return `${formatTimecode(startMs)} – ${formatTimecode(endMs)}`;
}

/** 人类可读时长：1 小时 42 分 / 42 分 / 45 秒。 */
export function formatDuration(ms: number | null | undefined): string {
  if (ms === null || ms === undefined || !Number.isFinite(ms) || ms <= 0) return '—';
  const hours = Math.floor(ms / MS_PER_HOUR);
  const minutes = Math.floor((ms % MS_PER_HOUR) / MS_PER_MINUTE);
  const seconds = Math.floor((ms % MS_PER_MINUTE) / MS_PER_SECOND);
  if (hours > 0) return `${hours} 小时 ${minutes} 分`;
  if (minutes > 0) return `${minutes} 分`;
  return `${seconds} 秒`;
}

const BYTE_UNITS = ['B', 'KB', 'MB', 'GB', 'TB'] as const;

/** 字节数：使用十进制单位，最多一位小数。 */
export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B';
  let value = bytes;
  let unit = 0;
  while (value >= 1000 && unit < BYTE_UNITS.length - 1) {
    value /= 1000;
    unit += 1;
  }
  const rounded = unit === 0 ? Math.round(value) : Math.round(value * 10) / 10;
  return `${rounded} ${BYTE_UNITS[unit]}`;
}

/** 本地化日期时间；空值返回占位破折号。 */
export function formatDateTime(ms: number | null | undefined): string {
  if (ms === null || ms === undefined || !Number.isFinite(ms) || ms <= 0) return '—';
  return new Date(ms).toLocaleString('zh-CN', {
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
  });
}

/** 本地化日期（YYYY-MM-DD）。 */
export function formatDate(ms: number | null | undefined): string {
  if (ms === null || ms === undefined || !Number.isFinite(ms) || ms <= 0) return '—';
  return new Date(ms).toLocaleDateString('zh-CN', {
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
  });
}

/** 相对时间：刚刚 / N 分钟前 / N 小时前 / N 天前。 */
export function formatRelativeTime(ms: number | null | undefined, nowMs: number): string {
  if (ms === null || ms === undefined || !Number.isFinite(ms) || ms <= 0) return '—';
  const delta = nowMs - ms;
  if (delta < 0) return formatDateTime(ms);
  if (delta < MS_PER_MINUTE) return '刚刚';
  if (delta < MS_PER_HOUR) return `${Math.floor(delta / MS_PER_MINUTE)} 分钟前`;
  if (delta < 24 * MS_PER_HOUR) return `${Math.floor(delta / MS_PER_HOUR)} 小时前`;
  return `${Math.floor(delta / (24 * MS_PER_HOUR))} 天前`;
}

/** 0..1 的比例转百分比文本。 */
export function formatPercent(ratio: number): string {
  if (!Number.isFinite(ratio)) return '0%';
  const clamped = Math.min(1, Math.max(0, ratio));
  return `${Math.round(clamped * 100)}%`;
}

/** 年份占位。 */
export function formatYear(year: number | null | undefined): string {
  return year === null || year === undefined ? '年份未知' : String(year);
}

/** 0..1 的评分转整数百分比文本（匹配评分用）。 */
export function formatScore(score: number): string {
  if (!Number.isFinite(score)) return '—';
  return `${Math.round(Math.min(1, Math.max(0, score)) * 100)}%`;
}

/** 倍速文本：1 → 1.0×。 */
export function formatSpeed(speed: number): string {
  if (!Number.isFinite(speed) || speed <= 0) return '1.0×';
  const rounded = Math.round(speed * 100) / 100;
  return `${rounded.toFixed(rounded % 1 === 0 ? 1 : 2)}×`;
}

/** 码率：bit/s → kbps / Mbps。未知返回破折号。 */
export function formatBitrate(bps: number | null | undefined): string {
  if (bps === null || bps === undefined || !Number.isFinite(bps) || bps <= 0) return '—';
  if (bps >= 1_000_000) {
    return `${(bps / 1_000_000).toFixed(2)} Mbps`;
  }
  if (bps >= 1_000) {
    return `${Math.round(bps / 1_000)} kbps`;
  }
  return `${Math.round(bps)} bps`;
}

/** 帧率：保留至多两位小数。 */
export function formatFps(fps: number | null | undefined): string {
  if (fps === null || fps === undefined || !Number.isFinite(fps) || fps <= 0) return '—';
  const rounded = Math.round(fps * 100) / 100;
  return `${rounded.toFixed(2)} fps`;
}

/** 采样率：48000 → 48 kHz；44100 → 44.1 kHz。 */
export function formatSampleRate(hz: number | null | undefined): string {
  if (hz === null || hz === undefined || !Number.isFinite(hz) || hz <= 0) return '—';
  const khz = hz / 1000;
  const text = Number.isInteger(khz) ? String(khz) : khz.toFixed(1).replace(/0+$/, '').replace(/\.$/, '');
  return `${text} kHz`;
}

/** 声道布局：1 单声道 / 2 立体声 / 6 5.1 / 8 7.1 / N 声道。 */
export function formatChannels(channels: number | null | undefined): string {
  if (channels === null || channels === undefined || !Number.isFinite(channels) || channels <= 0) return '—';
  if (channels === 1) return '1（单声道）';
  if (channels === 2) return '2（立体声）';
  if (channels === 6) return '6（5.1 声道）';
  if (channels === 8) return '8（7.1 声道）';
  return `${channels} 声道`;
}

/** 毫秒 → 秒文本（缓冲时长等短时长）。 */
export function formatMsSeconds(ms: number | null | undefined): string {
  if (ms === null || ms === undefined || !Number.isFinite(ms) || ms < 0) return '—';
  if (ms < 1000) return `${Math.round(ms)} ms`;
  return `${(ms / 1000).toFixed(2)} s`;
}

/** 字节/秒速率文本（缓存速度等）。 */
export function formatByteRate(bytesPerSecond: number | null | undefined): string {
  if (bytesPerSecond === null || bytesPerSecond === undefined || !Number.isFinite(bytesPerSecond) || bytesPerSecond < 0) {
    return '—';
  }
  return `${formatBytes(Math.round(bytesPerSecond))}/s`;
}
