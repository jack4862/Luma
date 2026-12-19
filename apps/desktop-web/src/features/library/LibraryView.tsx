import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { FolderPlus, HardDrive, RefreshCw, ScanLine, Search } from 'lucide-react';
import type { AppSnapshot, ItemKind, MatchState, MediaCard as MediaCardItem, SortKey } from '../../bindings';
import { asLumaError, presentError } from '../../shared/errors';
import { freshness, useHasFreshItems } from '../../shared/freshness';
import { scanPhaseLabel } from '../../shared/labels';
import { useDebouncedValue } from '../../shared/hooks/useDebouncedValue';
import { useDelayedFlag } from '../../shared/hooks/useDelayedFlag';
import type { LibraryFilters } from '../../shared/queryKeys';
import { Banner, Button, EmptyState, Skeleton } from '../../shared/ui';
import { usePlay } from '../player/usePlay';
import { isScanFinished, scanProgressText, useScanState } from '../tasks/scanStore';
import { useScanActions } from '../tasks/useScan';
import { MediaCard } from './MediaCard';
import { flattenPages, LIBRARY_PAGE_SIZE, useContinueWatching, useLibraryQuery } from './useLibrary';
import '../../styles/library.css';

const SKELETON_DELAY_MS = 300;
const SKELETON_CARDS = 12;

export interface LibraryViewProps {
  active: boolean;
  snapshot: AppSnapshot;
  kind: ItemKind | null;
  readOnly: boolean;
  onOpenDetail: (itemId: string, matchFileId?: string | null) => void;
  onOpenSources: () => void;
  onOpenTasks: () => void;
}

function greeting(): string {
  const hour = new Date().getHours();
  if (hour < 6) return '夜深了';
  if (hour < 12) return '早上好';
  if (hour < 14) return '中午好';
  if (hour < 18) return '下午好';
  return '晚上好';
}

