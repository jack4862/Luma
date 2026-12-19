import { describe, expect, it } from 'vitest';
import { createElement } from 'react';
import { renderToString } from 'react-dom/server';
import type { AppSettings, AppSnapshot, MediaDetail } from '../src/bindings';
import { App } from '../src/app/App';
import { AppProviders } from '../src/app/providers';
import { createQueryClient } from '../src/app/queryClient';
import { DetailView } from '../src/features/detail/DetailView';
import { LibraryView } from '../src/features/library/LibraryView';
import { SearchView } from '../src/features/search/SearchView';
import { SettingsView } from '../src/features/settings/SettingsView';
import { SourcesView } from '../src/features/sources/SourcesView';
import { TasksView } from '../src/features/tasks/TasksView';
import { queryKeys } from '../src/shared/queryKeys';
import { NoticeProvider } from '../src/shared/ui';

const settings: AppSettings = {
  volume: 100,
  muted: false,
  speed: 1,
  subtitleLanguage: 'zh',
  preferredAudioLanguage: 'zh',
  tmdbLanguage: 'zh-CN',
  tmdbEnabled: true,
  metadataSource: 'auto',
  aiEnabled: false,
  telemetryEnabled: false,
  autoUpdateEnabled: false,
  theme: 'ink',
  videoOutput: 'auto-safe',
  imageCacheMaxBytes: 1_500_000_000,
  imageCacheMaxItems: 1_200,
  offlineGraceHours: 24,
  offlineGraceScans: 3,
  scanIgnoreExtensions: ['part'],
  pictureMode: 'fit',
  zoomPercent: 100,
  subtitleFontSize: 55,
  subtitlePosition: 100,
  overlayAutoHideMs: 2500,
  overlayTimeMode: 'total',
  shortcuts: [
    { action: 'toggle_pause', key: 'Space' },
    { action: 'seek_backward', key: 'ArrowLeft' },
    { action: 'seek_forward', key: 'ArrowRight' },
    { action: 'seek_backward_large', key: 'Shift+ArrowLeft' },
    { action: 'seek_forward_large', key: 'Shift+ArrowRight' },
    { action: 'volume_up', key: 'ArrowUp' },
    { action: 'volume_down', key: 'ArrowDown' },
    { action: 'mute', key: 'KeyM' },
    { action: 'fullscreen', key: 'KeyF' },
    { action: 'subtitles', key: 'KeyC' },
    { action: 'info', key: 'Tab' },
    { action: 'cycle_aspect', key: 'KeyZ' },
    { action: 'zoom_in', key: 'Equal' },
    { action: 'zoom_out', key: 'Minus' },
    { action: 'zoom_reset', key: 'Digit0' },
  ],
  seekSmallSeconds: 10,
  seekLargeSeconds: 30,
  volumeStep: 5,
  resumeMode: 'resume',
  fullscreenEscExits: true,
  clickAction: 'toggle_pause',
  doubleClickAction: 'fullscreen',
  showInfoOnStart: false,
};

const snapshot: AppSnapshot = {
  appVersion: '0.1.0',
  schemaVersion: 1,
  readOnly: false,
  offline: false,
  sources: [
    {
      id: 'src-1',
      label: 'Movies',
      rootPath: 'D:\\Movies',
      onlineState: 'online',
      enabled: true,
      fileCount: 12,
      itemCount: 10,
      lastScanAt: 1_700_000_000_000,
    },
    {
      id: 'src-2',
      label: '外置盘',
      rootPath: 'E:\\Media',
      onlineState: 'offline',
      enabled: true,
      fileCount: 3,
      itemCount: 3,
      lastScanAt: null,
    },
  ],
  jobs: { queued: 1, running: 2, failed: 1, byKind: [{ kind: 'scan.walk', queued: 1, running: 1, failed: 0 }] },
  settings,
  flags: {
    playerSurface: 'b',
    persistentJobs: true,
    tmdbEnabled: true,
    overlayV2: true,
    autoUpdate: false,
    aiEnrichment: true,
    vectorIndex: false,
  },
  tmdb: {
    configured: true,
    provider: 'tmdb',
    providerLabel: 'TMDB',
    tokenConfigured: true,
    publicAvailable: true,
    language: 'zh-CN',
    circuitOpen: true,
    retryAtMs: 1_700_000_600_000,
    lastError: 'rate limited',
    imageBaseUrl: null,
  },
  ai: {
    enabled: false,
    runtimeAvailable: true,
    decision: 'pause',
    reason: 'user_disabled',
    indexedItems: 4,
    chunkCount: 120,
    queuedJobs: 0,
    modelId: 'subtitle-baseline',
  },
  playback: null,
  dataDir: 'C:\\Users\\me\\AppData\\Local\\Luma',
  imageBaseUrl: 'http://luma-image.localhost/',
};

