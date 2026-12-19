import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { FocusEvent, PointerEvent as ReactPointerEvent } from 'react';
import type { WindowRectDto } from '../bindings';
import { useQuery } from '@tanstack/react-query';
import {
  Activity,
  ArrowLeft,
  AudioLines,
  Captions,
  Gauge,
  Info,
  ListVideo,
  Maximize,
  Minimize,
  Pause,
  Play,
  RotateCcw,
  RotateCw,
  Scaling,
  Volume2,
  VolumeX,
  X,
} from 'lucide-react';
import type { PlaybackMediaInfo } from '../bindings';
import type { LumaError } from '../shared/errors';
import { asLumaError, presentError } from '../shared/errors';
import { cx } from '../shared/cx';
import { isComposing, isEditableTarget } from '../shared/dom';
import { formatTimecode } from '../shared/format';
import { ipc } from '../shared/ipc';
import { endReasonLabel } from '../shared/labels';
import { clampVolume, seekTarget } from '../shared/progress';
import { queryKeys } from '../shared/queryKeys';
import { useAnnouncer } from '../shared/hooks/useAnnouncer';
import { IconButton } from '../shared/ui';
import { cardTitle } from '../features/library/MediaCard';
import { startPlayback, subscribePlayback, usePlayerCommands } from '../features/player/session';
import { playerStore, usePlayerHotState } from '../features/player/store';
import { trackLabel, tracksOfKind } from '../features/player/tracks';
import {
  PICTURE_MODE_LABELS,
  PICTURE_MODE_ORDER,
  actionForToken,
  bindingFromEvent,
  shortcutsToMap,
} from '../features/player/shortcuts';
import { useAutoHide } from '../features/player/useAutoHide';
import { WINDOW_RESIZE_DIRS, computeWindowDragRect } from '../features/player/windowDrag';
import type { WindowDragDir } from '../features/player/windowDrag';
import { ChaptersDrawer } from '../features/player/overlay/ChaptersDrawer';
import { DiagnosticsDrawer } from '../features/player/overlay/DiagnosticsDrawer';
import { OverlayMenus } from '../features/player/overlay/OverlayMenus';
import type { OverlayMenuKind } from '../features/player/overlay/OverlayMenus';
import { PlaybackInfoPanel } from '../features/player/overlay/PlaybackInfoPanel';
import { CrashPanel, EndedPanel, FirstFramePanel } from '../features/player/overlay/StatusPanels';
import { Timeline } from '../features/player/overlay/Timeline';
import { closeWindow } from './windowControls';
import '../styles/player.css';

const SEEK_CONFIRM_TOLERANCE_MS = 1500;
const SEEK_PENDING_TIMEOUT_MS = 2500;
const FIRST_FRAME_SLOW_MS = 3000;
const NOTICE_TIMEOUT_MS = 6000;
const SESSION_POLL_MS = 3000;
const INFO_POLL_MS = 800;
const ZOOM_MIN = 50;
const ZOOM_MAX = 200;
const ZOOM_STEP_SHORTCUT = 10;

interface Notice {
  title: string;
  hint: string;
  correlationId: string;
}

interface WindowDragState {
  id: number;
  dir: WindowDragDir;
  sessionId: string;
  pointerId: number;
  startX: number;
  startY: number;
  dpr: number;
  startRect: WindowRectDto | null;
  target: HTMLElement;
  lastSent: WindowRectDto | null;
}

/** 窗口矩形 IPC 失败时的回退估算（无边框窗口 outer≈inner，坐标换算为物理像素）。 */
function fallbackOverlayRect(): WindowRectDto {
  const dpr = window.devicePixelRatio || 1;
  return {
    x: Math.round(window.screenX * dpr),
    y: Math.round(window.screenY * dpr),
    width: Math.round((window.innerWidth || 1280) * dpr),
    height: Math.round((window.innerHeight || 720) * dpr),
  };
}

type DrawerKind = 'chapters' | 'diagnostics';

interface PictureState {
  mode: string;
  zoom: number;
}

function clampZoom(value: number): number {
  if (!Number.isFinite(value)) return 100;
  return Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, Math.round(value)));
}

/**
 * overlay 窗口：完全透明的控制层，覆盖在 mpv 视频窗口之上。
 * 点击视频区域切换播放/暂停，双击切换全屏，鼠标移动唤出控制层；
 * Tab 打开播放信息面板；所有快捷键均来自播放器设置并支持自定义。
 */
