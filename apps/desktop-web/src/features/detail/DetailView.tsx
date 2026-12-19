import { useCallback, useMemo, useState } from 'react';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { ArrowLeft, Link2, Play, Sparkles, X } from 'lucide-react';
import type { AppSnapshot, FileSummary } from '../../bindings';
import { asLumaError, presentError } from '../../shared/errors';
import { cx } from '../../shared/cx';
import { formatBytes, formatDateTime, formatDuration, formatScore, formatTimecode } from '../../shared/format';
import {
  aiDecisionLabel,
  aiReasonLabel,
  itemKindLabel,
  matchStateView,
  probeStateLabel,
} from '../../shared/labels';
import { ipc } from '../../shared/ipc';
import { queryKeys } from '../../shared/queryKeys';
import { useDelayedFlag } from '../../shared/hooks/useDelayedFlag';
import {
  Badge,
  Banner,
  Button,
  EmptyState,
  IconButton,
  Modal,
  Poster,
  ProgressBar,
  Skeleton,
  SkeletonLines,
  useNotices,
} from '../../shared/ui';
import { usePlay } from '../player/usePlay';
import { cardTitle } from '../library/MediaCard';
import { ManualMatchDrawer } from './ManualMatchDrawer';
import '../../styles/detail.css';

const SKELETON_DELAY_MS = 300;

export interface DetailViewProps {
  active: boolean;
  itemId: string | null;
  snapshot: AppSnapshot;
  readOnly: boolean;
  matchFileId: string | null;
  onCloseMatch: () => void;
  onBack: () => void;
  /** 返回按钮的无障碍名称：按进入详情前的页面动态显示（返回媒体库 / 返回搜索 / 返回上一级）。 */
  backLabel?: string;
  onOpenDetail: (itemId: string) => void;
  onOpenSearch: (itemId: string) => void;
}