export function LibraryView({
  active,
  snapshot,
  kind,
  readOnly,
  onOpenDetail,
  onOpenSources,
  onOpenTasks,
}: LibraryViewProps) {
  const queryClient = useQueryClient();
  const { play, pendingFileId } = usePlay();
  const hasFresh = useHasFreshItems();
  const { sessions, progress } = useScanState();
  const { startScan, cancelScan } = useScanActions();

  const [matchState, setMatchState] = useState<MatchState | null>(null);
  const [sourceId, setSourceId] = useState<string | null>(null);
  const [sort, setSort] = useState<SortKey>('updatedAtDesc');
  const [text, setText] = useState('');
  const [scanAllPending, setScanAllPending] = useState(false);
  const query = useDebouncedValue(text.trim(), 300);

  const sources = snapshot.sources;
  const enabledSources = useMemo(() => sources.filter((source) => source.enabled), [sources]);
  const offlineSources = useMemo(
    () => sources.filter((source) => source.onlineState === 'offline'),
    [sources],
  );

  const filters = useMemo<LibraryFilters>(
    () => ({
      kind,
      matchState,
      sourceId,
      query: query === '' ? null : query,
      sort,
      limit: LIBRARY_PAGE_SIZE,
    }),
    [kind, matchState, sourceId, query, sort],
  );
  const hasFilters = kind !== null || matchState !== null || sourceId !== null || query !== '';

  const library = useLibraryQuery(filters, active);
  const items = useMemo(() => flattenPages(library.data?.pages), [library.data]);
  const showContinue = kind === null && !hasFilters;
  const continueWatching = useContinueWatching(active && showContinue);
  const continueItems = continueWatching.data?.items ?? [];

  const activeScans = useMemo(
    () => sessions.filter((session) => !isScanFinished(progress[session.jobId])),
    [sessions, progress],
  );
  const showSkeleton = useDelayedFlag(active && library.isPending, SKELETON_DELAY_MS);

  const clearFilters = useCallback(() => {
    setMatchState(null);
    setSourceId(null);
    setText('');
  }, []);

  const applyFresh = useCallback(() => {
    freshness.consume();
    void queryClient.invalidateQueries({ queryKey: ['library'] });
    void queryClient.invalidateQueries({ queryKey: ['continue-watching'] });
  }, [queryClient]);

  const scanAll = useCallback(async () => {
    setScanAllPending(true);
    try {
      for (const source of enabledSources) {
        await startScan(source.id);
      }
    } finally {
      setScanAllPending(false);
    }
  }, [enabledSources, startScan]);

  const handlePlay = useCallback(
    (card: MediaCardItem) => {
      if (card.primaryFileId === null) {
        onOpenDetail(card.id);
        return;
      }
      void play(card.primaryFileId, null);
    },
    [onOpenDetail, play],
  );

  const handleOpenDetail = useCallback((card: MediaCardItem) => onOpenDetail(card.id), [onOpenDetail]);
  const handleOpenMatch = useCallback(
    (card: MediaCardItem) => onOpenDetail(card.id, card.primaryFileId),
    [onOpenDetail],
  );

  // 滚到底部自动追加下一页；按钮保留给键盘用户。
  const sentinelRef = useRef<HTMLDivElement>(null);
  const { hasNextPage, isFetchingNextPage, fetchNextPage } = library;
  useEffect(() => {
    const node = sentinelRef.current;
    if (node === null || !hasNextPage || isFetchingNextPage) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) void fetchNextPage();
      },
      { rootMargin: '320px' },
    );
    observer.observe(node);
    return () => observer.disconnect();
  }, [hasNextPage, isFetchingNextPage, fetchNextPage]);

  const error = library.isError ? asLumaError(library.error) : null;
  const sectionTitle = kind === 'movie' ? '电影' : kind === 'series' ? '剧集' : '全部媒体';

  const renderEmpty = () => {
    if (sources.length === 0) {
      return (
        <EmptyState
          icon={<FolderPlus size={24} aria-hidden="true" />}
          title="还没有添加来源"
          description="添加一个媒体目录后，Luma 会扫描其中的电影与剧集。"
          primaryAction={
            <Button variant="primary" onClick={onOpenSources}>
              添加来源
            </Button>
          }
        />
      );
    }
    if (activeScans.length > 0) {
      return (
        <EmptyState
          icon={<ScanLine size={24} aria-hidden="true" />}
          title="正在扫描"
          description="扫描完成后，这里会出现你的电影与剧集。"
          primaryAction={
            <Button variant="primary" onClick={onOpenTasks}>
              查看任务
            </Button>
          }
        />
      );
    }
    if (offlineSources.length === sources.length) {
      return (
        <EmptyState
          icon={<HardDrive size={24} aria-hidden="true" />}
          title="来源离线"
          description="外置盘或网络目录暂时不可用。历史条目与观看进度都保留着。"
          primaryAction={
            <Button variant="primary" onClick={onOpenSources}>
              查看来源
            </Button>
          }
        />
      );
    }
    if (hasFilters) {
      return (
        <EmptyState
          icon={<Search size={24} aria-hidden="true" />}
          title="没有符合筛选的内容"
          description="试试清除筛选，或换一个关键词。"
          primaryAction={
            <Button variant="primary" onClick={clearFilters}>
              清除筛选
            </Button>
          }
        />
      );
    }
    return (
      <EmptyState
        icon={<ScanLine size={24} aria-hidden="true" />}
        title="媒体库还是空的"
        description="来源已经添加，但还没有扫描出内容。"
        primaryAction={
          <Button variant="primary" loading={scanAllPending} disabled={readOnly} onClick={() => void scanAll()}>
            开始扫描
          </Button>
        }
      />
    );
  };

  return (
    <div className="lib">
      <header className="lib__head">
        <div className="lib__head-text">
          <h1 className="lib__greeting">{greeting()}</h1>
          <p className="lib__sub">
            {sources.length === 0
              ? '添加第一个来源，开始建立你的媒体库。'
              : `${sources.length} 个来源${items.length > 0 ? ` · 已加载 ${items.length} 项` : ''}`}
          </p>
        </div>
        <div className="lib__scan">
          {sources.length === 0 ? (
            <Button variant="primary" icon={<FolderPlus size={16} aria-hidden="true" />} onClick={onOpenSources}>
              添加来源
            </Button>
          ) : (
            <Button
              variant="primary"
              icon={<ScanLine size={16} aria-hidden="true" />}
              loading={scanAllPending}
              disabled={readOnly || enabledSources.length === 0}
              onClick={() => void scanAll()}
            >
              扫描媒体库
            </Button>
          )}
        </div>
      </header>

      {hasFresh ? (
        <Banner
          tone="sea"
          icon={<RefreshCw size={16} aria-hidden="true" />}
          title="有新内容"
          description="媒体库有更新。点击更新后才会重新排列列表。"
          actions={
            <Button size="sm" variant="primary" onClick={applyFresh}>
              点击更新
            </Button>
          }
        />
      ) : null}

      {activeScans.length > 0 ? (
        <div className="lib__scans">
          {activeScans.map((session) => {
            const source = sources.find((item) => item.id === session.sourceId);
            const scanProgress = progress[session.jobId];
            return (
              <Banner
                key={session.scanId}
                tone="sea"
                icon={<ScanLine size={16} aria-hidden="true" />}
                title={`正在扫描「${source?.label ?? '来源'}」`}
                description={scanProgressText(scanProgress, scanPhaseLabel)}
                actions={
                  <Button
                    size="sm"
                    variant="ghost"
                    disabled={readOnly}
                    onClick={() => void cancelScan(session.scanId)}
                  >
                    取消
                  </Button>
                }
              />
            );
          })}
        </div>
      ) : null}

      {showContinue && (continueItems.length > 0 || (continueWatching.isPending && showSkeleton)) ? (
        <section className="lib__section" aria-label="继续观看">
          <div className="section__head">
            <h2 className="section__title">继续观看</h2>
          </div>
          <div className="crow">
            {continueItems.length > 0
              ? continueItems.map((card) => (
                  <MediaCard
                    key={card.id}
                    card={card}
                    imageBaseUrl={snapshot.imageBaseUrl}
                    ratio="16/9"
                    playable={card.primaryFileId !== null}
                    pending={pendingFileId !== null && pendingFileId === card.primaryFileId}
                    onPlay={handlePlay}
                    onOpenDetail={handleOpenDetail}
                  />
                ))
              : Array.from({ length: 4 }, (_, index) => (
                  <div key={index} className="mcard mcard--skeleton">
                    <Skeleton className="mcard__cover mcard__cover--landscape" />
                    <Skeleton className="mcard__line" />
                  </div>
                ))}
          </div>
        </section>
      ) : null}

      <section className="lib__section" aria-label={sectionTitle}>
        <div className="section__head">
          <h2 className="section__title">{sectionTitle}</h2>
          {items.length > 0 ? <span className="section__count">{items.length} 项</span> : null}
        </div>

        <div className="lib__filters">
          <label className="field lib__search">
            <span className="field__label">搜索片名</span>
            <input
              className="input"
              type="search"
              value={text}
              placeholder="片名或原名"
              onChange={(event) => setText(event.target.value)}
            />
          </label>
          <label className="field">
            <span className="field__label">排序</span>
            <select
              className="select"
              value={sort}
              onChange={(event) => setSort(event.target.value as SortKey)}
            >
              <option value="updatedAtDesc">最近更新</option>
              <option value="lastWatchedDesc">最近观看</option>
              <option value="titleAsc">片名</option>
              <option value="yearDesc">年份</option>
            </select>
          </label>
          <label className="field">
            <span className="field__label">匹配状态</span>
            <select
              className="select"
              value={matchState ?? ''}
              onChange={(event) =>
                setMatchState(event.target.value === '' ? null : (event.target.value as MatchState))
              }
            >
              <option value="">全部</option>
              <option value="unmatched">未匹配</option>
              <option value="review">待确认</option>
              <option value="auto">自动匹配</option>
            </select>
          </label>
          <label className="field">
            <span className="field__label">来源</span>
            <select
              className="select"
              value={sourceId ?? ''}
              onChange={(event) => setSourceId(event.target.value === '' ? null : event.target.value)}
            >
              <option value="">全部来源</option>
              {sources.map((source) => (
                <option key={source.id} value={source.id}>
                  {source.label}
                </option>
              ))}
            </select>
          </label>
          {hasFilters ? (
            <Button variant="ghost" size="sm" onClick={clearFilters}>
              清除筛选
            </Button>
          ) : null}
        </div>

        {error ? (
          <Banner
            tone="ember"
            title={presentError(error.code).title}
            description={presentError(error.code).hint}
            actions={
              <Button size="sm" onClick={() => void library.refetch()}>
                重试
              </Button>
            }
          />
        ) : null}

        {showSkeleton ? (
          <div className="mgrid" aria-hidden="true">
            {Array.from({ length: SKELETON_CARDS }, (_, index) => (
              <div key={index} className="mcard mcard--skeleton">
                <Skeleton className="mcard__cover" />
                <Skeleton className="mcard__line" />
                <Skeleton className="mcard__line mcard__line--short" />
              </div>
            ))}
          </div>
        ) : items.length === 0 && !error ? (
          renderEmpty()
        ) : (
          <div className="mgrid">
            {items.map((card) => (
              <MediaCard
                key={card.id}
                card={card}
                imageBaseUrl={snapshot.imageBaseUrl}
                playable={card.primaryFileId !== null}
                pending={pendingFileId !== null && pendingFileId === card.primaryFileId}
                onPlay={handlePlay}
                onOpenDetail={handleOpenDetail}
                onOpenMatch={handleOpenMatch}
              />
            ))}
          </div>
        )}

        {hasNextPage ? (
          <div className="lib__more" ref={sentinelRef}>
            <Button variant="secondary" loading={isFetchingNextPage} onClick={() => void fetchNextPage()}>
              加载更多
            </Button>
          </div>
        ) : null}
      </section>
    </div>
  );
}
