import { listen } from '@tauri-apps/api/event';
import type { QueryClient } from '@tanstack/react-query';
import type { JobProgress } from '../bindings';
import { freshness } from '../shared/freshness';
import { scanStore } from '../features/tasks/scanStore';

/**
 * 后端事件只当“缓存失效提示”，不把事件当数据库副本：
 * - 投影变更：只置“有新内容”标记并失效详情，不自动重排正在浏览的列表；
 * - 任务变更：失效任务列表与快照；
 * - 设置变更：失效快照。
 * 返回解绑函数；非 Tauri 环境静默跳过。
 */
export function bindBackendEvents(client: QueryClient): () => void {
  let disposed = false;
  const unlisteners: Array<() => void> = [];

  const bind = (event: string, handler: (payload: unknown) => void): void => {
    void listen(event, (e) => {
      if (!disposed) handler(e.payload);
    })
      .then((unlisten) => {
        if (disposed) unlisten();
        else unlisteners.push(unlisten);
      })
      .catch(() => {
        /* 非 Tauri 环境：没有事件源 */
      });
  };

  bind('item_projection_changed', (payload) => {
    // 自动匹配完成（含启动/手动重新匹配）需要立即刷新列表与海报，不等待用户点“有新内容”。
    const refresh =
      typeof payload === 'object' && payload !== null && (payload as { refresh?: boolean }).refresh === true;
    if (refresh) {
      void client.invalidateQueries({ queryKey: ['library'] });
      void client.invalidateQueries({ queryKey: ['continue-watching'] });
      void client.invalidateQueries({ queryKey: ['media-detail'] });
      void client.invalidateQueries({ queryKey: ['ai-search'] });
      return;
    }
    freshness.markFresh();
    void client.invalidateQueries({ queryKey: ['media-detail'] });
    // 继续观看行随播放完成/停止即时更新，无需用户先点“有新内容”。
    void client.invalidateQueries({ queryKey: ['continue-watching'] });
    // 建立/删除索引与匹配变更都会发布该事件：失效搜索结果缓存，避免删除派生数据后仍显示旧片段。
    void client.invalidateQueries({ queryKey: ['ai-search'] });
  });

  bind('jobs_changed', () => {
    void client.invalidateQueries({ queryKey: ['jobs'] });
    void client.invalidateQueries({ queryKey: ['snapshot'] });
  });

  // 扫描任务的细粒度进度（遍历/核对计数）走全局 job_progress 事件。
  void listen<JobProgress>('job_progress', (event) => {
    if (disposed) return;
    const progress = event.payload;
    if (progress && typeof progress.kind === 'string' && progress.kind.startsWith('scan')) {
      scanStore.push(progress);
    }
    void client.invalidateQueries({ queryKey: ['jobs'] });
  })
    .then((unlisten) => {
      if (disposed) unlisten();
      else unlisteners.push(unlisten);
    })
    .catch(() => {
      /* 非 Tauri 环境：没有事件源 */
    });

  bind('settings_changed', () => {
    void client.invalidateQueries({ queryKey: ['snapshot'] });
    // 元数据来源/开关/语言变化会改变候选结果：失效手动匹配候选与搜索结果缓存。
    void client.invalidateQueries({ queryKey: ['match-candidates'] });
    void client.invalidateQueries({ queryKey: ['match-manual-search'] });
    void client.invalidateQueries({ queryKey: ['ai-search'] });
  });

  return () => {
    disposed = true;
    for (const unlisten of unlisteners) unlisten();
    unlisteners.length = 0;
  };
}
