import { Channel, invoke } from '@tauri-apps/api/core';
import type {
  AiStatus,
  AppSettings,
  AppSnapshot,
  CommandReceipt,
  DiagnosticsInfo,
  JobProgress,
  JobSummaryPage,
  LibraryQuery,
  ManualSearchPage,
  ManualSearchRequest,
  MatchCandidatePage,
  MatchConfirmRequest,
  MatchImpact,
  MediaCardPage,
  MediaDetail,
  PlaybackCommand,
  PlaybackEvent,
  PlaybackMediaInfo,
  PlaybackReceipt,
  PreviewFrameDto,
  PlayerSnapshot,
  PlayRequest,
  ScanReceipt,
  SearchPage,
  SearchRequest,
  SourceSummary,
  TmdbStatus,
  WindowRectDto,
} from '../bindings';
import { LumaError, toAppError } from './errors';

/**
 * IPC 层：每个命令一个类型安全封装。
 * 入参/返回类型全部来自 bindings.ts；失败统一归一化为 LumaError（按 code 分支）。
 */

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (error) {
    throw new LumaError(toAppError(error));
  }
}

/** 创建 Tauri Channel（泛型只约束消息类型）。 */
export function createChannel<T>(): Channel<T> {
  return new Channel<T>();
}

function compact<T extends Record<string, unknown>>(args: T): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(args)) {
    if (value !== undefined) out[key] = value;
  }
  return out;
}

