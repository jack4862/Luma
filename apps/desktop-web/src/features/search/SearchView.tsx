import { useCallback, useMemo, useState } from 'react';
import { useInfiniteQuery, useQuery, useQueryClient } from '@tanstack/react-query';
import { Play, Search, Sparkles } from 'lucide-react';
import type { AppSnapshot, ItemKind, SearchResult } from '../../bindings';
import { asLumaError, presentError } from '../../shared/errors';
import { isComposing } from '../../shared/dom';
import { formatTimeRange, formatYear } from '../../shared/format';
import { aiDecisionLabel, aiReasonLabel, degradedView, itemKindLabel, sourceKindLabel } from '../../shared/labels';
import { ipc } from '../../shared/ipc';
import { queryKeys } from '../../shared/queryKeys';
import type { SearchFilters } from '../../shared/queryKeys';
import { useDebouncedValue } from '../../shared/hooks/useDebouncedValue';
import { useDelayedFlag } from '../../shared/hooks/useDelayedFlag';
import {
  Badge,
  Banner,
  Button,
  EmptyState,
  Poster,
  ProgressBar,
  Skeleton,
  SkeletonLines,
  useNotices,
} from '../../shared/ui';
import { usePlay } from '../player/usePlay';
import '../../styles/search.css';

const SEARCH_PAGE_SIZE = 20;
const SKELETON_DELAY_MS = 300;
const CLIP_LEAD_MS = 2000;

const EXAMPLES = ['主角第一次登场', '雨夜', '告别', '我回来了'] as const;

export interface SearchViewProps {
  active: boolean;
  snapshot: AppSnapshot;
  scopeItemId: string | null;
  onClearScope: () => void;
  onOpenDetail: (itemId: string) => void;
  onOpenSettings: () => void;
}

interface ResultCardProps {
  result: SearchResult;
  imageBaseUrl: string;
  maxScore: number;
  pending: boolean;
  onPlay: (result: SearchResult) => void;
  onOpenDetail: (itemId: string) => void;
}

function ResultCard({ result, imageBaseUrl, maxScore, pending, onPlay, onOpenDetail }: ResultCardProps) {
  const ratio = maxScore > 0 ? result.score / maxScore : 0;
  const timecode =
    result.startMs === 0 && result.endMs === 0 ? '全片' : formatTimeRange(result.startMs, result.endMs);

  return (
    <article className="sresult">
      <Poster
        className="sresult__poster"
        imageBaseUrl={imageBaseUrl}
        posterKey={result.posterKey}
        title={result.itemTitle}
        dominantColor={result.dominantColor}
      />
      <div className="sresult__body">
        <header className="sresult__head">
          <h3 className="sresult__title">{result.itemTitle}</h3>
          <span className="sresult__meta">
            {formatYear(result.year)} · {itemKindLabel(result.itemKind)}
          </span>
          <Badge>{sourceKindLabel(result.sourceKind)}</Badge>
          <span className="sresult__time mono">{timecode}</span>
        </header>

        <p className="sresult__text selectable">{result.text}</p>

        <div className="sresult__rank">
          <span className="sresult__rank-label">排序信号</span>
          <ProgressBar className="sresult__rank-bar" ratio={ratio} />
          <span className="sresult__rank-detail mono">
            {result.lexRank === null ? '词法未命中' : `词法第 ${result.lexRank}`}
            {' · '}
            {result.semRank === null ? '语义未命中' : `语义第 ${result.semRank}`}
          </span>
        </div>

        <div className="sresult__actions">
          <Button
            size="sm"
            variant="primary"
            icon={<Play size={14} aria-hidden="true" />}
            disabled={result.fileId === null}
            loading={pending}
            onClick={() => onPlay(result)}
          >
            播放片段
          </Button>
          <Button size="sm" variant="ghost" onClick={() => onOpenDetail(result.itemId)}>
            打开作品
          </Button>
        </div>
      </div>
    </article>
  );
}