const detail: MediaDetail = {
  card: {
    id: 'item-1',
    kind: 'series',
    title: '示例剧集',
    originalTitle: 'Sample Series',
    year: 2021,
    posterKey: 'poster/w500.jpg',
    backdropKey: null,
    dominantColor: '#223344',
    matchState: 'review',
    progressMs: null,
    durationMs: null,
    completed: false,
    progressRatio: null,
    updatedAt: 1_700_000_000_000,
    lastWatchedAt: null,
    seasonNumber: null,
    episodeNumber: null,
    parentId: null,
    parentTitle: null,
    primaryFileId: 'file-1',
    fileCount: 2,
    missingFiles: 1,
    hasAi: true,
  },
  overview: '简介文本',
  genres: ['剧情', '悬疑'],
  runtimeMin: 52,
  voteAverageX10: 84,
  releaseDate: '2021-03-01',
  matchScore: 0.72,
  matchSource: 'auto',
  metadataRev: 3,
  tmdbId: 1234,
  files: [
    {
      id: 'file-1',
      displayPath: 'Season 1/S01E01.mkv',
      sizeBytes: 1_500_000_000,
      missing: false,
      probeState: 'probed',
      resolution: '1920x1080',
      videoCodec: 'h264',
      audioCodec: 'aac',
      durationMs: 3_120_000,
      isPrimary: true,
    },
    {
      id: 'file-2',
      displayPath: 'Season 1/S01E02.mkv',
      sizeBytes: 1_400_000_000,
      missing: true,
      probeState: 'pending',
      resolution: null,
      videoCodec: null,
      audioCodec: null,
      durationMs: null,
      isPrimary: false,
    },
  ],
  seasons: [1, 2],
  episodes: [
    {
      id: 'ep-1',
      kind: 'episode',
      title: '第一集',
      originalTitle: null,
      year: 2021,
      posterKey: null,
      backdropKey: null,
      dominantColor: null,
      matchState: 'auto',
      progressMs: 120_000,
      durationMs: 3_120_000,
      completed: false,
      progressRatio: 0.04,
      updatedAt: 1_700_000_000_000,
      lastWatchedAt: 1_700_000_000_000,
      seasonNumber: 1,
      episodeNumber: 1,
      parentId: 'item-1',
      parentTitle: '示例剧集',
      primaryFileId: 'file-1',
      fileCount: 1,
      missingFiles: 0,
      hasAi: false,
    },
  ],
  ai: { indexed: true, chunkCount: 42, modelId: 'subtitle-baseline', lastRunAt: 1_700_000_000_000 },
};

function wrap(node: ReturnType<typeof createElement>, seed?: (client: ReturnType<typeof createQueryClient>) => void) {
  const client = createQueryClient();
  client.setQueryData(queryKeys.snapshot, snapshot);
  client.setQueryData(queryKeys.detail('item-1'), detail);
  seed?.(client);
  return renderToString(
    createElement(AppProviders, {
      client,
      children: createElement(NoticeProvider, { children: node }),
    }),
  );
}

