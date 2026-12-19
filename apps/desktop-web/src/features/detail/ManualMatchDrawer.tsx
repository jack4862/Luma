import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import type {
  FileSummary,
  ManualMetadataResult,
  ManualVideoResource,
  MatchCandidateDto,
  MatchConfirmRequest,
  MatchImpact,
} from '../../bindings';
import { asLumaError, presentError } from '../../shared/errors';
import { formatScore } from '../../shared/format';
import { cx } from '../../shared/cx';
import { hardConflictLabel, matchReasonLabel, matchStateView } from '../../shared/labels';
import { queryKeys } from '../../shared/queryKeys';
import { ipc } from '../../shared/ipc';
import { Badge, Banner, Button, Drawer, Poster, SkeletonLines, useNotices } from '../../shared/ui';
import '../../styles/detail.css';

export interface ManualMatchDrawerProps {
  open: boolean;
  file: FileSummary | null;
  imageBaseUrl: string;
  readOnly: boolean;
  metadataAvailable: boolean;
  onClose: () => void;
  onConfirmed: () => void;
}

type MatchMode = 'auto' | 'manual';

/** 预览/确认只需要这些字段；自动候选、手动搜索候选与本地视频复用的元数据都统一成该形状。 */
type PickCandidate = Pick<
  MatchCandidateDto,
  'tmdbId' | 'kind' | 'title' | 'originalTitle' | 'year'
>;

function toRequest(fileId: string, candidate: PickCandidate): MatchConfirmRequest {
  return {
    fileId,
    tmdbId: candidate.tmdbId,
    kind: candidate.kind,
    title: candidate.title,
    originalTitle: candidate.originalTitle,
    year: candidate.year,
  };
}

function metadataCandidate(item: ManualMetadataResult): PickCandidate {
  return {
    tmdbId: item.tmdbId,
    kind: item.kind,
    title: item.title,
    originalTitle: item.originalTitle,
    year: item.year,
  };
}

function resourceCandidate(video: ManualVideoResource): PickCandidate | null {
  if (video.tmdbId === null || video.kind === null || !video.metadataTitle) return null;
  return {
    tmdbId: video.tmdbId,
    kind: video.kind,
    title: video.metadataTitle,
    originalTitle: video.metadataOriginalTitle,
    year: video.metadataYear,
  };
}

function Factor({ label, value }: { label: string; value: string }) {
  return (
    <div className="cand__factor">
      <dt>{label}</dt>
      <dd className="mono">{value}</dd>
    </div>
  );
}

