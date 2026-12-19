import { describe, expect, it } from 'vitest';
import {
  formatBytes,
  formatDuration,
  formatPercent,
  formatRelativeTime,
  formatScore,
  formatSpeed,
  formatTimecode,
  formatTimeRange,
  formatYear,
} from '../src/shared/format';

describe('formatTimecode', () => {
  it('不足一小时用 m:ss', () => {
    expect(formatTimecode(0)).toBe('0:00');
    expect(formatTimecode(59_999)).toBe('0:59');
    expect(formatTimecode(60_000)).toBe('1:00');
    expect(formatTimecode(599_000)).toBe('9:59');
  });

  it('一小时及以上用 h:mm:ss', () => {
    expect(formatTimecode(3_600_000)).toBe('1:00:00');
    expect(formatTimecode(3_661_000)).toBe('1:01:01');
  });

  it('负值与非有限值按 0 处理', () => {
    expect(formatTimecode(-5_000)).toBe('0:00');
    expect(formatTimecode(Number.NaN)).toBe('0:00');
  });

  it('时间码区间', () => {
    expect(formatTimeRange(1_000, 61_000)).toBe('0:01 – 1:01');
  });
});

describe('formatDuration', () => {
  it('空值返回占位', () => {
    expect(formatDuration(null)).toBe('—');
    expect(formatDuration(undefined)).toBe('—');
    expect(formatDuration(0)).toBe('—');
  });

  it('按小时/分钟/秒取整', () => {
    expect(formatDuration(3_720_000)).toBe('1 小时 2 分');
    expect(formatDuration(90_000)).toBe('1 分');
    expect(formatDuration(45_000)).toBe('45 秒');
  });
});

describe('formatBytes', () => {
  it('使用十进制单位，最多一位小数', () => {
    expect(formatBytes(0)).toBe('0 B');
    expect(formatBytes(999)).toBe('999 B');
    expect(formatBytes(1_500)).toBe('1.5 KB');
    expect(formatBytes(1_500_000_000)).toBe('1.5 GB');
  });

  it('负值按 0 处理', () => {
    expect(formatBytes(-10)).toBe('0 B');
  });
});

describe('比例与评分', () => {
  it('百分比夹在 0..100', () => {
    expect(formatPercent(0.5)).toBe('50%');
    expect(formatPercent(2)).toBe('100%');
    expect(formatPercent(-1)).toBe('0%');
    expect(formatPercent(Number.NaN)).toBe('0%');
  });

  it('匹配评分转整数百分比', () => {
    expect(formatScore(0.864)).toBe('86%');
    expect(formatScore(1.4)).toBe('100%');
    expect(formatScore(Number.NaN)).toBe('—');
  });

  it('倍速保留一位或两位小数', () => {
    expect(formatSpeed(1)).toBe('1.0×');
    expect(formatSpeed(1.25)).toBe('1.25×');
    expect(formatSpeed(0)).toBe('1.0×');
  });

  it('年份占位', () => {
    expect(formatYear(null)).toBe('年份未知');
    expect(formatYear(2021)).toBe('2021');
  });
});

describe('formatRelativeTime', () => {
  const now = 1_700_000_000_000;

  it('按分钟/小时/天取整', () => {
    expect(formatRelativeTime(now - 30_000, now)).toBe('刚刚');
    expect(formatRelativeTime(now - 5 * 60_000, now)).toBe('5 分钟前');
    expect(formatRelativeTime(now - 3 * 3_600_000, now)).toBe('3 小时前');
    expect(formatRelativeTime(now - 2 * 86_400_000, now)).toBe('2 天前');
  });

  it('空值返回占位', () => {
    expect(formatRelativeTime(null, now)).toBe('—');
  });
});
