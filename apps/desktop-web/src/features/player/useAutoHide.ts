import { useCallback, useEffect, useState } from 'react';

export interface AutoHideInput {
  /** 正在播放（未暂停）。 */
  playing: boolean;
  /** 暂停、缓冲、首帧前等永不隐藏的条件。 */
  suppressed: boolean;
  /** 菜单、抽屉或信息面板打开。 */
  overlayOpen: boolean;
  /** 自动隐藏延迟（毫秒），来自播放器设置。 */
  delayMs?: number;
}

export interface AutoHide {
  visible: boolean;
  /** 立即显示并重置计时（鼠标移动、任意按键）。 */
  bump: () => void;
  /** 立即隐藏（Esc 关闭覆盖层）。 */
  hideNow: () => void;
  setPointerOverControls: (over: boolean) => void;
  setFocusInControls: (focused: boolean) => void;
  setScrubbing: (scrubbing: boolean) => void;
}

const HIDE_DELAY_MS = 2500;

/**
 * 控制层自动隐藏（方案 9.4）：
 * 仅在 播放中 && 指针不在控件上 && 无抽屉/菜单/信息面板 && 焦点不在控件内 && 未拖动 时，
 * 经过设置的延迟（默认 2.5 s）后淡出；暂停、缓冲、首帧前、拖动、菜单/抽屉/信息面板打开时永不隐藏。
 */
export function useAutoHide({ playing, suppressed, overlayOpen, delayMs = HIDE_DELAY_MS }: AutoHideInput): AutoHide {
  const [visible, setVisible] = useState(true);
  const [pointerOverControls, setPointerOverControls] = useState(false);
  const [focusInControls, setFocusInControls] = useState(false);
  const [scrubbing, setScrubbing] = useState(false);
  const [activity, setActivity] = useState(0);

  const bump = useCallback(() => {
    setVisible(true);
    setActivity((value) => value + 1);
  }, []);

  const hideNow = useCallback(() => setVisible(false), []);

  const canHide =
    playing && !suppressed && !overlayOpen && !pointerOverControls && !focusInControls && !scrubbing;
  const effectiveDelay = Number.isFinite(delayMs) ? Math.min(15000, Math.max(500, delayMs)) : HIDE_DELAY_MS;

  useEffect(() => {
    if (!canHide) {
      setVisible(true);
      return;
    }
    const timer = window.setTimeout(() => setVisible(false), effectiveDelay);
    return () => window.clearTimeout(timer);
  }, [canHide, activity, effectiveDelay]);

  return {
    visible,
    bump,
    hideNow,
    setPointerOverControls,
    setFocusInControls,
    setScrubbing,
  };
}