/** 手动匹配：自动匹配（默认）与手动搜索匹配两种模式可自由切换；确认前必须先预览影响范围。 */
export function ManualMatchDrawer({
  open,
  file,
  imageBaseUrl,
  readOnly,
  metadataAvailable,
  onClose,
  onConfirmed,
}: ManualMatchDrawerProps) {
  const queryClient = useQueryClient();
  const { showError, showInfo } = useNotices();
  const fileId = file?.id ?? null;

  const [mode, setMode] = useState<MatchMode>('auto');
  const [queryText, setQueryText] = useState('');
  const [submittedQuery, setSubmittedQuery] = useState('');
  const inputRef = useRef<HTMLInputElement>(null);
  const [selected, setSelected] = useState<PickCandidate | null>(null);
  const [impact, setImpact] = useState<MatchImpact | null>(null);
  const [previewPending, setPreviewPending] = useState(false);
  const [confirmPending, setConfirmPending] = useState(false);

  const candidatesQuery = useQuery({
    queryKey: queryKeys.matchCandidates(fileId ?? ''),
    queryFn: () => ipc.matchCandidates(fileId ?? ''),
    enabled: open && fileId !== null,
    // 候选依赖当前数据源与网络状态：每次打开都重新确认（后端适配器有 10 分钟缓存兜底）。
    staleTime: 0,
  });

  const manualQuery = useQuery({
    queryKey: queryKeys.manualMatchSearch(fileId ?? '', submittedQuery),
    queryFn: () => ipc.matchSearch({ fileId: fileId ?? '', query: submittedQuery }),
    enabled: open && fileId !== null && mode === 'manual' && submittedQuery.trim().length > 0,
    staleTime: 30_000,
  });

  useEffect(() => {
    setSelected(null);
    setImpact(null);
  }, [fileId, open]);

  useEffect(() => {
    if (!open) return;
    setMode('auto');
    setQueryText('');
    setSubmittedQuery('');
    setSelected(null);
    setImpact(null);
  }, [fileId, open]);

  const switchMode = useCallback(
    (next: MatchMode) => {
      if (next === mode) return;
      setMode(next);
      setSelected(null);
      setImpact(null);
      if (next === 'manual') {
        window.setTimeout(() => inputRef.current?.focus(), 0);
      }
    },
    [mode],
  );

  const enterManualSearch = useCallback(() => {
    setMode('manual');
    setSelected(null);
    setImpact(null);
    window.setTimeout(() => inputRef.current?.focus(), 0);
  }, []);

  const submitSearch = useCallback(
    (event?: FormEvent) => {
      event?.preventDefault();
      const text = queryText.trim();
      if (!text || fileId === null) return;
      if (text === submittedQuery) {
        void manualQuery.refetch();
      } else {
        setSubmittedQuery(text);
      }
    },
    [fileId, manualQuery, queryText, submittedQuery],
  );

  const choose = useCallback(
    async (candidate: PickCandidate) => {
      if (fileId === null) return;
      setSelected(candidate);
      setImpact(null);
      setPreviewPending(true);
      try {
        setImpact(await ipc.matchPreview(toRequest(fileId, candidate)));
      } catch (error) {
        showError(error);
      } finally {
        setPreviewPending(false);
      }
    },
    [fileId, showError],
  );

  const confirm = useCallback(async () => {
    if (fileId === null || selected === null) return;
    setConfirmPending(true);
    try {
      await ipc.matchConfirm(toRequest(fileId, selected));
      await queryClient.invalidateQueries({ queryKey: ['media-detail'] });
      await queryClient.invalidateQueries({ queryKey: ['match-candidates'] });
      await queryClient.invalidateQueries({ queryKey: ['match-manual-search'] });
      void queryClient.invalidateQueries({ queryKey: ['snapshot'] });
      showInfo('已更新匹配', `「${selected.title}」已绑定到这个文件。`);
      onConfirmed();
    } catch (error) {
      showError(error);
    } finally {
      setConfirmPending(false);
    }
  }, [fileId, selected, queryClient, showInfo, showError, onConfirmed]);

  const page = candidatesQuery.data ?? null;
  const error = candidatesQuery.isError ? asLumaError(candidatesQuery.error) : null;
  const decision = page ? matchStateView(page.decision, null) : null;
  const lowConfidence = page !== null && page.decision !== 'auto';
  const manualPage = manualQuery.data ?? null;
  const manualError = manualQuery.isError ? asLumaError(manualQuery.error) : null;
  const parsedTitle = page?.parsedTitle?.trim() ?? '';
  const showAutoPrompt = page !== null && (lowConfidence || page.candidates.length === 0);

  return (
    <Drawer open={open} title="手动匹配" onClose={onClose} id="manual-match">
      {impact ? (
        <div className="match__confirm-bar" role="region" aria-label="确认匹配操作">
          <div className="match__confirm-info">
            <span className="match__confirm-label">匹配目标</span>
            <span className="match__confirm-title" title={impact.previewTitle}>
              {impact.previewTitle}
            </span>
          </div>
          <div className="match__confirm-actions">
            <Button
              variant="ghost"
              size="sm"
              onClick={() => {
                setSelected(null);
                setImpact(null);
              }}
            >
              重新选择
            </Button>
            <Button
              variant="primary"
              size="sm"
              loading={confirmPending}
              disabled={readOnly}
              onClick={() => void confirm()}
            >
              确认匹配
            </Button>
          </div>
        </div>
      ) : null}
      <div className="match__body">
        {file ? <p className="match__file mono selectable">{file.displayPath}</p> : null}

        <div className="match__modes" role="tablist" aria-label="匹配方式">
          <button
            type="button"
            role="tab"
            aria-selected={mode === 'auto'}
            className={cx('match__mode', mode === 'auto' && 'match__mode--active')}
            onClick={() => switchMode('auto')}
          >
            自动匹配
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={mode === 'manual'}
            className={cx('match__mode', mode === 'manual' && 'match__mode--active')}
            onClick={() => switchMode('manual')}
          >
            手动搜索匹配
          </button>
        </div>

        {mode === 'auto' ? (
          <>
            {candidatesQuery.isPending ? <SkeletonLines count={5} /> : null}

            {error ? (
              <Banner
                tone="ember"
                title={presentError(error.code).title}
                description={presentError(error.code).hint}
                actions={
                  <Button size="sm" onClick={() => void candidatesQuery.refetch()}>
                    重试
                  </Button>
                }
              />
            ) : null}

            {page && decision ? (
              <>
                <section className="match__parsed">
                  <div className="kv">
                    <span className="kv__key">解析片名</span>
                    <span className="kv__val selectable">{page.parsedTitle}</span>
                    <span className="kv__key">解析年份</span>
                    <span className="kv__val mono">{page.parsedYear ?? '—'}</span>
                    <span className="kv__key">季集</span>
                    <span className="kv__val mono">
                      {page.parsedSeason === null && page.parsedEpisode === null
                        ? '—'
                        : `第 ${page.parsedSeason ?? '?'} 季 · 第 ${page.parsedEpisode ?? '?'} 集`}
                    </span>
                    <span className="kv__key">判定</span>
                    <span className="kv__val">
                      <Badge tone={decision.tone}>{decision.label}</Badge>
                      <span className="match__reason">{matchReasonLabel(page.reason)}</span>
                    </span>
                  </div>
                </section>

                {showAutoPrompt ? (
                  <Banner
                    tone="brass"
                    title="自动匹配置信度不足"
                    description={`自动匹配未达到绑定阈值（当前判定：${decision.label}）。可使用手动搜索匹配，输入影片名称、别名、代号、编号或 TMDB ID（例如 v1、v2、0042）进行修正；保持未匹配也可以正常播放。`}
                    actions={
                      <Button size="sm" onClick={enterManualSearch}>
                        使用手动搜索匹配
                      </Button>
                    }
                  />
                ) : null}

                {!metadataAvailable ? (
                  <Banner
                    tone="brass"
                    title="当前没有可用的元数据源"
                    description="在设置中选择免费公开源（无需密钥）或填写 TMDB 凭据后即可列出候选；保持未匹配也可以正常播放。"
                  />
                ) : null}

                {page.candidates.length === 0 ? (
                  <p className="match__empty">没有候选。保持未匹配也可以正常播放。</p>
                ) : null}

                <ul className="match__list">
                  {page.candidates.map((candidate) => {
                    const isSelected =
                      selected?.tmdbId === candidate.tmdbId && selected.kind === candidate.kind;
                    const penalty = candidate.breakdown.ambiguityPenalty;
                    return (
                      <li key={`${candidate.kind}-${candidate.tmdbId}`}>
                        <article className={cx('cand', isSelected && 'cand--selected')}>
                          <header className="cand__head">
                            <div className="cand__titles">
                              <h3 className="cand__title">{candidate.title}</h3>
                              <p className="cand__sub">
                                {candidate.year ?? '年份未知'} ·{' '}
                                {candidate.kind === 'movie' ? '电影' : '剧集'}
                                {candidate.originalTitle ? ` · ${candidate.originalTitle}` : ''}
                              </p>
                            </div>
                            <Badge tone={candidate.decision === 'auto' ? 'sea' : 'brass'}>
                              {formatScore(candidate.score)}
                            </Badge>
                          </header>

                          <dl className="cand__breakdown">
                            <Factor label="标题相似" value={formatScore(candidate.breakdown.titleSimilarity)} />
                            <Factor label="年份" value={formatScore(candidate.breakdown.yearMatch)} />
                            <Factor label="季集" value={formatScore(candidate.breakdown.episodeMatch)} />
                            <Factor label="热度先验" value={formatScore(candidate.breakdown.popularityPrior)} />
                            <Factor label="原名" value={formatScore(candidate.breakdown.originalTitleMatch)} />
                            <Factor label="歧义扣分" value={penalty > 0 ? `−${formatScore(penalty)}` : '0%'} />
                          </dl>

                          {candidate.hardConflicts.length > 0 ? (
                            <ul className="cand__conflicts">
                              {candidate.hardConflicts.map((conflict) => (
                                <li key={conflict}>{hardConflictLabel(conflict)}</li>
                              ))}
                            </ul>
                          ) : null}

                          <Button
                            size="sm"
                            variant={isSelected ? 'primary' : 'secondary'}
                            aria-pressed={isSelected}
                            onClick={() => void choose(candidate)}
                          >
                            {isSelected ? '已选择' : '选择'}
                          </Button>
                        </article>
                      </li>
                    );
                  })}
                </ul>

                <div className="match__more">
                  <span>没有找到想要的条目？</span>
                  <Button size="sm" variant="ghost" onClick={enterManualSearch}>
                    手动搜索匹配
                  </Button>
                </div>
              </>
            ) : null}
          </>
        ) : (
          <section className="match__manual" aria-label="手动搜索匹配">
            <form className="match__search" onSubmit={submitSearch}>
              <input
                ref={inputRef}
                className="input match__search-input"
                type="search"
                aria-label="手动搜索匹配关键词"
                placeholder="输入片名、别名、代号或编号，例如 v1 / v2 / 蜘蛛侠 / 27205"
                value={queryText}
                autoComplete="off"
                spellCheck={false}
                onChange={(event) => setQueryText(event.target.value)}
              />
              <Button
                type="submit"
                size="sm"
                variant="primary"
                loading={manualQuery.isFetching}
                disabled={queryText.trim().length === 0 || fileId === null}
              >
                搜索
              </Button>
            </form>
            <p className="match__hint">
              搜索范围覆盖全量本地视频资源库与可用在线元数据（TMDB / 免费公开源）；支持模糊匹配、前缀匹配与编号精准匹配（如
              v1、v2、0042、s01e02、TMDB ID）。选择结果后可预览影响范围并确认匹配。
            </p>
            {parsedTitle && submittedQuery.trim() === '' ? (
              <div className="match__quick">
                <span>试试当前解析片名：</span>
                <button
                  type="button"
                  className="match__chip"
                  onClick={() => {
                    setQueryText(parsedTitle);
                    setSubmittedQuery(parsedTitle);
                  }}
                >
                  {parsedTitle}
                </button>
              </div>
            ) : null}

            {manualQuery.isPending && submittedQuery.trim().length > 0 ? (
              <SkeletonLines count={4} />
            ) : null}

            {manualError ? (
              <Banner
                tone="ember"
                title={presentError(manualError.code).title}
                description={presentError(manualError.code).hint}
                actions={
                  <Button size="sm" onClick={() => void manualQuery.refetch()}>
                    重试
                  </Button>
                }
              />
            ) : null}

            {manualPage ? (
              <>
                {manualPage.metadataError ? (
                  <Banner
                    tone="brass"
                    title="在线元数据搜索失败"
                    description={`${manualPage.metadataError}。仍可搜索本地视频资源或稍后重试。`}
                    actions={
                      <Button size="sm" onClick={() => void manualQuery.refetch()}>
                        重试
                      </Button>
                    }
                  />
                ) : null}

                {manualPage.localVideos.length > 0 ? (
                  <section className="match__section" aria-label="本地视频资源搜索结果">
                    <h3 className="match__section-title">
                      本地视频资源 <span className="mono">{manualPage.localVideos.length} 条</span>
                    </h3>
                    <ul className="vlist">
                      {manualPage.localVideos.map((video) => {
                        const reusable = resourceCandidate(video);
                        const isSelected =
                          reusable !== null &&
                          selected?.tmdbId === reusable.tmdbId &&
                          selected.kind === reusable.kind;
                        return (
                          <li key={video.fileId}>
                            <article
                              className={cx(
                                'vitem',
                                video.isCurrent && 'vitem--current',
                                isSelected && 'vitem--selected',
                              )}
                            >
                              <Poster
                                className="vitem__poster"
                                imageBaseUrl={imageBaseUrl}
                                posterKey={video.posterKey}
                                title={video.metadataTitle ?? video.parsedTitle ?? video.fileName}
                                dominantColor={null}
                                ratio="16/9"
                              />
                              <div className="vitem__body">
                                <p className="vitem__name selectable" title={video.fileName}>
                                  {video.fileName}
                                </p>
                                <p className="vitem__path mono selectable" title={video.displayPath}>
                                  {video.displayPath}
                                </p>
                                <p className="vitem__meta">
                                  <Badge tone="neutral">{video.matchKind}</Badge>
                                  {video.isCurrent ? <Badge tone="sea">当前文件</Badge> : null}
                                  <span>
                                    {video.tmdbId !== null && video.metadataTitle
                                      ? `已绑定元数据：${video.metadataTitle}${
                                          video.metadataYear ? `（${video.metadataYear}）` : ''
                                        }`
                                      : '未绑定元数据'}
                                  </span>
                                </p>
                              </div>
                              <Button
                                size="sm"
                                variant={isSelected ? 'primary' : 'secondary'}
                                disabled={video.isCurrent || reusable === null || readOnly}
                                aria-pressed={isSelected}
                                title={
                                  video.isCurrent
                                    ? '这是当前正在匹配的文件'
                                    : reusable === null
                                      ? '该视频尚未匹配元数据，无法复用其绑定'
                                      : '使用该视频的元数据绑定当前文件'
                                }
                                onClick={() => {
                                  if (reusable !== null) void choose(reusable);
                                }}
                              >
                                {video.isCurrent
                                  ? '当前文件'
                                  : reusable === null
                                    ? '未绑定元数据'
                                    : isSelected
                                      ? '已选择'
                                      : '选择并匹配'}
                              </Button>
                            </article>
                          </li>
                        );
                      })}
                    </ul>
                  </section>
                ) : null}

                <section className="match__section" aria-label="在线元数据搜索结果">
                  <h3 className="match__section-title">
                    在线元数据候选 <span className="mono">{manualPage.metadata.length} 条</span>
                  </h3>
                  {!metadataAvailable ? (
                    <p className="match__empty">当前没有可用的在线元数据源；仍可搜索本地视频资源。</p>
                  ) : null}
                  {metadataAvailable &&
                  manualPage.metadata.length === 0 &&
                  !manualPage.metadataError ? (
                    <p className="match__empty">在线元数据没有找到候选，可尝试更短的关键词或直接使用 TMDB ID。</p>
                  ) : null}
                  <ul className="match__list">
                    {manualPage.metadata.map((item) => {
                      const pick = metadataCandidate(item);
                      const isSelected =
                        selected?.tmdbId === pick.tmdbId && selected.kind === pick.kind;
                      return (
                        <li key={`${item.kind}-${item.tmdbId}`}>
                          <article
                            className={cx(
                              'cand',
                              'cand--manual',
                              isSelected && 'cand--selected',
                            )}
                          >
                            <Poster
                              className="cand__poster"
                              imageBaseUrl={imageBaseUrl}
                              posterKey={item.posterKey}
                              title={item.title}
                              dominantColor={null}
                              ratio="2/3"
                            />
                            <div className="cand__body">
                              <header className="cand__head">
                                <div className="cand__titles">
                                  <h3 className="cand__title">{item.title}</h3>
                                  <p className="cand__sub">
                                    {item.year ?? '年份未知'} ·{' '}
                                    {item.kind === 'movie' ? '电影' : '剧集'} · {item.source}
                                    {item.originalTitle ? ` · ${item.originalTitle}` : ''}
                                  </p>
                                </div>
                                <Badge tone="brass">{item.matchKind}</Badge>
                              </header>
                              {item.overview ? (
                                <p className="cand__overview">{item.overview}</p>
                              ) : null}
                              <Button
                                size="sm"
                                variant={isSelected ? 'primary' : 'secondary'}
                                aria-pressed={isSelected}
                                onClick={() => void choose(pick)}
                              >
                                {isSelected ? '已选择' : '选择'}
                              </Button>
                            </div>
                          </article>
                        </li>
                      );
                    })}
                  </ul>
                </section>

                {manualPage.localVideos.length === 0 &&
                manualPage.metadata.length === 0 &&
                !manualQuery.isFetching ? (
                  <p className="match__empty">
                    没有找到匹配结果。可以尝试更短的关键词、代号或数字编号（如 v1、v2、0042）。
                  </p>
                ) : null}
              </>
            ) : null}
          </section>
        )}

        {previewPending ? <p className="match__pending">正在预览影响范围…</p> : null}

        {impact ? (
          <section className="match__impact" role="status">
            <h3 className="match__impact-title">确认前预览</h3>
            <div className="kv">
              <span className="kv__key">将归入</span>
              <span className="kv__val">{impact.previewTitle}</span>
              <span className="kv__key">影响文件</span>
              <span className="kv__val mono">{impact.affectedFiles} 个</span>
              <span className="kv__key">作品条目</span>
              <span className="kv__val">{impact.willCreateSeries ? '将新建剧集条目' : '沿用现有条目'}</span>
              <span className="kv__key">观看进度</span>
              <span className="kv__val">{impact.willKeepProgress ? '保留' : '不会自动继承'}</span>
            </div>
            <p className="match__promise">不会移动文件、不会删除观看进度。</p>
            <p className="match__impact-hint">确认操作已固定在界面顶部，可随时点击“确认匹配”。</p>
          </section>
        ) : null}
      </div>
    </Drawer>
  );
}
