import { useSyncExternalStore } from 'react';
import type { EndReason, ErrorCode, PlaybackEvent, PlayerSnapshot } from '../../bindings';

/**
 * 播放热状态：独立外部 store，由会话 Channel 写入。
 * 不进 TanStack Query 缓存、不持久化、不用前端计时器推算位置。
 */

export interface PlayerError {
  code: ErrorCode;
  message: string;
}

export interface PlayerHotState {
  sessionId: string | null;
  generation: number;
  snapshot: PlayerSnapshot | null;
  /** 只在权威快照事件到达时自增，用于清除音量/静音等乐观 UI 覆盖。 */
  snapshotRev: number;
  error: PlayerError | null;
  ended: EndReason | null;
}

export function createInitialPlayerState(): PlayerHotState {
  return {
    sessionId: null,
    generation: 0,
    snapshot: null,
    snapshotRev: 0,
    error: null,
    ended: null,
  };
}

/**
 * 过期事件判定：会话不同、或代次更旧，一律丢弃。
 * 同一会话的更高代次（恢复后的新代次）仍然接受。
 */
export function isStaleEvent(state: PlayerHotState, event: PlaybackEvent): boolean {
  if (state.sessionId === null) return true;
  if (event.sessionId !== state.sessionId) return true;
  return event.generation < state.generation;
}

/** 纯 reducer：按 sessionId/generation 丢弃过期事件后折叠成新状态。 */
export function reducePlaybackEvent(state: PlayerHotState, event: PlaybackEvent): PlayerHotState {
  if (isStaleEvent(state, event)) return state;

  const base: PlayerHotState = { ...state, generation: event.generation };

  switch (event.type) {
    case 'snapshot':
      return {
        ...base,
        snapshot: event.state,
        snapshotRev: state.snapshotRev + 1,
        error: null,
        ended: null,
      };

    case 'position': {
      if (state.snapshot === null) return base;
      return { ...base, snapshot: { ...state.snapshot, positionMs: event.positionMs } };
    }

    case 'tracks': {
      if (state.snapshot === null) return base;
      return { ...base, snapshot: { ...state.snapshot, tracks: event.tracks } };
    }

    case 'ended':
      return { ...base, ended: event.reason };

    case 'error':
      return { ...base, error: { code: event.code, message: event.message } };
  }
}

type Listener = () => void;

const BUFFER_LIMIT = 64;

/**
 * 外部 store：attach 时绑定会话与代次；attach 之前到达的事件先缓冲，
 * 绑定后只重放属于该会话的事件。
 */
class PlayerStore {
  private state: PlayerHotState = createInitialPlayerState();
  private buffer: PlaybackEvent[] = [];
  private readonly listeners = new Set<Listener>();

  getSnapshot = (): PlayerHotState => this.state;

  subscribe = (listener: Listener): (() => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };

  /** 绑定会话：写入权威初始快照，并重放缓冲中属于该会话的事件。 */
  attach(sessionId: string, generation: number, snapshot: PlayerSnapshot): void {
    let next: PlayerHotState = {
      sessionId,
      generation,
      snapshot,
      snapshotRev: 1,
      error: null,
      ended: null,
    };
    const buffered = this.buffer;
    this.buffer = [];
    for (const event of buffered) {
      if (event.sessionId !== sessionId) continue;
      next = reducePlaybackEvent(next, event);
    }
    this.commit(next);
  }

  /** 写入一条 Channel 事件。 */
  push(event: PlaybackEvent): void {
    if (this.state.sessionId === null || event.sessionId !== this.state.sessionId) {
      this.buffer.push(event);
      if (this.buffer.length > BUFFER_LIMIT) this.buffer.shift();
      return;
    }
    this.commit(reducePlaybackEvent(this.state, event));
  }

  /** 解除绑定：会话结束后清空热状态。 */
  detach(): void {
    if (this.state.sessionId === null && this.buffer.length === 0) return;
    this.buffer = [];
    this.commit(createInitialPlayerState());
  }

  clearError(): void {
    if (this.state.error === null) return;
    this.commit({ ...this.state, error: null });
  }

  private commit(next: PlayerHotState): void {
    if (next === this.state) return;
    this.state = next;
    for (const listener of this.listeners) listener();
  }
}

export const playerStore = new PlayerStore();

export function usePlayerHotState(): PlayerHotState {
  return useSyncExternalStore(playerStore.subscribe, playerStore.getSnapshot, playerStore.getSnapshot);
}
