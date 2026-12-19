import { describe, expect, it } from 'vitest';
import {
  clampPosition,
  clampRatio,
  clampVolume,
  completionRatio,
  positionOfRatio,
  progressValueText,
  ratioOf,
  seekTarget,
} from '../src/shared/progress';

describe('ratioOf', () => {
  it('时长未知或为 0 时返回 0', () => {
    expect(ratioOf(50, null)).toBe(0);
    expect(ratioOf(50, undefined)).toBe(0);
    expect(ratioOf(50, 0)).toBe(0);
  });

  it('比例夹在 0..1', () => {
    expect(ratioOf(50, 100)).toBe(0.5);
    expect(ratioOf(500, 100)).toBe(1);
    expect(ratioOf(-5, 100)).toBe(0);
  });
});

describe('positionOfRatio', () => {
  it('由比例反推位置并取整', () => {
    expect(positionOfRatio(0.5, 1_000)).toBe(500);
    expect(positionOfRatio(0.333, 1_000)).toBe(333);
    expect(positionOfRatio(2, 1_000)).toBe(1_000);
  });

  it('时长未知时返回 0', () => {
    expect(positionOfRatio(0.5, null)).toBe(0);
  });
});

describe('seekTarget', () => {
  it('相对 seek 夹在 [0, duration]', () => {
    expect(seekTarget(1_000, -5_000, 60_000)).toBe(0);
    expect(seekTarget(1_000, 5_000, 60_000)).toBe(6_000);
    expect(seekTarget(59_000, 5_000, 60_000)).toBe(60_000);
  });

  it('时长未知时只夹下界', () => {
    expect(seekTarget(1_000, 5_000, null)).toBe(6_000);
    expect(seekTarget(1_000, -5_000, null)).toBe(0);
  });
});

describe('clampPosition / clampVolume / clampRatio', () => {
  it('绝对 seek 夹在 [0, duration]', () => {
    expect(clampPosition(-5, 100)).toBe(0);
    expect(clampPosition(500, 100)).toBe(100);
    expect(clampPosition(50, 100)).toBe(50);
  });

  it('音量夹在 0..100', () => {
    expect(clampVolume(150)).toBe(100);
    expect(clampVolume(-5)).toBe(0);
    expect(clampVolume(Number.NaN)).toBe(0);
  });

  it('比例夹在 0..1', () => {
    expect(clampRatio(1.5)).toBe(1);
    expect(clampRatio(-0.5)).toBe(0);
    expect(clampRatio(Number.NaN)).toBe(0);
  });
});

describe('completionRatio', () => {
  it('分母为 0 时返回 0', () => {
    expect(completionRatio(1, 0)).toBe(0);
  });

  it('正常计算完成率', () => {
    expect(completionRatio(3, 4)).toBe(0.75);
  });
});

describe('progressValueText', () => {
  it('时长未知时只报位置', () => {
    expect(progressValueText(1_000, null)).toBe('0:01');
  });

  it('时长已知时报位置与总时长', () => {
    expect(progressValueText(1_000, 60_000)).toBe('0:01，共 1:00');
  });
});
