import { describe, expect, it } from 'vitest';
import {
  formatBitrate,
  formatByteRate,
  formatChannels,
  formatFps,
  formatMsSeconds,
  formatSampleRate,
} from '../src/shared/format';

describe('播放信息格式化', () => {
  it('码率', () => {
    expect(formatBitrate(null)).toBe('—');
    expect(formatBitrate(0)).toBe('—');
    expect(formatBitrate(128_000)).toBe('128 kbps');
    expect(formatBitrate(4_800_000)).toBe('4.80 Mbps');
  });

  it('帧率', () => {
    expect(formatFps(null)).toBe('—');
    expect(formatFps(24.5)).toBe('24.50 fps');
    expect(formatFps(0)).toBe('—');
  });

  it('采样率', () => {
    expect(formatSampleRate(48_000)).toBe('48 kHz');
    expect(formatSampleRate(44_100)).toBe('44.1 kHz');
    expect(formatSampleRate(null)).toBe('—');
  });

  it('声道', () => {
    expect(formatChannels(1)).toBe('1（单声道）');
    expect(formatChannels(2)).toBe('2（立体声）');
    expect(formatChannels(6)).toBe('6（5.1 声道）');
    expect(formatChannels(3)).toBe('3 声道');
    expect(formatChannels(0)).toBe('—');
  });

  it('缓存时长与速度', () => {
    expect(formatMsSeconds(750)).toBe('750 ms');
    expect(formatMsSeconds(1500)).toBe('1.50 s');
    expect(formatMsSeconds(null)).toBe('—');
    expect(formatByteRate(1_500_000)).toBe('1.5 MB/s');
    expect(formatByteRate(0)).toBe('0 B/s');
    expect(formatByteRate(null)).toBe('—');
  });
});
