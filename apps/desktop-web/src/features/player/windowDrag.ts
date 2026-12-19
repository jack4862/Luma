import type { WindowRectDto } from '../../bindings';

/** 播放窗口鼠标交互方向：移动或八方向缩放。 */
export type WindowDragDir = 'move' | 'n' | 's' | 'e' | 'w' | 'ne' | 'nw' | 'se' | 'sw';

export const WINDOW_RESIZE_DIRS: readonly Exclude<WindowDragDir, 'move'>[] = [
  'n',
  's',
  'e',
  'w',
  'ne',
  'nw',
  'se',
  'sw',
];

export const MIN_WINDOW_WIDTH = 360;
export const MIN_WINDOW_HEIGHT = 200;

/**
 * 根据指针在屏幕坐标中的位移计算新的窗口物理矩形：
 * - `move`：整体平移；
 * - 边/角缩放：拖动西/北边时固定对角，达到最小尺寸后停止收缩（不会越过最小尺寸）。
 */
export function computeWindowDragRect(
  start: WindowRectDto,
  dir: WindowDragDir,
  dx: number,
  dy: number,
): WindowRectDto {
  if (dir === 'move') {
    return { x: start.x + dx, y: start.y + dy, width: start.width, height: start.height };
  }
  let x = start.x;
  let y = start.y;
  let width = start.width;
  let height = start.height;

  if (dir.includes('e')) {
    width = Math.max(MIN_WINDOW_WIDTH, start.width + dx);
  } else if (dir.includes('w')) {
    width = Math.max(MIN_WINDOW_WIDTH, start.width - dx);
    x = start.x + (start.width - width);
  }

  if (dir.includes('s')) {
    height = Math.max(MIN_WINDOW_HEIGHT, start.height + dy);
  } else if (dir.includes('n')) {
    height = Math.max(MIN_WINDOW_HEIGHT, start.height - dy);
    y = start.y + (start.height - height);
  }

  return { x, y, width, height };
}
