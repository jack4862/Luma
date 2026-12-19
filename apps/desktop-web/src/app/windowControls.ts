import { getCurrentWindow } from '@tauri-apps/api/window';

/**
 * 窗口控制：只使用 capability 允许的最小动作。
 * 在浏览器里调试（无 Tauri 运行时）时静默失败。
 */

function currentWindow() {
  return getCurrentWindow();
}

export async function minimizeWindow(): Promise<void> {
  try {
    await currentWindow().minimize();
  } catch {
    /* 非 Tauri 环境或权限不足 */
  }
}

export async function toggleMaximizeWindow(): Promise<void> {
  try {
    await currentWindow().toggleMaximize();
  } catch {
    /* 非 Tauri 环境或权限不足 */
  }
}

/** 窗口当前是否最大化；非 Tauri 环境或缺少权限时返回 false。 */
export async function isMaximizedWindow(): Promise<boolean> {
  try {
    return await currentWindow().isMaximized();
  } catch {
    return false;
  }
}

export async function closeWindow(): Promise<void> {
  try {
    await currentWindow().close();
  } catch {
    /* 非 Tauri 环境或权限不足 */
  }
}

/** 当前窗口 label；非 Tauri 环境返回 null。 */
export function windowLabel(): string | null {
  try {
    return currentWindow().label;
  } catch {
    return null;
  }
}