export const ipc = {
  // ── 应用快照与设置 ─────────────────────────────────────────
  appSnapshot(): Promise<AppSnapshot> {
    return call<AppSnapshot>('app_snapshot', {});
  },

  settingsUpdate(settings: AppSettings): Promise<AppSettings> {
    return call<AppSettings>('settings_update', { settings });
  },

  // ── 媒体库 ────────────────────────────────────────────────
  libraryQuery(query: LibraryQuery): Promise<MediaCardPage> {
    return call<MediaCardPage>('library_query', { query });
  },

  continueWatching(limit?: number): Promise<MediaCardPage> {
    return call<MediaCardPage>('continue_watching', compact({ limit }));
  },

  mediaDetail(itemId: string): Promise<MediaDetail> {
    return call<MediaDetail>('media_detail', { itemId });
  },

  // ── 来源与扫描 ────────────────────────────────────────────
  sourceAdd(requestId: string): Promise<SourceSummary> {
    return call<SourceSummary>('source_add', { requestId });
  },

  sourceRemove(sourceId: string): Promise<void> {
    return call<void>('source_remove', { sourceId });
  },

  scanStart(
    sourceId: string,
    requestId: string,
    channel: Channel<JobProgress>,
  ): Promise<ScanReceipt> {
    return call<ScanReceipt>('scan_start', { sourceId, requestId, channel });
  },

  scanCancel(scanId: string): Promise<void> {
    return call<void>('scan_cancel', { scanId });
  },

  // ── 任务 ──────────────────────────────────────────────────
  jobList(params: { kind?: string; cursor?: string; limit?: number }): Promise<JobSummaryPage> {
    return call<JobSummaryPage>('job_list', compact({ ...params }));
  },

  jobRetry(jobId: string): Promise<void> {
    return call<void>('job_retry', { jobId });
  },

  jobCancel(jobId: string): Promise<void> {
    return call<void>('job_cancel', { jobId });
  },

  // ── 播放 ──────────────────────────────────────────────────
  playbackPlay(request: PlayRequest, channel: Channel<PlaybackEvent>): Promise<PlaybackReceipt> {
    return call<PlaybackReceipt>('playback_play', { request, channel });
  },

  playbackSubscribe(
    sessionId: string,
    channel: Channel<PlaybackEvent>,
  ): Promise<PlayerSnapshot> {
    return call<PlayerSnapshot>('playback_subscribe', { sessionId, channel });
  },

  playbackCommand(sessionId: string, command: PlaybackCommand): Promise<CommandReceipt> {
    return call<CommandReceipt>('playback_command', { sessionId, command });
  },

  /**
   * 停止播放会话。
   * `returnToLibrary` 为 true 时后端广播会要求主窗口切回媒体库；
   * 关闭按钮（×）使用 false，仅退出播放层并保留主窗口当前页面（详情页 / 搜索页 / 列表）。
   */
  playbackStop(sessionId: string, options?: { returnToLibrary?: boolean }): Promise<void> {
    return call<void>('playback_stop', {
      sessionId,
      returnToLibrary: options?.returnToLibrary === true,
    });
  },

  playbackSnapshot(sessionId: string): Promise<PlayerSnapshot> {
    return call<PlayerSnapshot>('playback_snapshot', { sessionId });
  },

  playbackMediaInfo(sessionId: string): Promise<PlaybackMediaInfo> {
    return call<PlaybackMediaInfo>('playback_media_info', { sessionId });
  },

  /** 进度条悬停预览：抓取当前播放视频指定时间点的预览帧（JPEG data URL）。 */
  playbackPreviewFrame(sessionId: string, timeMs: number): Promise<PreviewFrameDto> {
    return call<PreviewFrameDto>('playback_preview_frame', { sessionId, timeMs });
  },

  playbackWindowRect(sessionId: string): Promise<WindowRectDto | null> {
    return call<WindowRectDto | null>('playback_window_rect', { sessionId });
  },

  playbackWindowSetRect(sessionId: string, rect: WindowRectDto): Promise<WindowRectDto> {
    return call<WindowRectDto>('playback_window_set_rect', {
      sessionId,
      x: rect.x,
      y: rect.y,
      width: rect.width,
      height: rect.height,
    });
  },

  // ── 手动匹配 ──────────────────────────────────────────────
  matchCandidates(fileId: string): Promise<MatchCandidatePage> {
    return call<MatchCandidatePage>('match_candidates', { fileId });
  },

  /** 手动搜索匹配：按任意关键词/代号/编号检索全量本地视频资源与在线元数据。 */
  matchSearch(request: ManualSearchRequest): Promise<ManualSearchPage> {
    return call<ManualSearchPage>('match_search', { request });
  },

  matchPreview(request: MatchConfirmRequest): Promise<MatchImpact> {
    return call<MatchImpact>('match_preview', { request });
  },

  matchConfirm(request: MatchConfirmRequest): Promise<void> {
    return call<void>('match_confirm', { request });
  },

  matchClear(fileId: string): Promise<void> {
    return call<void>('match_clear', { fileId });
  },

  // ── TMDB ──────────────────────────────────────────────────
  tmdbSetToken(token: string): Promise<TmdbStatus> {
    return call<TmdbStatus>('tmdb_set_token', { token });
  },

  tmdbClearToken(): Promise<TmdbStatus> {
    return call<TmdbStatus>('tmdb_clear_token', {});
  },

  tmdbTest(): Promise<TmdbStatus> {
    return call<TmdbStatus>('tmdb_test', {});
  },

  /** 为仍未识别的作品重新入队匹配任务，返回新入队的任务数。 */
  rematchUnmatched(): Promise<number> {
    return call<number>('rematch_unmatched', {});
  },

  // ── AI ────────────────────────────────────────────────────
  aiSetEnabled(enabled: boolean): Promise<AiStatus> {
    return call<AiStatus>('ai_set_enabled', { enabled });
  },

  aiEnqueue(itemId: string): Promise<void> {
    return call<void>('ai_enqueue', { itemId });
  },

  aiSearch(request: SearchRequest): Promise<SearchPage> {
    return call<SearchPage>('ai_search', { request });
  },

  aiDelete(itemId: string): Promise<void> {
    return call<void>('ai_delete', { itemId });
  },

  // ── 外链与诊断 ────────────────────────────────────────────
  externalLinkOpen(url: string): Promise<void> {
    return call<void>('external_link_open', { url });
  },

  diagnosticsInfo(): Promise<DiagnosticsInfo> {
    return call<DiagnosticsInfo>('diagnostics_info', {});
  },
} as const;

export type Ipc = typeof ipc;
