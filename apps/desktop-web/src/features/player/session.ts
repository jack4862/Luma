import { useCallback } from 'react';
import type {
  CommandReceipt,
  PlaybackCommand,
  PlaybackEvent,
  PlaybackReceipt,
  PlayerSnapshot,
  TrackKind,
} from '../../bindings';
import type { LumaError } from '../../shared/errors';
import { asLumaError } from '../../shared/errors';
import { newRequestId } from '../../shared/ids';
import { createChannel, ipc } from '../../shared/ipc';
import { playerStore } from './store';

/**
 * 播放会话动作：只发意图，等 Rust 回执或 Channel 事件确认。
 * 播放位置永远来自后端快照/事件。
 */

/** 发起播放：创建会话 Channel，收到回执后绑定热状态。 */
export async function startPlayback(fileId: string, startMs: number | null): Promise<PlaybackReceipt> {
  const channel = createChannel<PlaybackEvent>();
  channel.onmessage = (event) => playerStore.push(event);
  const receipt = await ipc.playbackPlay({ fileId, requestId: newRequestId(), startMs }, channel);
  playerStore.attach(receipt.sessionId, receipt.generation, receipt.initial);
  return receipt;
}

/** 订阅已存在的会话（overlay 窗口在启动时使用）。 */
export async function subscribePlayback(
  sessionId: string,
  generation: number,
): Promise<PlayerSnapshot> {
  const channel = createChannel<PlaybackEvent>();
  channel.onmessage = (event) => playerStore.push(event);
  const snapshot = await ipc.playbackSubscribe(sessionId, channel);
  playerStore.attach(sessionId, generation, snapshot);
  return snapshot;
}

export interface PlayerCommands {
  togglePause: () => void;
  seekTo: (positionMs: number) => void;
  seekBy: (deltaMs: number, baseMs: number) => void;
  setVolume: (volume: number) => void;
  setMuted: (muted: boolean) => void;
  setSpeed: (speed: number) => void;
  setFullscreen: (fullscreen: boolean) => void;
  selectTrack: (kind: TrackKind, trackId: number | null) => void;
  setPicture: (pictureMode: string, zoomPercent: number) => void;
  /** 停止会话；默认保持主窗口当前页面，`returnToLibrary` 为 true 时才请求主窗口切回媒体库。 */
  stop: (options?: { returnToLibrary?: boolean }) => Promise<void>;
}

/**
 * 命令发送器：统一处理“无会话”“回执被拒”“IPC 失败”，
 * 失败通过 onError 上抛给调用方（按错误码分支）。
 */
export function usePlayerCommands(options: {
  onError: (error: LumaError) => void;
  onRejected?: () => void;
}): PlayerCommands {
  const { onError, onRejected } = options;

  const send = useCallback(
    (command: PlaybackCommand): void => {
      const sessionId = playerStore.getSnapshot().sessionId;
      if (sessionId === null) return;
      void ipc
        .playbackCommand(sessionId, command)
        .then((receipt: CommandReceipt) => {
          if (!receipt.accepted) onRejected?.();
        })
        .catch((error: unknown) => {
          onError(asLumaError(error));
        });
    },
    [onError, onRejected],
  );

  const stop = useCallback(
    (options?: { returnToLibrary?: boolean }): Promise<void> => {
      const sessionId = playerStore.getSnapshot().sessionId;
      if (sessionId === null) return Promise.resolve();
      return ipc
        .playbackStop(sessionId, { returnToLibrary: options?.returnToLibrary === true })
        .catch((error: unknown) => {
          onError(asLumaError(error));
        });
    },
    [onError],
  );

  return {
    togglePause: () => send({ type: 'togglePause' }),
    seekTo: (positionMs) => send({ type: 'seek', positionMs }),
    seekBy: (deltaMs, baseMs) => send({ type: 'seek', positionMs: Math.max(0, Math.round(baseMs + deltaMs)) }),
    setVolume: (volume) => send({ type: 'setVolume', volume }),
    setMuted: (muted) => send({ type: 'setMute', muted }),
    setSpeed: (speed) => send({ type: 'setSpeed', speed }),
    setFullscreen: (fullscreen) => send({ type: 'setFullscreen', fullscreen }),
    selectTrack: (kind, trackId) => send({ type: 'selectTrack', kind, trackId }),
    setPicture: (pictureMode, zoomPercent) => send({ type: 'setPicture', pictureMode, zoomPercent }),
    stop,
  };
}
