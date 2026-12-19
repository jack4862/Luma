import { useSyncExternalStore } from 'react';

type Listener = () => void;

/**
 * “媒体库有更新”标记：投影变更事件只置位，不自动重排正在浏览的列表，
 * 由用户点击“有新内容，点击更新”后再失效查询。
 */
class FreshnessStore {
  private fresh = false;
  private readonly listeners = new Set<Listener>();

  getSnapshot = (): boolean => this.fresh;

  subscribe = (listener: Listener): (() => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };

  markFresh(): void {
    if (this.fresh) return;
    this.fresh = true;
    this.emit();
  }

  consume(): void {
    if (!this.fresh) return;
    this.fresh = false;
    this.emit();
  }

  private emit(): void {
    for (const listener of this.listeners) listener();
  }
}

export const freshness = new FreshnessStore();

export function useHasFreshItems(): boolean {
  return useSyncExternalStore(freshness.subscribe, freshness.getSnapshot, freshness.getSnapshot);
}
