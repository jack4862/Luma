import { afterEach, describe, expect, it } from 'vitest';
import type { JobProgress } from '../src/bindings';
import { isScanFinished, scanStore } from '../src/features/tasks/scanStore';

const created: string[] = [];

function begin(scanId: string, jobId: string): void {
  created.push(scanId);
  scanStore.begin({ scanId, jobId, sourceId: `source-${scanId}` });
}

function progress(jobId: string, terminal = false, processed = 10): JobProgress {
  return {
    jobId,
    kind: 'scan.walk',
    phase: terminal ? 'finished' : 'walking',
    processed,
    total: terminal ? null : 100,
    message: null,
    terminal,
    state: terminal ? 'done' : 'leased',
  };
}

afterEach(() => {
  while (created.length > 0) {
    const scanId = created.pop();
    if (scanId !== undefined) scanStore.remove(scanId);
  }
});

describe('scanStore', () => {
  it('会话登记后写入进度', () => {
    begin('scan-a', 'job-a');
    scanStore.push(progress('job-a'));
    const state = scanStore.getSnapshot();
    expect(state.sessions.map((session) => session.scanId)).toEqual(['scan-a']);
    expect(state.progress['job-a']?.processed).toBe(10);
    expect(isScanFinished(state.progress['job-a'])).toBe(false);
  });

  it('进度先到、会话后登记也能接上', () => {
    scanStore.push(progress('job-b', false, 42));
    begin('scan-b', 'job-b');
    expect(scanStore.getSnapshot().progress['job-b']?.processed).toBe(42);
  });

  it('终止进度标记为已结束', () => {
    begin('scan-c', 'job-c');
    scanStore.push(progress('job-c', true));
    expect(isScanFinished(scanStore.getSnapshot().progress['job-c'])).toBe(true);
  });

  it('移除会话时一并丢弃进度', () => {
    begin('scan-d', 'job-d');
    scanStore.push(progress('job-d'));
    scanStore.remove('scan-d');
    const state = scanStore.getSnapshot();
    expect(state.sessions.some((session) => session.scanId === 'scan-d')).toBe(false);
    expect(state.progress['job-d']).toBeUndefined();
  });

  it('轮询信道的空进度不会覆盖事件流的细粒度进度', () => {
    begin('scan-e', 'job-e');
    scanStore.push({ ...progress('job-e', false, 5), phase: 'reconciling', total: 5, state: 'leased' });
    // 扫描轮询信道的中间帧：phase=running、processed=0、total=null
    scanStore.push({ ...progress('job-e', false, 0), phase: 'running', total: null });
    const mid = scanStore.getSnapshot().progress['job-e'];
    expect(mid?.processed).toBe(5);
    expect(mid?.total).toBe(5);
    expect(mid?.phase).toBe('reconciling');
    // 终态帧不带计数时保留已处理数量
    scanStore.push({ ...progress('job-e', true, 0), total: null });
    const end = scanStore.getSnapshot().progress['job-e'];
    expect(isScanFinished(end)).toBe(true);
    expect(end?.processed).toBe(5);
    expect(end?.total).toBe(5);
    expect(end?.phase).toBe('finished');
  });

  it('已结束的会话最多保留最近五条，进行中的不受影响', () => {
    for (let index = 0; index < 7; index += 1) {
      begin(`scan-finished-${index}`, `job-finished-${index}`);
      scanStore.push(progress(`job-finished-${index}`, true));
    }
    begin('scan-running', 'job-running');
    scanStore.push(progress('job-running'));

    const state = scanStore.getSnapshot();
    const finished = state.sessions.filter((session) => session.scanId.startsWith('scan-finished-'));
    expect(finished).toHaveLength(5);
    expect(finished.map((session) => session.scanId)).not.toContain('scan-finished-0');
    expect(finished.map((session) => session.scanId)).toContain('scan-finished-6');
    expect(state.sessions.some((session) => session.scanId === 'scan-running')).toBe(true);
  });
});
