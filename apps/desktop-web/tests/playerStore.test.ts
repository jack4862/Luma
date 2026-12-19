import { beforeEach, describe, expect, it } from 'vitest';
import type { PlaybackEvent, PlayerSnapshot } from '../src/bindings';
import {
  createInitialPlayerState,
  isStaleEvent,
  playerStore,
  reducePlaybackEvent,
} from '../src/features/player/store';
import type { PlayerHotState } from '../src/features/player/store';

const snapshot: PlayerSnapshot = {
  state: 'playing',
  positionMs: 1_000,
  durationMs: 60_000,
  paused: false,
  volume: 80,
  muted: false,
  speed: 1,
  voConfigured: true,
  fileLoaded: true,
  eofReached: false,
  fullscreen: false,
  tracks: [],
  chapters: [],
};

function position(sessionId: string, generation: number, positionMs: number): PlaybackEvent {
  return { type: 'position', sessionId, generation, positionMs };
}

function attached(overrides: Partial<PlayerHotState> = {}): PlayerHotState {
  return {
    sessionId: 's1',
    generation: 3,
    snapshot,
    snapshotRev: 1,
    error: null,
    ended: null,
    ...overrides,
  };
}

describe('isStaleEvent', () => {
  it('未绑定会话时一律过期', () => {
    expect(isStaleEvent(createInitialPlayerState(), position('s1', 1, 0))).toBe(true);
  });

  it('不同会话与更旧代次过期', () => {
    const state = attached();
    expect(isStaleEvent(state, position('s2', 3, 0))).toBe(true);
    expect(isStaleEvent(state, position('s1', 2, 0))).toBe(true);
    expect(isStaleEvent(state, position('s1', 3, 0))).toBe(false);
    expect(isStaleEvent(state, position('s1', 4, 0))).toBe(false);
  });
});

describe('reducePlaybackEvent', () => {
  it('过期事件返回同一状态对象', () => {
    const state = attached();
    expect(reducePlaybackEvent(state, position('other', 9, 5_000))).toBe(state);
    expect(reducePlaybackEvent(state, position('s1', 1, 5_000))).toBe(state);
  });

  it('位置事件只更新位置，不动权威快照计数', () => {
    const next = reducePlaybackEvent(attached(), position('s1', 3, 5_000));
    expect(next.snapshot?.positionMs).toBe(5_000);
    expect(next.snapshotRev).toBe(1);
    expect(next.snapshot).not.toBe(snapshot);
  });

  it('快照事件自增权威计数并清除错误与结束原因', () => {
    const state = attached({ snapshotRev: 4, error: { code: 'MPV_CRASHED', message: 'x' }, ended: 'error' });
    const next = reducePlaybackEvent(state, {
      type: 'snapshot',
      sessionId: 's1',
      generation: 3,
      state: { ...snapshot, paused: true },
    });
    expect(next.snapshotRev).toBe(5);
    expect(next.snapshot?.paused).toBe(true);
    expect(next.error).toBeNull();
    expect(next.ended).toBeNull();
  });

  it('没有快照时位置与轨道事件不凭空造快照', () => {
    const state = attached({ snapshot: null });
    expect(reducePlaybackEvent(state, position('s1', 3, 5_000)).snapshot).toBeNull();
    expect(
      reducePlaybackEvent(state, { type: 'tracks', sessionId: 's1', generation: 3, tracks: [] }).snapshot,
    ).toBeNull();
  });

  it('接受同一会话的更高代次并记录错误与结束原因', () => {
    const state = attached();
    const ended = reducePlaybackEvent(state, { type: 'ended', sessionId: 's1', generation: 4, reason: 'eof' });
    expect(ended.generation).toBe(4);
    expect(ended.ended).toBe('eof');

    const failed = reducePlaybackEvent(state, {
      type: 'error',
      sessionId: 's1',
      generation: 4,
      code: 'MPV_CRASHED',
      message: '播放器中断',
    });
    expect(failed.error).toEqual({ code: 'MPV_CRASHED', message: '播放器中断' });
  });
});

describe('playerStore', () => {
  beforeEach(() => {
    playerStore.detach();
  });

  it('绑定前的同会话事件被缓冲，绑定后重放', () => {
    playerStore.push(position('s1', 2, 9_000));
    playerStore.push(position('other', 2, 1_000));
    expect(playerStore.getSnapshot().sessionId).toBeNull();

    playerStore.attach('s1', 2, snapshot);
    const state = playerStore.getSnapshot();
    expect(state.sessionId).toBe('s1');
    expect(state.snapshotRev).toBe(1);
    expect(state.snapshot?.positionMs).toBe(9_000);
  });

  it('绑定后丢弃其它会话与更旧代次的事件', () => {
    playerStore.attach('s1', 3, snapshot);
    const before = playerStore.getSnapshot();
    playerStore.push(position('s2', 3, 1_000));
    playerStore.push(position('s1', 2, 1_000));
    expect(playerStore.getSnapshot()).toBe(before);

    playerStore.push(position('s1', 3, 2_000));
    expect(playerStore.getSnapshot().snapshot?.positionMs).toBe(2_000);
  });

  it('解除绑定后清空热状态', () => {
    playerStore.attach('s1', 3, snapshot);
    playerStore.detach();
    expect(playerStore.getSnapshot()).toEqual(createInitialPlayerState());
  });

  it('订阅者只在状态变化时收到通知', () => {
    let calls = 0;
    const unsubscribe = playerStore.subscribe(() => {
      calls += 1;
    });
    playerStore.attach('s1', 3, snapshot);
    playerStore.push(position('s1', 1, 1_000));
    expect(calls).toBe(1);
    unsubscribe();
  });
});
