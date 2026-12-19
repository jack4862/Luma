import { describe, expect, it } from 'vitest';
import {
  MIN_WINDOW_HEIGHT,
  MIN_WINDOW_WIDTH,
  computeWindowDragRect,
} from '../src/features/player/windowDrag';

const base = { x: 200, y: 100, width: 1280, height: 720 };

describe('播放窗口拖曳与缩放计算', () => {
  it('move 只平移位置且不改变尺寸', () => {
    expect(computeWindowDragRect(base, 'move', 60, -40)).toEqual({
      x: 260,
      y: 60,
      width: 1280,
      height: 720,
    });
  });

  it('东/南边向内拖动缩小时不越过最小尺寸', () => {
    expect(computeWindowDragRect(base, 'e', -200, 0)).toEqual({ ...base, width: 1080 });
    expect(computeWindowDragRect(base, 's', 0, -100)).toEqual({ ...base, height: 620 });
    expect(computeWindowDragRect(base, 'e', -5000, 0)).toEqual({ ...base, width: MIN_WINDOW_WIDTH });
    expect(computeWindowDragRect(base, 's', 0, -5000)).toEqual({ ...base, height: MIN_WINDOW_HEIGHT });
  });

  it('西/北边拖动时固定对角，最小尺寸下位置不再移动', () => {
    expect(computeWindowDragRect(base, 'w', 80, 0)).toEqual({
      x: 280,
      y: 100,
      width: 1200,
      height: 720,
    });
    expect(computeWindowDragRect(base, 'n', 0, 40)).toEqual({
      x: 200,
      y: 140,
      width: 1280,
      height: 680,
    });
    const clampedWest = computeWindowDragRect(base, 'w', 5000, 0);
    expect(clampedWest.width).toBe(MIN_WINDOW_WIDTH);
    expect(clampedWest.x).toBe(base.x + base.width - MIN_WINDOW_WIDTH);
    const clampedNorth = computeWindowDragRect(base, 'n', 0, 5000);
    expect(clampedNorth.height).toBe(MIN_WINDOW_HEIGHT);
    expect(clampedNorth.y).toBe(base.y + base.height - MIN_WINDOW_HEIGHT);
  });

  it('角缩放同时调整两个方向并保持对角固定', () => {
    expect(computeWindowDragRect(base, 'se', 100, 50)).toEqual({
      x: 200,
      y: 100,
      width: 1380,
      height: 770,
    });
    expect(computeWindowDragRect(base, 'nw', -30, -20)).toEqual({
      x: 170,
      y: 80,
      width: 1310,
      height: 740,
    });
    expect(computeWindowDragRect(base, 'ne', 40, 60)).toEqual({
      x: 200,
      y: 160,
      width: 1320,
      height: 660,
    });
    expect(computeWindowDragRect(base, 'sw', -15, -25)).toEqual({
      x: 185,
      y: 100,
      width: 1295,
      height: 695,
    });
  });

  it('不修改传入的起始矩形', () => {
    const start = { ...base };
    computeWindowDragRect(start, 'se', 100, 100);
    expect(start).toEqual(base);
  });
});