describe('渲染冒烟', () => {
  it('主窗口外壳', () => {
    const html = wrap(createElement(App));
    expect(html).toContain('Luma');
    expect(html).toContain('媒体库');
  });

  it('媒体库', () => {
    const html = wrap(
      createElement(LibraryView, {
        active: true,
        snapshot,
        kind: null,
        readOnly: false,
        onOpenDetail: () => {},
        onOpenSources: () => {},
        onOpenTasks: () => {},
      }),
      (client) => {
        client.setQueryData(
          queryKeys.library({
            kind: null,
            matchState: null,
            sourceId: null,
            query: null,
            sort: 'updatedAtDesc',
            limit: 60,
          }),
          { pages: [{ items: [detail.card], nextCursor: 'cursor-1' }], pageParams: [null] },
        );
        client.setQueryData(queryKeys.continueWatching(12), {
          items: [detail.episodes[0]],
          nextCursor: null,
        });
      },
    );
    expect(html).toContain('全部媒体');
    expect(html).toContain('继续观看');
    expect(html).toContain('播放 示例剧集');
    expect(html).toContain('加载更多');
  });

  it('详情与手动匹配抽屉', () => {
    const html = wrap(
      createElement(DetailView, {
        active: true,
        itemId: 'item-1',
        snapshot,
        readOnly: false,
        matchFileId: 'file-1',
        onCloseMatch: () => {},
        onBack: () => {},
        onOpenDetail: () => {},
        onOpenSearch: () => {},
      }),
      (client) => {
        client.setQueryData(queryKeys.matchCandidates('file-1'), {
          parsedTitle: '示例剧集',
          parsedYear: 2021,
          parsedSeason: 1,
          parsedEpisode: 2,
          parserVersion: 3,
          decision: 'review',
          reason: 'hard_conflict:year_gap',
          candidates: [
            {
              tmdbId: 1234,
              kind: 'series',
              title: '示例剧集',
              originalTitle: 'Sample Series',
              year: 2019,
              overview: null,
              posterPath: null,
              score: 0.72,
              breakdown: {
                total: 0.72,
                titleSimilarity: 0.9,
                yearMatch: 0,
                episodeMatch: 1,
                popularityPrior: 0.4,
                originalTitleMatch: 0.8,
                ambiguityPenalty: 0.05,
                hardConflicts: ['year_gap'],
              },
              hardConflicts: ['year_gap'],
              decision: 'review',
            },
          ],
        });
      },
    );
    expect(html).toContain('示例剧集');
    expect(html).toContain('文件版本');
    expect(html).toContain('手动匹配');
    expect(html).toContain('标题相似');
    expect(html).toContain('年份相差超过一年');
  });

  it('详情', () => {
    const html = wrap(
      createElement(DetailView, {
        active: true,
        itemId: 'item-1',
        snapshot,
        readOnly: false,
        matchFileId: null,
        onCloseMatch: () => {},
        onBack: () => {},
        onOpenDetail: () => {},
        onOpenSearch: () => {},
      }),
    );
    expect(html).toContain('示例剧集');
    expect(html).toContain('文件版本');
    expect(html).toContain('关闭详情');
  });

  it('搜索', () => {
    const html = wrap(
      createElement(SearchView, {
        active: true,
        snapshot,
        scopeItemId: null,
        onClearScope: () => {},
        onOpenDetail: () => {},
        onOpenSettings: () => {},
      }),
    );
    expect(html).toContain('索引状态');
  });

  it('任务中心', () => {
    const html = wrap(createElement(TasksView, { active: true, snapshot, readOnly: false }), (client) => {
      client.setQueryData(queryKeys.jobs(null), {
        pages: [
          {
            items: [
              {
                id: 'job-1',
                kind: 'scan.walk',
                state: 'failed',
                attempts: 3,
                maxAttempts: 5,
                availableAt: 1_700_000_600_000,
                lastErrorKind: 'MEDIA_NOT_FOUND',
                lastErrorMessage: '找不到媒体文件',
                createdAt: 1_700_000_000_000,
                updatedAt: 1_700_000_300_000,
              },
              {
                id: 'job-2',
                kind: 'ai.subtitle_index',
                state: 'queued',
                attempts: 1,
                maxAttempts: 5,
                availableAt: 1_700_000_900_000,
                lastErrorKind: null,
                lastErrorMessage: null,
                createdAt: 1_700_000_000_000,
                updatedAt: 1_700_000_100_000,
              },
            ],
            nextCursor: null,
          },
        ],
        pageParams: [null],
      });
    });
    expect(html).toContain('任务中心');
    expect(html).toContain('找不到媒体文件');
    expect(html).toContain('重试');
  });

  it('来源', () => {
    const html = wrap(createElement(SourcesView, { snapshot, readOnly: false }));
    expect(html).toContain('媒体来源');
  });

  it('设置', () => {
    const html = wrap(
      createElement(SettingsView, { active: true, snapshot, readOnly: false, focus: null }),
    );
    expect(html).toContain('AI 与隐私');
    expect(html).toContain('元数据（TMDB / 免费公开源）');
    expect(html).toContain('免费公开源');
    expect(html).toContain('TVmaze');
  });
});