export function SearchView({
  active,
  snapshot,
  scopeItemId,
  onClearScope,
  onOpenDetail,
  onOpenSettings,
}: SearchViewProps) {
  const queryClient = useQueryClient();
  const { showError, showInfo } = useNotices();
  const { play, pendingFileId } = usePlay();

  const [text, setText] = useState('');
  const [forced, setForced] = useState<string | null>(null);
  const [kind, setKind] = useState<ItemKind | null>(null);
  const [yearText, setYearText] = useState('');
  const [sourceId, setSourceId] = useState<string | null>(null);
  const [toggling, setToggling] = useState(false);

  const debounced = useDebouncedValue(text.trim(), 350);
  const query = forced ?? debounced;
  const parsedYear = Number.parseInt(yearText.trim(), 10);
  const year = Number.isFinite(parsedYear) ? parsedYear : null;

  const filters = useMemo<SearchFilters>(
    () => ({
      query,
      kind,
      year,
      itemId: scopeItemId,
      sourceId,
      limit: SEARCH_PAGE_SIZE,
    }),
    [query, kind, year, scopeItemId, sourceId],
  );

  const search = useInfiniteQuery({
    queryKey: queryKeys.search(filters),
    initialPageParam: null as string | null,
    queryFn: ({ pageParam }) => ipc.aiSearch({ ...filters, cursor: pageParam }),
    getNextPageParam: (lastPage) => lastPage.nextCursor,
    enabled: active && query.length > 0,
  });

  const pages = search.data?.pages;
  const results = useMemo(() => (pages ?? []).flatMap((page) => page.items), [pages]);
  const lastPage = pages && pages.length > 0 ? pages[pages.length - 1] : null;
  const maxScore = useMemo(() => results.reduce((max, item) => Math.max(max, item.score), 0), [results]);
  const degraded = lastPage ? degradedView(lastPage.degraded) : null;
  const showSkeleton = useDelayedFlag(active && query.length > 0 && search.isPending, SKELETON_DELAY_MS);
  const error = search.isError ? asLumaError(search.error) : null;

  const scopeQuery = useQuery({
    queryKey: queryKeys.detail(scopeItemId ?? ''),
    queryFn: () => ipc.mediaDetail(scopeItemId ?? ''),
    enabled: active && scopeItemId !== null,
  });
  const scopeTitle = scopeQuery.data?.card.title ?? '所选作品';

  const hasFilters = kind !== null || year !== null || sourceId !== null || scopeItemId !== null;

  const clearFilters = useCallback(() => {
    setKind(null);
    setYearText('');
    setSourceId(null);
    onClearScope();
  }, [onClearScope]);

  const handlePlay = useCallback(
    (result: SearchResult) => {
      if (result.fileId === null) return;
      void play(result.fileId, Math.max(0, result.startMs - CLIP_LEAD_MS));
    },
    [play],
  );

  const toggleAi = useCallback(async () => {
    setToggling(true);
    try {
      const status = await ipc.aiSetEnabled(!snapshot.ai.enabled);
      await queryClient.invalidateQueries({ queryKey: ['snapshot'] });
      if (status.enabled) {
        showInfo(
          '已启用 AI',
          `当前状态：${aiDecisionLabel(status.decision)}（${aiReasonLabel(status.reason)}）`,
        );
      } else {
        showInfo('已暂停 AI', '现有索引仍可搜索，但不会为新内容建立索引。');
      }
    } catch (caught) {
      showError(caught);
    } finally {
      setToggling(false);
    }
  }, [queryClient, showError, showInfo, snapshot.ai.enabled]);

  const semanticAvailable = snapshot.flags.vectorIndex && snapshot.ai.runtimeAvailable;

  if (!snapshot.flags.aiEnrichment) {
    return (
      <div className="search">
        <h1 className="search__title">AI 搜索</h1>
        <EmptyState
          icon={<Sparkles size={24} aria-hidden="true" />}
          title="AI 搜索未启用"
          description="此版本没有启用 AI 搜索。媒体库、播放与任务不受影响。"
          primaryAction={
            <Button variant="primary" onClick={onOpenSettings}>
              查看原因
            </Button>
          }
        />
      </div>
    );
  }

  return (
    <div className="search">
      <header className="search__head">
        <h1 className="search__title">AI 搜索</h1>
        <p className="search__sub">
          {semanticAvailable
            ? '支持字幕关键词与语义混合检索，可跳回原片时间点。'
            : '当前为字幕关键词（词法）检索，语义检索在本版本未启用；可跳回原片时间点。'}
        </p>
      </header>

      <div className="search__box">
        <label className="field search__field">
          <span className="field__label">搜索台词、画面或片名</span>
          <input
            className="input search__input"
            type="search"
            value={text}
            placeholder="输入台词、场景或片名"
            onChange={(event) => {
              setText(event.target.value);
              setForced(null);
            }}
            onKeyDown={(event) => {
              if (event.key === 'Enter' && !isComposing(event)) setForced(text.trim());
            }}
          />
        </label>
        <div className="search__chips">
          {EXAMPLES.map((example) => (
            <button
              key={example}
              type="button"
              className="chip"
              onClick={() => {
                setText(example);
                setForced(example);
              }}
            >
              {example}
            </button>
          ))}
        </div>
      </div>

      <div className="search__filters">
        <label className="field">
          <span className="field__label">类型</span>
          <select
            className="select"
            value={kind ?? ''}
            onChange={(event) => setKind(event.target.value === '' ? null : (event.target.value as ItemKind))}
          >
            <option value="">全部</option>
            <option value="movie">电影</option>
            <option value="series">剧集</option>
            <option value="episode">单集</option>
          </select>
        </label>
        <label className="field search__year">
          <span className="field__label">年份</span>
          <input
            className="input"
            type="text"
            inputMode="numeric"
            value={yearText}
            placeholder="如 2021"
            onChange={(event) => setYearText(event.target.value)}
          />
        </label>
        <label className="field">
          <span className="field__label">来源</span>
          <select
            className="select"
            value={sourceId ?? ''}
            onChange={(event) => setSourceId(event.target.value === '' ? null : event.target.value)}
          >
            <option value="">全部来源</option>
            {snapshot.sources.map((source) => (
              <option key={source.id} value={source.id}>
                {source.label}
              </option>
            ))}
          </select>
        </label>
        {scopeItemId !== null ? (
          <button type="button" className="chip chip--scope" onClick={onClearScope}>
            仅搜索：{scopeTitle} ×
          </button>
        ) : null}
        {hasFilters ? (
          <Button variant="ghost" size="sm" onClick={clearFilters}>
            清除过滤
          </Button>
        ) : null}
      </div>

      {query.length === 0 ? (
        <section className="panel search__index">
          <h2 className="panel__title">索引状态</h2>
          <div className="kv">
            <span className="kv__key">AI</span>
            <span className="kv__val">
              {snapshot.ai.enabled ? '已启用' : '未启用'} · {aiDecisionLabel(snapshot.ai.decision)}（
              {aiReasonLabel(snapshot.ai.reason)}）
            </span>
            <span className="kv__key">已索引</span>
            <span className="kv__val mono">
              {snapshot.ai.indexedItems} 部作品 · {snapshot.ai.chunkCount} 个片段
            </span>
          </div>
          <p className="panel__desc">
            {snapshot.ai.enabled
              ? '仅在空闲时运行，可随时暂停。'
              : 'AI 索引已暂停：当前只能搜索已有索引，无法为新内容建立索引；可在设置或下方启用 AI。'}
            {semanticAvailable ? '' : ' 当前只提供字幕关键词（词法）匹配，语义检索未启用。'}
          </p>
          <div className="search__index-actions">
            <Button size="sm" loading={toggling} onClick={() => void toggleAi()}>
              {snapshot.ai.enabled ? '暂停 AI' : '启用 AI'}
            </Button>
          </div>
        </section>
      ) : null}

      {degraded ? (
        <Banner tone="brass" title={degraded.label} description={degraded.detail} />
      ) : null}

      {error ? (
        <Banner
          tone="ember"
          title={presentError(error.code).title}
          description={presentError(error.code).hint}
          actions={
            <Button size="sm" onClick={() => void search.refetch()}>
              重试
            </Button>
          }
        />
      ) : null}

      {query.length > 0 && results.length > 0 ? (
        <p className="search__summary">
          已加载 {results.length} 条{lastPage ? ` · 用时 ${lastPage.tookMs} ms` : ''}
        </p>
      ) : null}

      {showSkeleton ? (
        <div className="search__results" aria-busy="true">
          {Array.from({ length: 4 }, (_, index) => (
            <div key={index} className="sresult sresult--skeleton">
              <Skeleton className="sresult__poster" />
              <div className="sresult__body">
                <SkeletonLines count={3} />
              </div>
            </div>
          ))}
        </div>
      ) : query.length > 0 && results.length === 0 && !error && !search.isPending ? (
        <EmptyState
          icon={<Search size={24} aria-hidden="true" />}
          title="没有找到"
          description={
            !snapshot.ai.enabled
              ? '当前只搜索已有索引；AI 索引已暂停，如需为新内容建立索引请先启用 AI。'
              : semanticAvailable
                ? '试试更短的词，或放宽过滤条件。不会展示“猜你喜欢”的结果。'
                : '试试更短的词，或放宽过滤条件。当前仅支持字幕关键词匹配。'
          }
          primaryAction={
            hasFilters ? (
              <Button variant="primary" onClick={clearFilters}>
                清除过滤
              </Button>
            ) : !snapshot.ai.enabled ? (
              <Button variant="primary" onClick={onOpenSettings}>
                前往设置启用 AI
              </Button>
            ) : undefined
          }
          secondaryAction={
            <div className="search__suggestions">
              {year !== null ? (
                <Button size="sm" variant="ghost" onClick={() => setYearText('')}>
                  移除年份
                </Button>
              ) : null}
              {kind !== null ? (
                <Button size="sm" variant="ghost" onClick={() => setKind(null)}>
                  移除类型
                </Button>
              ) : null}
              {sourceId !== null ? (
                <Button size="sm" variant="ghost" onClick={() => setSourceId(null)}>
                  移除来源
                </Button>
              ) : null}
              {scopeItemId !== null ? (
                <Button size="sm" variant="ghost" onClick={onClearScope}>
                  取消作品范围
                </Button>
              ) : null}
            </div>
          }
        />
      ) : (
        <div className="search__results">
          {results.map((result) => (
            <ResultCard
              key={result.chunkId}
              result={result}
              imageBaseUrl={snapshot.imageBaseUrl}
              maxScore={maxScore}
              pending={result.fileId !== null && pendingFileId === result.fileId}
              onPlay={handlePlay}
              onOpenDetail={onOpenDetail}
            />
          ))}
        </div>
      )}

      {search.hasNextPage ? (
        <div className="search__more">
          <Button variant="secondary" loading={search.isFetchingNextPage} onClick={() => void search.fetchNextPage()}>
            加载更多
          </Button>
        </div>
      ) : null}
    </div>
  );
}