export function PlayerOverlay() {
  const hot = usePlayerHotState();
  const snapshot = hot.snapshot;
  const { message, announce } = useAnnouncer();

  const [openMenu, setOpenMenu] = useState<OverlayMenuKind | null>(null);
  const [drawer, setDrawer] = useState<DrawerKind | null>(null);
  const [infoOpen, setInfoOpen] = useState(false);
  const [mediaInfo, setMediaInfo] = useState<PlaybackMediaInfo | null>(null);
  const [infoError, setInfoError] = useState<string | null>(null);
  const [pictureOverride, setPictureOverride] = useState<PictureState | null>(null);
  const [scrubMs, setScrubMs] = useState<number | null>(null);
  const [pendingSeekMs, setPendingSeekMs] = useState<number | null>(null);
  const [volumeOverride, setVolumeOverride] = useState<number | null>(null);
  const [mutedOverride, setMutedOverride] = useState<boolean | null>(null);
  const [notice, setNotice] = useState<Notice | null>(null);
  const [firstFrameSlow, setFirstFrameSlow] = useState(false);
  const [firstFrameVisible, setFirstFrameVisible] = useState(false);
  const [windowDragActive, setWindowDragActive] = useState(false);
  const windowDragRef = useRef<WindowDragState | null>(null);
  const windowDragSeq = useRef(0);
  const autoHideRef = useRef<ReturnType<typeof useAutoHide> | null>(null);
  const [lastCorrelationId, setLastCorrelationId] = useState('');

  // 订阅应用快照：既用于发现会话/代次，也用于实时接收设置变化
  // （bindBackendEvents 收到 settings_changed 会失效 ['snapshot']）。
  const sessionQuery = useQuery({
    queryKey: queryKeys.snapshot,
    queryFn: ipc.appSnapshot,
    refetchInterval: SESSION_POLL_MS,
    retry: false,
  });
  const appSnapshot = sessionQuery.data ?? null;
  const settings = appSnapshot?.settings ?? null;
  const active = appSnapshot?.playback ?? null;
  const sessionId = active?.sessionId ?? null;
  const generation = active?.generation ?? 0;
  const itemId = active?.itemId ?? null;

  const shortcutMap = useMemo(() => shortcutsToMap(settings?.shortcuts), [settings?.shortcuts]);
  const autoHideMs = settings?.overlayAutoHideMs ?? 2500;
  const timeMode = settings?.overlayTimeMode ?? 'total';
  const seekSmallMs = (settings?.seekSmallSeconds ?? 10) * 1000;
  const seekLargeMs = (settings?.seekLargeSeconds ?? 30) * 1000;
  const volumeStep = settings?.volumeStep ?? 5;
  const escExitsFullscreen = settings?.fullscreenEscExits ?? true;
  const clickAction = settings?.clickAction ?? 'toggle_pause';
  const doubleClickAction = settings?.doubleClickAction ?? 'fullscreen';
  const showInfoOnStart = settings?.showInfoOnStart ?? false;
  const settingsPicture: PictureState = useMemo(
    () => ({ mode: settings?.pictureMode ?? 'fit', zoom: clampZoom(settings?.zoomPercent ?? 100) }),
    [settings?.pictureMode, settings?.zoomPercent],
  );
  const picture = pictureOverride ?? settingsPicture;

  useEffect(() => {
    setPictureOverride(null);
  }, [settingsPicture.mode, settingsPicture.zoom]);

  useEffect(() => {
    if (sessionId === null) {
      playerStore.detach();
      return;
    }
    const current = playerStore.getSnapshot();
    if (current.sessionId === sessionId && current.generation === generation) return;
    void subscribePlayback(sessionId, generation).catch(() => {
      /* 下一轮轮询重试 */
    });
  }, [sessionId, generation]);

  // 会话切换时重置会话级状态；按设置决定是否起播即显示信息面板。
  const lastSessionRef = useRef<string | null>(null);
  useEffect(() => {
    if (sessionId === lastSessionRef.current) return;
    lastSessionRef.current = sessionId;
    setMediaInfo(null);
    setInfoError(null);
    setPictureOverride(null);
    setInfoOpen(sessionId !== null && showInfoOnStart);
  }, [sessionId, showInfoOnStart]);

  // 播放信息面板打开期间每 0.8 s 采样一次 mpv 属性（编码、码率、缓冲状态等实时刷新）。
  useEffect(() => {
    if (!infoOpen || sessionId === null) return;
    let cancelled = false;
    const load = async () => {
      try {
        const info = await ipc.playbackMediaInfo(sessionId);
        if (!cancelled) {
          setMediaInfo(info);
          setInfoError(null);
        }
      } catch (error) {
        if (!cancelled) setInfoError(asLumaError(error).code);
      }
    };
    void load();
    const timer = window.setInterval(() => {
      void load();
    }, INFO_POLL_MS);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [infoOpen, sessionId]);

  const detailQuery = useQuery({
    queryKey: queryKeys.detail(itemId ?? ''),
    queryFn: () => ipc.mediaDetail(itemId ?? ''),
    enabled: itemId !== null,
    retry: false,
    staleTime: 60_000,
  });

  const card = detailQuery.data?.card ?? null;
  // 单集显示“剧名 · 第 N 季 第 M 集”，避免控制层只显示“第 1 集”。
  // 首个快照与详情都未到达时先留空，避免起播瞬间闪现“正在播放”占位文案。
  const title = card ? cardTitle(card) : snapshot !== null ? '正在播放' : '';

  const durationMs = snapshot?.durationMs ?? null;
  const confirmedMs = snapshot?.positionMs ?? 0;
  const volume = volumeOverride ?? snapshot?.volume ?? 100;
  const muted = mutedOverride ?? snapshot?.muted ?? false;
  const speed = snapshot?.speed ?? 1;
  const paused = snapshot?.paused ?? true;
  const tracks = snapshot?.tracks ?? [];
  const chapters = snapshot?.chapters ?? [];
  const state = snapshot?.state ?? 'idle';

  const playing = state === 'playing' && !paused;
  const buffering = state === 'launching' || state === 'loading' || state === 'recovering';
  const beforeFirstFrame = snapshot === null || !snapshot.fileLoaded || !snapshot.voConfigured;
  const terminalError = state === 'failed' || hot.error?.code === 'MPV_CRASHED';
  // 崩溃后的恢复期（含 mpv 重新启动到首帧之间）统一显示“正在自动恢复播放器”。
  const recovering =
    !terminalError &&
    (state === 'recovering' ||
      state === 'crashed' ||
      (hot.generation > 1 && (beforeFirstFrame || state === 'launching' || state === 'loading')));
  const ended =
    !terminalError && !recovering && (hot.ended !== null || state === 'ended' || snapshot?.eofReached === true);
  // 片尾停在最后一帧时把显示位置钳到总时长，避免显示 0:19 / 0:20。
  const displayMs =
    scrubMs ?? pendingSeekMs ?? (ended && durationMs !== null ? durationMs : confirmedMs);

  const autoHide = useAutoHide({
    playing,
    suppressed: paused || buffering || beforeFirstFrame || terminalError || recovering || ended,
    overlayOpen: openMenu !== null || drawer !== null || infoOpen,
    delayMs: autoHideMs,
  });
  autoHideRef.current = autoHide;

  const handleError = useCallback(
    (error: LumaError) => {
      const presentation = presentError(error.code);
      setLastCorrelationId(error.correlationId);
      setNotice({
        title: presentation.title,
        hint: presentation.hint,
        correlationId: error.correlationId,
      });
      announce(`播放出错：${presentation.title}`);
    },
    [announce],
  );

  const commands = usePlayerCommands({
    onError: handleError,
    onRejected: () => announce('命令未被接受'),
  });

  const replay = useCallback(() => {
    if (!active) return;
    void startPlayback(active.fileId, 0).catch(handleError);
  }, [active, handleError]);

  const retryFromCheckpoint = useCallback(() => {
    if (!active) return;
    void startPlayback(active.fileId, confirmedMs).catch(handleError);
  }, [active, confirmedMs, handleError]);

  // 片尾时“播放/暂停”与拖动都意味着从目标位置重新开始（keep-open 下 mpv 不会自己回放）。
  const togglePlayback = useCallback(() => {
    if (ended) {
      replay();
      return;
    }
    commands.togglePause();
  }, [commands, ended, replay]);

  // ── seek：只发意图，等位置事件确认 ─────────────────────────
  const issueSeek = useCallback(
    (targetMs: number) => {
      if (ended && active) {
        void startPlayback(active.fileId, targetMs).catch(handleError);
        return;
      }
      setPendingSeekMs(targetMs);
      commands.seekTo(targetMs);
    },
    [active, commands, ended, handleError],
  );

  const seekRelative = useCallback(
    (deltaMs: number) => {
      issueSeek(seekTarget(displayMs, deltaMs, durationMs));
    },
    [displayMs, durationMs, issueSeek],
  );

  useEffect(() => {
    if (pendingSeekMs === null) return;
    const timer = window.setTimeout(() => setPendingSeekMs(null), SEEK_PENDING_TIMEOUT_MS);
    return () => window.clearTimeout(timer);
  }, [pendingSeekMs]);

  useEffect(() => {
    if (pendingSeekMs === null) return;
    if (Math.abs(confirmedMs - pendingSeekMs) <= SEEK_CONFIRM_TOLERANCE_MS) {
      setPendingSeekMs(null);
      announce(`已跳转到 ${formatTimecode(confirmedMs)}`);
    }
  }, [confirmedMs, pendingSeekMs, announce]);

  // ── 权威快照到达时清除乐观覆盖 ─────────────────────────────
  useEffect(() => {
    setVolumeOverride(null);
    setMutedOverride(null);
  }, [hot.snapshotRev]);

  // ── 播放/暂停宣告（只在状态变化时） ────────────────────────
  const previousPaused = useRef<boolean | null>(null);
  useEffect(() => {
    if (!snapshot) return;
    if (previousPaused.current !== null && previousPaused.current !== snapshot.paused) {
      announce(snapshot.paused ? '已暂停' : '正在播放');
    }
    previousPaused.current = snapshot.paused;
  }, [snapshot, announce]);

  // ── 首帧慢：3 s 后才给取消与诊断入口 ───────────────────────
  useEffect(() => {
    if (!beforeFirstFrame) {
      setFirstFrameSlow(false);
      return;
    }
    const timer = window.setTimeout(() => setFirstFrameSlow(true), FIRST_FRAME_SLOW_MS);
    return () => window.clearTimeout(timer);
  }, [beforeFirstFrame]);

  // 首个快照到达时若首帧已经就绪，不显示“正在打开”卡片；只有首帧确实滞后才出现（防占位闪烁）。
  useEffect(() => {
    if (!beforeFirstFrame || snapshot === null || recovering || terminalError || ended) {
      setFirstFrameVisible(false);
      return;
    }
    const timer = window.setTimeout(() => setFirstFrameVisible(true), 220);
    return () => window.clearTimeout(timer);
  }, [beforeFirstFrame, snapshot, recovering, terminalError, ended]);

  useEffect(() => {
    if (notice === null) return;
    const timer = window.setTimeout(() => setNotice(null), NOTICE_TIMEOUT_MS);
    return () => window.clearTimeout(timer);
  }, [notice]);

  const changeVolume = useCallback(
    (next: number) => {
      const clamped = clampVolume(next);
      setVolumeOverride(clamped);
      commands.setVolume(clamped);
    },
    [commands],
  );

  const toggleMute = useCallback(() => {
    const next = !muted;
    setMutedOverride(next);
    commands.setMuted(next);
  }, [muted, commands]);

  const toggleFullscreen = useCallback(() => {
    commands.setFullscreen(!(snapshot?.fullscreen ?? false));
    autoHide.bump();
  }, [commands, snapshot?.fullscreen, autoHide]);

  const toggleInfo = useCallback(() => {
    setInfoOpen((value) => {
      const next = !value;
      if (!next) {
        setMediaInfo(null);
        setInfoError(null);
      }
      announce(next ? '已打开播放信息' : '已关闭播放信息');
      return next;
    });
  }, [announce]);

  const applyPicture = useCallback(
    (mode: string, zoom: number, quiet = false) => {
      const safeMode = PICTURE_MODE_ORDER.includes(mode) ? mode : 'fit';
      const safeZoom = clampZoom(zoom);
      setPictureOverride({ mode: safeMode, zoom: safeZoom });
      commands.setPicture(safeMode, safeZoom);
      if (!quiet) {
        announce(
          `画面：${PICTURE_MODE_LABELS[safeMode] ?? safeMode}，缩放 ${safeZoom}%`,
        );
      }
    },
    [commands, announce],
  );

  const selectPictureMode = useCallback(
    (mode: string) => {
      applyPicture(mode, picture.zoom);
      autoHide.bump();
    },
    [applyPicture, picture.zoom, autoHide],
  );

  const changeZoom = useCallback(
    (nextZoom: number, quiet = false) => {
      applyPicture(picture.mode, nextZoom, quiet);
      autoHide.bump();
    },
    [applyPicture, picture.mode, autoHide],
  );

  const resetZoom = useCallback(() => {
    applyPicture(picture.mode, 100);
    autoHide.bump();
  }, [applyPicture, picture.mode, autoHide]);

  const cyclePictureMode = useCallback(() => {
    const index = PICTURE_MODE_ORDER.indexOf(picture.mode);
    const nextMode = PICTURE_MODE_ORDER[(index + 1) % PICTURE_MODE_ORDER.length];
    applyPicture(nextMode, picture.zoom);
    autoHide.bump();
  }, [applyPicture, picture.mode, picture.zoom, autoHide]);

  const selectTrack = useCallback(
    (kind: 'subtitle' | 'audio', trackId: number | null) => {
      commands.selectTrack(kind, trackId);
      const track = tracks.find((item) => item.kind === kind && item.id === trackId);
      if (track) {
        announce(`已切换到 ${trackLabel(track)}`);
      } else {
        announce(kind === 'subtitle' ? '字幕已关闭' : '音轨已关闭');
      }
    },
    [commands, tracks, announce],
  );

  const toggleSubtitles = useCallback(() => {
    const subtitles = tracksOfKind(tracks, 'subtitle');
    if (subtitles.some((track) => track.selected)) {
      selectTrack('subtitle', null);
      return;
    }
    const next = subtitles.find((track) => track.defaultTrack) ?? subtitles[0];
    if (!next) {
      announce('没有可用字幕');
      return;
    }
    selectTrack('subtitle', next.id);
  }, [tracks, selectTrack, announce]);

  /**
   * 退出播放层：停止当前会话并关闭控制层窗口，等停止完成后再关窗，确保进度落库与广播不丢失。
   * - 关闭按钮（×）使用 returnToLibrary=false：播放中 / 播放结束状态都只退出播放层，
   *   主窗口保持原页面（从详情页起播则回到详情页，从媒体库 / 搜索页起播则回到对应页面）；
   * - 带“返回媒体库”文案的按钮使用 returnToLibrary=true：显式请求主窗口切回媒体库。
   */
  const exitPlayback = useCallback(
    (returnToLibrary: boolean) => {
      void (async () => {
        try {
          await commands.stop({ returnToLibrary });
        } finally {
          void closeWindow();
        }
      })();
    },
    [commands],
  );
  /** 右上角 ×：只退出播放状态，保留进入播放前的页面上下文。 */
  const closePlayback = useCallback(() => exitPlayback(false), [exitPlayback]);
  /** 明确的“返回媒体库”动作：停止播放并让主窗口切回媒体库。 */
  const backToLibrary = useCallback(() => exitPlayback(true), [exitPlayback]);

  // ── 播放窗口移动/缩放：鼠标拖曳顶部区域移动，拖曳四边/四角缩放 ──
  const beginWindowDrag = useCallback(
    (dir: WindowDragDir) => (event: ReactPointerEvent<HTMLElement>) => {
      if (event.button !== 0 || snapshot?.fullscreen || active === null) return;
      const targetEl = event.target as HTMLElement;
      if (targetEl.closest('button, a, input, select, textarea, [role="slider"]')) return;
      event.preventDefault();
      event.stopPropagation();
      const currentTarget = event.currentTarget;
      try {
        currentTarget.setPointerCapture(event.pointerId);
      } catch {
        /* 捕获失败时仍由 window 监听器处理 */
      }
      const id = ++windowDragSeq.current;
      const state: WindowDragState = {
        id,
        dir,
        sessionId: active.sessionId,
        pointerId: event.pointerId,
        startX: event.screenX,
        startY: event.screenY,
        dpr: window.devicePixelRatio || 1,
        startRect: null,
        target: currentTarget,
        lastSent: null,
      };
      windowDragRef.current = state;
      setWindowDragActive(true);
      autoHide.setScrubbing(true);
      const fallback = fallbackOverlayRect();
      void ipc
        .playbackWindowRect(active.sessionId)
        .then((rect) => {
          if (windowDragRef.current?.id === id) {
            windowDragRef.current.startRect = rect ?? fallback;
          }
        })
        .catch(() => {
          if (windowDragRef.current?.id === id) {
            windowDragRef.current.startRect = fallback;
          }
        });
    },
    [active, autoHide.setScrubbing, snapshot?.fullscreen],
  );

  useEffect(() => {
    if (!windowDragActive) return;
    let raf = 0;
    let pending: WindowRectDto | null = null;
    const flush = () => {
      raf = 0;
      const drag = windowDragRef.current;
      if (!drag || pending === null) return;
      const rect = pending;
      pending = null;
      drag.lastSent = rect;
      void ipc.playbackWindowSetRect(drag.sessionId, rect).catch(() => {
        /* 窗口在崩溃/恢复瞬间可能不存在：忽略本次调整 */
      });
    };
    const onMove = (event: PointerEvent) => {
      const drag = windowDragRef.current;
      if (!drag || event.pointerId !== drag.pointerId || drag.startRect === null) return;
      const dx = Math.round((event.screenX - drag.startX) * drag.dpr);
      const dy = Math.round((event.screenY - drag.startY) * drag.dpr);
      const next = computeWindowDragRect(drag.startRect, drag.dir, dx, dy);
      const last = drag.lastSent;
      if (
        last !== null &&
        last.x === next.x &&
        last.y === next.y &&
        last.width === next.width &&
        last.height === next.height
      ) {
        return;
      }
      pending = next;
      if (raf === 0) raf = window.requestAnimationFrame(flush);
    };
    const finish = (event: PointerEvent) => {
      const drag = windowDragRef.current;
      if (!drag || event.pointerId !== drag.pointerId) return;
      if (raf !== 0) {
        window.cancelAnimationFrame(raf);
        raf = 0;
      }
      if (pending !== null) flush();
      try {
        if (drag.target.hasPointerCapture(drag.pointerId)) {
          drag.target.releasePointerCapture(drag.pointerId);
        }
      } catch {
        /* 已释放 */
      }
      windowDragRef.current = null;
      setWindowDragActive(false);
      autoHideRef.current?.setScrubbing(false);
      autoHideRef.current?.bump();
    };
    window.addEventListener('pointermove', onMove, true);
    window.addEventListener('pointerup', finish, true);
    window.addEventListener('pointercancel', finish, true);
    return () => {
      window.removeEventListener('pointermove', onMove, true);
      window.removeEventListener('pointerup', finish, true);
      window.removeEventListener('pointercancel', finish, true);
      // 仅组件卸载/拖拽结束清理；若结束时仍有待发送的矩形则补发最后一次。
      if (raf !== 0) {
        window.cancelAnimationFrame(raf);
        raf = 0;
      }
      if (pending !== null) flush();
    };
  }, [windowDragActive]);

  // ── 快捷键：全部来自可自定义的绑定表；Esc 始终负责关闭菜单/退出全屏 ──
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (isComposing(event)) return;
      const key = event.key;

      if (key === 'Escape') {
        event.preventDefault();
        if (openMenu !== null) {
          setOpenMenu(null);
          return;
        }
        if (drawer !== null) {
          setDrawer(null);
          return;
        }
        if (infoOpen) {
          setInfoOpen(false);
          setMediaInfo(null);
          setInfoError(null);
          return;
        }
        const isFullscreen = snapshot?.fullscreen ?? false;
        if (isFullscreen) {
          if (escExitsFullscreen) {
            commands.setFullscreen(false);
            autoHide.bump();
            return;
          }
          if (autoHide.visible) {
            autoHide.hideNow();
            return;
          }
          commands.setFullscreen(false);
          autoHide.bump();
          return;
        }
        if (autoHide.visible) {
          autoHide.hideNow();
        }
        return;
      }

      // 菜单/抽屉打开时把按键留给控件本身（Enter/空格激活、方向键选择）。
      if (openMenu !== null || drawer !== null) return;
      if (isEditableTarget(event.target)) return;

      const token = bindingFromEvent(event);
      if (token === null) return;
      const action = actionForToken(shortcutMap, token);
      if (action === null) return;
      event.preventDefault();
      autoHide.bump();
      // 按住空格/K 时系统会持续派发 repeat 按键：忽略自动重复，避免暂停/播放或片尾重播被连发触发。
      if (event.repeat && action === 'toggle_pause') return;

      switch (action) {
        case 'toggle_pause':
          togglePlayback();
          break;
        case 'seek_backward':
          seekRelative(-seekSmallMs);
          break;
        case 'seek_forward':
          seekRelative(seekSmallMs);
          break;
        case 'seek_backward_large':
          seekRelative(-seekLargeMs);
          break;
        case 'seek_forward_large':
          seekRelative(seekLargeMs);
          break;
        case 'volume_up':
          changeVolume(volume + volumeStep);
          break;
        case 'volume_down':
          changeVolume(volume - volumeStep);
          break;
        case 'mute':
          toggleMute();
          break;
        case 'fullscreen':
          toggleFullscreen();
          break;
        case 'subtitles':
          toggleSubtitles();
          break;
        case 'info':
          toggleInfo();
          break;
        case 'cycle_aspect':
          cyclePictureMode();
          break;
        case 'zoom_in':
          changeZoom(picture.zoom + ZOOM_STEP_SHORTCUT);
          break;
        case 'zoom_out':
          changeZoom(picture.zoom - ZOOM_STEP_SHORTCUT);
          break;
        case 'zoom_reset':
          resetZoom();
          break;
        default:
          break;
      }
    };

    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  });

  const onChromeBlur = (event: FocusEvent<HTMLDivElement>) => {
    const next = event.relatedTarget;
    if (next instanceof Node && event.currentTarget.contains(next)) return;
    autoHide.setFocusInControls(false);
  };

  const onChromePointerUp = (event: ReactPointerEvent<HTMLDivElement>) => {
    // 鼠标点击后把焦点还给文档，键盘焦点才继续阻止自动隐藏。
    const activeElement = document.activeElement;
    if (activeElement instanceof HTMLElement && event.currentTarget.contains(activeElement)) {
      activeElement.blur();
    }
  };

  const subtitleActive = tracks.some((track) => track.kind === 'subtitle' && track.selected);
  const pictureCustomized = picture.mode !== 'fit' || picture.zoom !== 100;
  const pictureHint = pictureCustomized
    ? `${PICTURE_MODE_LABELS[picture.mode] ?? picture.mode}${picture.zoom !== 100 ? ` · ${picture.zoom}%` : ''}`
    : null;
  const timeRight =
    durationMs === null
      ? '--:--'
      : timeMode === 'remaining'
        ? `-${formatTimecode(Math.max(0, durationMs - displayMs))}`
        : formatTimecode(durationMs);

  return (
    <div
      className={cx('ov', !autoHide.visible && 'ov--hidden', windowDragActive && 'ov--windowing')}
      onPointerMove={autoHide.bump}
    >
      <div
        className="ov__surface"
        onClick={() => {
          if (clickAction === 'toggle_pause') togglePlayback();
          autoHide.bump();
        }}
        onDoubleClick={() => {
          if (doubleClickAction === 'fullscreen') {
            toggleFullscreen();
          } else if (doubleClickAction === 'toggle_pause') {
            togglePlayback();
          }
          autoHide.bump();
        }}
      />

      {active !== null && snapshot !== null && snapshot.fullscreen !== true ? (
        <>
          {WINDOW_RESIZE_DIRS.map((dir) => (
            <div
              key={dir}
              className={`ov-resize ov-resize--${dir}`}
              aria-hidden="true"
              onPointerDown={beginWindowDrag(dir)}
            />
          ))}
        </>
      ) : null}

      <div
        className={cx('ov__chrome', autoHide.visible && 'ov__chrome--visible')}
        inert={autoHide.visible ? undefined : true}
        onPointerEnter={() => autoHide.setPointerOverControls(true)}
        onPointerLeave={() => autoHide.setPointerOverControls(false)}
        onFocusCapture={() => autoHide.setFocusInControls(true)}
        onBlurCapture={onChromeBlur}
        onPointerUp={onChromePointerUp}
      >
        <header className="ov__top" onPointerDown={beginWindowDrag('move')}>
          <IconButton label="返回媒体库" onClick={backToLibrary}>
            <ArrowLeft size={20} aria-hidden="true" />
          </IconButton>
          <div className="ov__title">
            <p className="ov__title-main">{title}</p>
          </div>
          {pictureHint ? <span className="ov__pic-badge mono">{pictureHint}</span> : null}
          <IconButton label={infoOpen ? '隐藏播放信息' : '播放信息'} active={infoOpen} onClick={toggleInfo}>
            <Info size={20} aria-hidden="true" />
          </IconButton>
          <IconButton
            label="章节"
            active={drawer === 'chapters'}
            onClick={() => setDrawer(drawer === 'chapters' ? null : 'chapters')}
          >
            <ListVideo size={20} aria-hidden="true" />
          </IconButton>
          <IconButton
            label="播放链路"
            active={drawer === 'diagnostics'}
            onClick={() => setDrawer(drawer === 'diagnostics' ? null : 'diagnostics')}
          >
            <Activity size={20} aria-hidden="true" />
          </IconButton>
          <IconButton label="退出播放" className="ov__close" onClick={closePlayback}>
            <X size={20} aria-hidden="true" />
          </IconButton>
        </header>

        <footer className="ov__bottom">
          <Timeline
            sessionId={sessionId}
            displayMs={displayMs}
            durationMs={durationMs}
            chapters={chapters}
            onScrubStart={() => autoHide.setScrubbing(true)}
            onScrub={(positionMs) => setScrubMs(positionMs)}
            onScrubEnd={(positionMs) => {
              autoHide.setScrubbing(false);
              setScrubMs(null);
              issueSeek(positionMs);
            }}
          />

          <div className="ov__controls">
            <div className="ov__controls-left">
              <IconButton label={ended ? '重播' : paused ? '播放' : '暂停'} onClick={togglePlayback}>
                {ended || paused ? (
                  <Play size={20} aria-hidden="true" />
                ) : (
                  <Pause size={20} aria-hidden="true" />
                )}
              </IconButton>
              <IconButton
                label={`后退 ${Math.round(seekSmallMs / 1000)} 秒`}
                onClick={() => seekRelative(-seekSmallMs)}
              >
                <RotateCcw size={18} aria-hidden="true" />
              </IconButton>
              <IconButton
                label={`前进 ${Math.round(seekSmallMs / 1000)} 秒`}
                onClick={() => seekRelative(seekSmallMs)}
              >
                <RotateCw size={18} aria-hidden="true" />
              </IconButton>
              <IconButton
                label={muted ? '取消静音' : '静音'}
                active={openMenu === 'volume'}
                onClick={() => setOpenMenu(openMenu === 'volume' ? null : 'volume')}
              >
                {muted ? <VolumeX size={20} aria-hidden="true" /> : <Volume2 size={20} aria-hidden="true" />}
              </IconButton>
              {snapshot !== null ? (
                <span className="ov__time mono">
                  {formatTimecode(displayMs)}
                  <span className="ov__time-sep"> / </span>
                  {timeRight}
                </span>
              ) : null}
            </div>

            <div className="ov__controls-right">
              <IconButton
                label="画面与缩放"
                active={openMenu === 'picture' || pictureCustomized}
                onClick={() => setOpenMenu(openMenu === 'picture' ? null : 'picture')}
              >
                <Scaling size={20} aria-hidden="true" />
              </IconButton>
              <IconButton
                label="字幕"
                active={subtitleActive || openMenu === 'subtitle'}
                onClick={() => setOpenMenu(openMenu === 'subtitle' ? null : 'subtitle')}
              >
                <Captions size={20} aria-hidden="true" />
              </IconButton>
              <IconButton
                label="音轨"
                active={openMenu === 'audio'}
                onClick={() => setOpenMenu(openMenu === 'audio' ? null : 'audio')}
              >
                <AudioLines size={20} aria-hidden="true" />
              </IconButton>
              <IconButton
                label="倍速"
                active={openMenu === 'speed' || Math.abs(speed - 1) > 0.01}
                onClick={() => setOpenMenu(openMenu === 'speed' ? null : 'speed')}
              >
                <Gauge size={20} aria-hidden="true" />
              </IconButton>
              <IconButton
                label={snapshot?.fullscreen === true ? '退出全屏' : '全屏'}
                onClick={toggleFullscreen}
              >
                {snapshot?.fullscreen === true ? (
                  <Minimize size={20} aria-hidden="true" />
                ) : (
                  <Maximize size={20} aria-hidden="true" />
                )}
              </IconButton>
            </div>
          </div>
        </footer>
      </div>

      <PlaybackInfoPanel
        open={infoOpen}
        onClose={() => {
          setInfoOpen(false);
          setMediaInfo(null);
          setInfoError(null);
        }}
        title={title}
        snapshot={snapshot}
        mediaInfo={mediaInfo}
        errorCode={infoError}
        pictureMode={picture.mode}
        zoomPercent={picture.zoom}
      />

      {recovering || terminalError ? (
        <CrashPanel
          recovering={recovering}
          lastPositionMs={confirmedMs}
          onRetry={retryFromCheckpoint}
          onDiagnostics={() => setDrawer('diagnostics')}
          onBack={backToLibrary}
        />
      ) : null}

      {!recovering && !terminalError && ended ? (
        <EndedPanel
          reasonLabel={hot.ended ? endReasonLabel(hot.ended) : '播放结束'}
          onReplay={replay}
          onBack={backToLibrary}
        />
      ) : null}

      {!recovering && !terminalError && !ended && firstFrameVisible ? (
        <FirstFramePanel
          title={title}
          imageBaseUrl={appSnapshot?.imageBaseUrl ?? ''}
          posterKey={card?.posterKey ?? null}
          dominantColor={card?.dominantColor ?? null}
          slow={firstFrameSlow}
          onCancel={() => void commands.stop()}
          onDiagnostics={() => setDrawer('diagnostics')}
        />
      ) : null}

      <OverlayMenus
        openMenu={openMenu}
        onClose={() => setOpenMenu(null)}
        tracks={tracks}
        speed={speed}
        volume={volume}
        muted={muted}
        pictureMode={picture.mode}
        zoomPercent={picture.zoom}
        onSelectTrack={selectTrack}
        onSelectSpeed={(value) => commands.setSpeed(value)}
        onVolumeChange={changeVolume}
        onToggleMute={toggleMute}
        onSelectPictureMode={selectPictureMode}
        onZoomChange={(value) => changeZoom(value, true)}
        onZoomReset={resetZoom}
      />

      <ChaptersDrawer
        open={drawer === 'chapters'}
        onClose={() => setDrawer(null)}
        chapters={chapters}
        positionMs={displayMs}
        onSeek={(positionMs) => {
          issueSeek(positionMs);
          setDrawer(null);
        }}
      />

      <DiagnosticsDrawer
        open={drawer === 'diagnostics'}
        onClose={() => setDrawer(null)}
        hot={hot}
        lastCorrelationId={lastCorrelationId}
      />

      {notice ? (
        <div className="ov-notice" role="alert">
          <div className="ov-notice__body">
            <p className="ov-notice__title">{notice.title}</p>
            <p className="ov-notice__desc">{notice.hint}</p>
            {notice.correlationId ? (
              <p className="ov-notice__id mono">关联编号 {notice.correlationId}</p>
            ) : null}
          </div>
          <IconButton label="关闭提示" onClick={() => setNotice(null)}>
            <X size={18} aria-hidden="true" />
          </IconButton>
        </div>
      ) : null}

      <div className="sr-only" role="status" aria-live="polite" aria-atomic="true">
        {message}
      </div>
    </div>
  );
}
