import { useSyncExternalStore } from 'react';
import type { JobProgress } from '../../bindings';

/**
 * 扫描进度：来自 `scan_start` 专属 Channel 的外部 store。
 * 进度按 jobId 记录，会话登记与进度到达的先后顺序无关。
 */

export interface ScanSession {
  scanId: string;
  jobId: string;
  sourceId: string;
  startedAt: number;
}

export interface ScanState {
  sessions: ScanSession[];
  progress: Record<string, JobProgress>;
}

const MAX_FINISHED_SESSIONS = 5;
const MAX_PENDING_PROGRESS = 8;

class ScanStore {
  private state: ScanState = { sessions: [], progress: {} };
  private readonly listeners = new Set<() => void>();

  getSnapshot = (): ScanState => this.state;

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };

  /** 登记一次扫描会话（收到 ScanReceipt 后调用）。 */
  begin(session: { scanId: string; jobId: string; sourceId: string }): void {
    const sessions = this.state.sessions.filter((item) => item.scanId !== session.scanId);
    sessions.push({ ...session, startedAt: Date.now() });
    this.commit(sessions, this.state.progress);
  }

  /**
   * 写入一条进度（来自 Channel 或全局 job_progress 事件）。
   * - 轮询信道的中间帧只带状态（processed=0、无 total），不能覆盖事件流已上报的细粒度进度；
   * - 终态帧可能不带计数，保留此前已处理的文件数与 total。
   */
  push(progress: JobProgress): void {
    const previous = this.state.progress[progress.jobId];
    let next = progress;
    if (previous !== undefined) {
      if (progress.terminal) {
        next = {
          ...progress,
          processed: Math.max(previous.processed, progress.processed),
          total: progress.total ?? previous.total,
          message: progress.message ?? previous.message,
        };
      } else if (
        progress.processed === 0 &&
        progress.total === null &&
        !previous.terminal &&
        (previous.processed > 0 || previous.total !== null)
      ) {
        next = {
          ...previous,
          kind: progress.kind,
          state: progress.state,
          phase: previous.phase === 'queued' ? progress.phase : previous.phase,
        };
      }
    }
    this.commit(this.state.sessions, { ...this.state.progress, [progress.jobId]: next });
  }

  /** 移除一条会话（用户手动清除已结束的扫描）。 */
  remove(scanId: string): void {
    const target = this.state.sessions.find((item) => item.scanId === scanId);
    const nextProgress = { ...this.state.progress };
    if (target !== undefined) delete nextProgress[target.jobId];
    this.commit(
      this.state.sessions.filter((item) => item.scanId !== scanId),
      nextProgress,
    );
  }

  private commit(sessions: ScanSession[], progress: Record<string, JobProgress>): void {
    // 已结束的会话只保留最近几条；同一毫秒内登记的按登记顺序靠后者优先。
    const finished = sessions
      .map((item, index) => ({ item, index }))
      .filter(({ item }) => progress[item.jobId]?.terminal === true)
      .sort((a, b) => b.item.startedAt - a.item.startedAt || b.index - a.index)
      .slice(0, MAX_FINISHED_SESSIONS);
    const keepFinished = new Set(finished.map(({ item }) => item.scanId));
    const kept = sessions.filter(
      (item) => progress[item.jobId]?.terminal !== true || keepFinished.has(item.scanId),
    );
    const keptJobIds = new Set(kept.map((item) => item.jobId));
    const droppedJobIds = new Set(
      sessions.filter((item) => !keptJobIds.has(item.jobId)).map((item) => item.jobId),
    );

    const nextProgress: Record<string, JobProgress> = {};
    const pending: Array<[string, JobProgress]> = [];
    for (const [jobId, value] of Object.entries(progress)) {
      if (droppedJobIds.has(jobId)) continue;
      if (keptJobIds.has(jobId)) nextProgress[jobId] = value;
      else pending.push([jobId, value]);
    }
    // 进度先于会话登记到达时先暂存，等 begin 接上；暂存量有上限。
    for (const [jobId, value] of pending.slice(-MAX_PENDING_PROGRESS)) {
      nextProgress[jobId] = value;
    }

    this.state = { sessions: kept, progress: nextProgress };
    for (const listener of this.listeners) listener();
  }
}

export const scanStore = new ScanStore();

export function useScanState(): ScanState {
  return useSyncExternalStore(scanStore.subscribe, scanStore.getSnapshot, scanStore.getSnapshot);
}

export function isScanFinished(progress: JobProgress | undefined): boolean {
  return progress?.terminal === true;
}

/** 扫描进度的一行描述：阶段 + 已处理数量。 */
export function scanProgressText(progress: JobProgress | undefined, phaseLabel: (phase: string) => string): string {
  if (progress === undefined) return '排队中';
  const total = progress.total === null ? '' : ` / ${progress.total}`;
  return `${phaseLabel(progress.phase)} · 已处理 ${progress.processed}${total} 个文件`;
}