export function DetailView({
  active,
  itemId,
  snapshot,
  readOnly,
  matchFileId,
  onCloseMatch,
  onBack,
  backLabel = '返回媒体库',
  onOpenDetail,
  onOpenSearch,
}: DetailViewProps) {
  const queryClient = useQueryClient();
  const { showError, showInfo } = useNotices();
  const { play, pendingFileId } = usePlay();

  const [season, setSeason] = useState<number | null>(null);
  const [matchOpen, setMatchOpen] = useState(false);
  const [matchTargetId, setMatchTargetId] = useState<string | null>(null);
  const [clearOpen, setClearOpen] = useState(false);
  const [deleteAiOpen, setDeleteAiOpen] = useState(false);
  const [pendingAction, setPendingAction] = useState<'enqueue' | 'clear' | 'delete' | null>(null);

  const detailQuery = useQuery({
    queryKey: queryKeys.detail(itemId ?? ''),
    queryFn: () => ipc.mediaDetail(itemId ?? ''),
    enabled: active && itemId !== null,
  });
  const detail = detailQuery.data ?? null;
  const showSkeleton = useDelayedFlag(active && detailQuery.isPending, SKELETON_DELAY_MS);
  const error = detailQuery.isError ? asLumaError(detailQuery.error) : null;

  const files = useMemo(() => detail?.files ?? [], [detail]);
  const playableFile = useMemo(
    () => files.find((file) => file.isPrimary && !file.missing) ?? files.find((file) => !file.missing) ?? null,
    [files],
  );

  // 手动匹配抽屉：外部指定文件优先，否则用主版本。
  const matchFile: FileSummary | null = useMemo(() => {
    if (files.length === 0) return null;
    if (matchFileId !== null) return files.find((file) => file.id === matchFileId) ?? null;
    if (matchTargetId !== null) return files.find((file) => file.id === matchTargetId) ?? null;
    return playableFile ?? files[0] ?? null;
  }, [files, matchFileId, matchTargetId, playableFile]);
  const drawerOpen = matchOpen || matchFileId !== null;

  const closeDrawer = useCallback(() => {
    setMatchOpen(false);
    setMatchTargetId(null);
    onCloseMatch();
  }, [onCloseMatch]);

  const openMatchFor = useCallback((fileId: string | null) => {
    setMatchTargetId(fileId);
    setMatchOpen(true);
  }, []);

  const seasons = detail?.seasons ?? [];
  const activeSeason = season !== null && seasons.includes(season) ? season : (seasons[0] ?? null);
  const episodes = useMemo(
    () => (detail?.episodes ?? []).filter((episode) => activeSeason === null || episode.seasonNumber === activeSeason),
    [detail, activeSeason],
  );

  const enqueueAi = useCallback(async () => {
    if (itemId === null) return;
    setPendingAction('enqueue');
    try {
      await ipc.aiEnqueue(itemId);
      void queryClient.invalidateQueries({ queryKey: ['jobs'] });
      void queryClient.invalidateQueries({ queryKey: ['snapshot'] });
      showInfo('已加入索引队列', '仅在空闲时运行，可在任务中心查看进度。');
    } catch (caught) {
      showError(caught);
    } finally {
      setPendingAction(null);
    }
  }, [itemId, queryClient, showInfo, showError]);

  const deleteAi = useCallback(async () => {
    if (itemId === null) return;
    setPendingAction('delete');
    try {
      await ipc.aiDelete(itemId);
      await queryClient.invalidateQueries({ queryKey: ['media-detail'] });
      void queryClient.invalidateQueries({ queryKey: ['ai-search'] });
      void queryClient.invalidateQueries({ queryKey: ['snapshot'] });
      setDeleteAiOpen(false);
      showInfo('已删除派生数据', '字幕片段与向量已移除，文件与观看进度不受影响。');
    } catch (caught) {
      showError(caught);
    } finally {
      setPendingAction(null);
    }
  }, [itemId, queryClient, showInfo, showError]);

  const clearMatch = useCallback(async () => {
    const file = matchFile ?? playableFile;
    if (file === null) return;
    setPendingAction('clear');
    try {
      await ipc.matchClear(file.id);
      await queryClient.invalidateQueries({ queryKey: ['media-detail'] });
      await queryClient.invalidateQueries({ queryKey: ['match-candidates'] });
      void queryClient.invalidateQueries({ queryKey: ['snapshot'] });
      setClearOpen(false);
      showInfo('已解除匹配', '文件回到未匹配状态。');
    } catch (caught) {
      showError(caught);
    } finally {
      setPendingAction(null);
    }
  }, [matchFile, playableFile, queryClient, showInfo, showError]);

  if (itemId === null) return null;

  if (showSkeleton) {
    return (
      <div className="detail" aria-busy="true">
        <div className="detail__bar">
          <IconButton label={backLabel} onClick={onBack}>
            <ArrowLeft size={20} aria-hidden="true" />
          </IconButton>
          <IconButton label="关闭详情" className="detail__close" onClick={onBack}>
            <X size={20} aria-hidden="true" />
          </IconButton>
        </div>
        <div className="detail__hero">
          <Skeleton className="detail__poster" />
          <div className="detail__info">
            <SkeletonLines count={4} />
          </div>
        </div>
      </div>
    );
  }

  if (detail === null) {
    return (
      <div className="detail">
        <div className="detail__bar">
          <IconButton label={backLabel} onClick={onBack}>
            <ArrowLeft size={20} aria-hidden="true" />
          </IconButton>
          <IconButton label="关闭详情" className="detail__close" onClick={onBack}>
            <X size={20} aria-hidden="true" />
          </IconButton>
        </div>
        {error ? (
          <Banner
            tone="ember"
            title={presentError(error.code).title}
            description={presentError(error.code).hint}
            actions={
              <>
                <Button size="sm" onClick={() => void detailQuery.refetch()}>
                  重试
                </Button>
                <Button size="sm" variant="ghost" onClick={onBack}>
                  {backLabel}
                </Button>
              </>
            }
          />
        ) : (
          <EmptyState title="还没有选中作品" description="从媒体库或搜索结果打开一部作品。" />
        )}
      </div>
    );
  }

  const card = detail.card;
  const match = matchStateView(card.matchState, detail.matchSource);
  const isManual = match.label === '人工匹配';
  const aiAvailable = snapshot.flags.aiEnrichment;
  const canSearch = detail.ai.indexed || (aiAvailable && snapshot.ai.enabled);
  const isSeries = card.kind === 'series';
  const firstPlayableEpisode = isSeries
    ? (detail.episodes.find((episode) => episode.primaryFileId !== null) ?? null)
    : null;
  const topPlayFileId = playableFile?.id ?? firstPlayableEpisode?.primaryFileId ?? null;
  const topPlayLabel =
    playableFile !== null
      ? '播放'
      : firstPlayableEpisode !== null
        ? firstPlayableEpisode.progressMs !== null &&
          firstPlayableEpisode.progressMs > 0 &&
          !firstPlayableEpisode.completed
          ? '继续播放'
          : `播放第 ${firstPlayableEpisode.episodeNumber ?? 1} 集`
        : '播放';
  // 只有真正绑定了 TMDB 的作品才有“解除匹配”的语义；未匹配/待确认占位条目解除会丢失条目。
  const canClearMatch =
    card.matchState === 'auto' || card.matchState === 'manual' || detail.matchSource === 'manual';
  const aiCanIndex = snapshot.ai.enabled && snapshot.ai.decision === 'run';

  return (
    <div className="detail">
      <div className="detail__bar">
        <IconButton label={backLabel} onClick={onBack}>
          <ArrowLeft size={20} aria-hidden="true" />
        </IconButton>
        <span className="detail__crumb">{cardTitle(card)}</span>
        <IconButton label="关闭详情" className="detail__close" onClick={onBack}>
          <X size={20} aria-hidden="true" />
        </IconButton>
      </div>

      <section className="detail__hero">
        <Poster
          className="detail__poster"
          imageBaseUrl={snapshot.imageBaseUrl}
          posterKey={card.posterKey}
          title={card.title}
          dominantColor={card.dominantColor}
        />
        <div className="detail__info">
          <div className="detail__badges">
            <Badge>{itemKindLabel(card.kind)}</Badge>
            <Badge
              tone={match.tone}
              dot={match.label === '自动匹配'}
              icon={isManual ? <Link2 size={12} aria-hidden="true" /> : undefined}
            >
              {match.label}
            </Badge>
            {card.year !== null ? <Badge>{card.year}</Badge> : null}
          </div>

          <h1 className="detail__title">{cardTitle(card)}</h1>
          {card.originalTitle ? <p className="detail__original selectable">{card.originalTitle}</p> : null}

          <dl className="detail__facts">
            {detail.runtimeMin !== null ? (
              <div className="detail__fact">
                <dt>片长</dt>
                <dd>{formatDuration(detail.runtimeMin * 60_000)}</dd>
              </div>
            ) : null}
            {detail.releaseDate ? (
              <div className="detail__fact">
                <dt>上映</dt>
                <dd className="mono">{detail.releaseDate}</dd>
              </div>
            ) : null}
            {detail.voteAverageX10 !== null ? (
              <div className="detail__fact">
                <dt>评分</dt>
                <dd className="mono">{(detail.voteAverageX10 / 10).toFixed(1)}</dd>
              </div>
            ) : null}
            {detail.genres.length > 0 ? (
              <div className="detail__fact">
                <dt>类型</dt>
                <dd>{detail.genres.join(' / ')}</dd>
              </div>
            ) : null}
          </dl>

          <div className="detail__actions">
            <Button
              variant="primary"
              icon={<Play size={16} aria-hidden="true" />}
              disabled={topPlayFileId === null}
              loading={topPlayFileId !== null && pendingFileId === topPlayFileId}
              onClick={() => {
                if (topPlayFileId !== null) void play(topPlayFileId, null);
              }}
            >
              {topPlayLabel}
            </Button>
            {files.length > 0 ? (
              <Button onClick={() => openMatchFor(playableFile?.id ?? null)}>手动匹配</Button>
            ) : null}
            {canSearch ? (
              <Button
                variant="ghost"
                icon={<Sparkles size={16} aria-hidden="true" />}
                onClick={() => onOpenSearch(card.id)}
              >
                在这部作品内搜索
              </Button>
            ) : null}
          </div>

          {detail.overview ? (
            <p className="detail__overview selectable">{detail.overview}</p>
          ) : (
            <p className="detail__muted">暂无简介。</p>
          )}
        </div>
      </section>

      {card.kind === 'series' && (detail.episodes.length > 0 || seasons.length > 0) ? (
        <section className="panel">
          <h2 className="panel__title">季集</h2>
          {seasons.length > 1 ? (
            <div className="seasons">
              {seasons.map((item) => (
                <button
                  key={item}
                  type="button"
                  className={cx('season', item === activeSeason && 'season--active')}
                  aria-pressed={item === activeSeason}
                  onClick={() => setSeason(item)}
                >
                  第 {item} 季
                </button>
              ))}
            </div>
          ) : null}
          <ul className="episodes">
            {episodes.map((episode) => (
              <li key={episode.id} className="episode">
                <Poster
                  className="episode__poster"
                  imageBaseUrl={snapshot.imageBaseUrl}
                  posterKey={episode.posterKey}
                  title={episode.title}
                  dominantColor={episode.dominantColor}
                  ratio="16/9"
                />
                <div className="episode__body">
                  <p className="episode__title">{episode.title}</p>
                  <p className="episode__sub mono">
                    {!episode.title.includes(`第 ${episode.episodeNumber ?? '?'} 集`)
                      ? `第 ${episode.episodeNumber ?? '?'} 集 · `
                      : ''}
                    {episode.completed
                      ? '已看完'
                      : episode.progressMs !== null && episode.progressMs > 0
                        ? `已看到 ${formatTimecode(episode.progressMs)}`
                        : '未观看'}
                  </p>
                  {episode.progressRatio !== null && episode.progressRatio > 0 ? (
                    <ProgressBar ratio={episode.progressRatio} />
                  ) : null}
                </div>
                <div className="episode__actions">
                  <Button
                    size="sm"
                    disabled={episode.primaryFileId === null}
                    loading={episode.primaryFileId !== null && pendingFileId === episode.primaryFileId}
                    onClick={() => {
                      if (episode.primaryFileId !== null) void play(episode.primaryFileId, null);
                    }}
                  >
                    播放
                  </Button>
                  <Button size="sm" variant="ghost" onClick={() => onOpenDetail(episode.id)}>
                    详情
                  </Button>
                </div>
              </li>
            ))}
          </ul>
        </section>
      ) : null}

      <section className="panel">
        <h2 className="panel__title">文件版本</h2>
        {files.length === 0 ? (
          <p className="panel__desc">
            {isSeries && detail.episodes.length > 0
              ? '该剧集的文件归属于下方各单集，请在季集列表中选择单集播放或管理匹配。'
              : '这个作品下还没有可用文件。'}
          </p>
        ) : (
          <ul className="files">
            {files.map((file) => (
              <li key={file.id} className={cx('file', file.missing && 'file--missing')}>
                <div className="file__main">
                  <span className="file__path mono selectable">{file.displayPath}</span>
                  <span className="file__meta">
                    {formatBytes(file.sizeBytes)}
                    {file.resolution ? ` · ${file.resolution}` : ''}
                    {file.videoCodec ? ` · ${file.videoCodec}` : ''}
                    {file.audioCodec ? ` · ${file.audioCodec}` : ''}
                    {file.durationMs !== null ? ` · ${formatDuration(file.durationMs)}` : ''}
                  </span>
                </div>
                <div className="file__badges">
                  {file.isPrimary ? <Badge tone="sea">主版本</Badge> : null}
                  {file.missing ? <Badge tone="ember">缺失</Badge> : null}
                  {file.probeState !== 'probed' ? <Badge>{probeStateLabel(file.probeState)}</Badge> : null}
                </div>
                <div className="file__actions">
                  <Button
                    size="sm"
                    disabled={file.missing}
                    loading={pendingFileId === file.id}
                    onClick={() => void play(file.id, null)}
                  >
                    播放
                  </Button>
                  <Button size="sm" variant="ghost" onClick={() => openMatchFor(file.id)}>
                    手动匹配
                  </Button>
                </div>
              </li>
            ))}
          </ul>
        )}
      </section>

      <section className="panel">
        <h2 className="panel__title">匹配状态</h2>
        <div className="kv">
          <span className="kv__key">当前状态</span>
          <span className="kv__val">
            <Badge
              tone={match.tone}
              dot={match.label === '自动匹配'}
              icon={isManual ? <Link2 size={12} aria-hidden="true" /> : undefined}
            >
              {match.label}
            </Badge>
          </span>
          <span className="kv__key">匹配分数</span>
          <span className="kv__val mono">{detail.matchScore === null ? '—' : formatScore(detail.matchScore)}</span>
          <span className="kv__key">元数据来源</span>
          <span className="kv__val">
            {detail.matchSource === 'manual' ? '人工确认' : detail.matchSource === 'auto' ? '自动匹配' : '—'}
          </span>
        </div>
        <div className="detail__panel-actions">
          <Button size="sm" disabled={files.length === 0} onClick={() => openMatchFor(playableFile?.id ?? null)}>
            手动匹配
          </Button>
          <Button
            size="sm"
            variant="ghost"
            disabled={readOnly || files.length === 0 || !canClearMatch}
            title={!canClearMatch ? '仅已匹配的作品可以解除匹配' : undefined}
            onClick={() => setClearOpen(true)}
          >
            解除匹配
          </Button>
        </div>
        {!canClearMatch && files.length > 0 ? (
          <p className="panel__desc">
            当前为“{match.label}”条目，没有可解除的绑定；可先通过“手动匹配”关联到 TMDB 作品。
            {card.matchState === 'review' || card.matchState === 'unmatched'
              ? ' 自动匹配置信度不足时，可在手动匹配中切换到“手动搜索匹配”，输入关键词、代号或编号进行修正。'
              : ''}
          </p>
        ) : null}
      </section>

      {aiAvailable ? (
        <section className="panel">
          <h2 className="panel__title">AI 索引</h2>
          <div className="kv">
            <span className="kv__key">状态</span>
            <span className="kv__val">{detail.ai.indexed ? '已建立索引' : '未建立索引'}</span>
            <span className="kv__key">片段</span>
            <span className="kv__val mono">{detail.ai.chunkCount}</span>
            <span className="kv__key">最近运行</span>
            <span className="kv__val">{formatDateTime(detail.ai.lastRunAt)}</span>
          </div>
          <p className="panel__desc">
            {!snapshot.ai.enabled
              ? 'AI 已在设置中关闭，建立索引不可用。'
              : snapshot.ai.decision !== 'run'
                ? `AI 当前状态：${aiDecisionLabel(snapshot.ai.decision)}（${aiReasonLabel(snapshot.ai.reason)}），暂停期间不能建立索引。`
                : '仅在空闲时运行，可随时暂停。'}
          </p>
          <div className="detail__panel-actions">
            <Button
              size="sm"
              disabled={readOnly || !aiCanIndex}
              loading={pendingAction === 'enqueue'}
              onClick={() => void enqueueAi()}
            >
              建立索引
            </Button>
            <Button
              size="sm"
              variant="ghost"
              disabled={readOnly || !detail.ai.indexed}
              onClick={() => setDeleteAiOpen(true)}
            >
              删除派生数据
            </Button>
          </div>
        </section>
      ) : null}

      <p className="detail__muted detail__attribution">
        本产品使用 TMDB API，但未获 TMDB 认可或认证。This product uses the TMDB API but is not endorsed or certified by
        TMDB.
      </p>

      <ManualMatchDrawer
        open={drawerOpen && matchFile !== null}
        file={matchFile}
        imageBaseUrl={snapshot.imageBaseUrl}
        readOnly={readOnly}
        metadataAvailable={snapshot.tmdb.configured}
        onClose={closeDrawer}
        onConfirmed={closeDrawer}
      />

      <Modal
        open={clearOpen}
        title="解除匹配？"
        onClose={() => setClearOpen(false)}
        id="detail-clear-match"
        tone="risk"
        footer={
          <>
            <Button variant="ghost" onClick={() => setClearOpen(false)}>
              取消
            </Button>
            <Button variant="primary" loading={pendingAction === 'clear'} onClick={() => void clearMatch()}>
              解除匹配
            </Button>
          </>
        }
      >
        <p>解除后，这个文件会回到未匹配状态，重新显示文件名。</p>
        <p>不会移动文件，不会删除观看进度。</p>
      </Modal>

      <Modal
        open={deleteAiOpen}
        title="删除这部作品的 AI 派生数据？"
        onClose={() => setDeleteAiOpen(false)}
        id="detail-delete-ai"
        tone="risk"
        footer={
          <>
            <Button variant="ghost" onClick={() => setDeleteAiOpen(false)}>
              取消
            </Button>
            <Button variant="primary" loading={pendingAction === 'delete'} onClick={() => void deleteAi()}>
              删除
            </Button>
          </>
        }
      >
        <p>字幕片段与向量会被移除，之后可以重新建立索引。</p>
        <p>文件与观看进度不受影响。</p>
      </Modal>
    </div>
  );
}
