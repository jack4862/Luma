import { useMemo, useState } from 'react';
import { useInfiniteQuery } from '@tanstack/react-query';
import { ListChecks } from 'lucide-react';
import type { AppSnapshot, JobSummary } from '../../bindings';
import { asLumaError, presentError } from '../../shared/errors';
import { cx } from '../../shared/cx';
import { formatDateTime } from '../../shared/format';
import { jobKindLabel, jobStateLabel, jobStateTone, scanPhaseLabel } from '../../shared/labels';
import { ipc } from '../../shared/ipc';
import { queryKeys } from '../../shared/queryKeys';
import { useDelayedFlag } from '../../shared/hooks/useDelayedFlag';
import { Badge, Banner, Button, EmptyState, ProgressBar, SkeletonLines, useNotices } from '../../shared/ui';
import { isScanFinished, scanProgressText, scanStore, useScanState } from './scanStore';
import { useScanActions } from './useScan';
import '../../styles/tasks.css';

const JOB_PAGE_SIZE = 50;
const SKELETON_DELAY_MS = 300;
const CATEGORIES = ['扫描', '匹配', '图片', 'AI'] as const;

type Category = (typeof CATEGORIES)[number];

export interface TasksViewProps {
  active: boolean;
  snapshot: AppSnapshot;
  readOnly: boolean;
}

function canCancel(job: JobSummary): boolean {
  return job.state === 'queued' || job.state === 'leased';
}

function canRetry(job: JobSummary): boolean {
  return job.state === 'failed' || job.state === 'cancelled';
}

export function TasksView({ active, snapshot, readOnly }: TasksViewProps) {
  const { showError, showInfo } = useNotices();
  const { sessions, progress } = useScanState();
  const { cancelScan } = useScanActions();
  const [category, setCategory] = useState<Category | 'all'>('all');
  const [pendingJobId, setPendingJobId] = useState<string | null>(null);

  const jobs = useInfiniteQuery({
    queryKey: queryKeys.jobs(null),
    initialPageParam: null as string | null,
    queryFn: ({ pageParam }) =>
      ipc.jobList({ cursor: pageParam ?? undefined, limit: JOB_PAGE_SIZE }),
    getNextPageParam: (lastPage) => lastPage.nextCursor,
    enabled: active,
  });

  const items = useMemo(() => (jobs.data?.pages ?? []).flatMap((page) => page.items), [jobs.data]);
  const visible = useMemo(
    () => (category === 'all' ? items : items.filter((job) => jobKindLabel(job.kind) === category)),
    [items, category],
  );

  const counts = useMemo(() => {
    const map = new Map<string, number>();
    for (const entry of snapshot.jobs.byKind) {
      const label = jobKindLabel(entry.kind);
      map.set(label, (map.get(label) ?? 0) + entry.queued + entry.running + entry.failed);
    }
    return map;
  }, [snapshot.jobs.byKind]);

  const { queued, running, failed } = snapshot.jobs;
  const summary =
    failed > 0
      ? `有 ${failed} 项失败，需要处理`
      : queued + running > 0
        ? `有 ${queued + running} 项正在处理`
        : '媒体同步正常';

  const showSkeleton = useDelayedFlag(active && jobs.isPending, SKELETON_DELAY_MS);
  const error = jobs.isError ? asLumaError(jobs.error) : null;

  const runJobAction = async (jobId: string, action: 'retry' | 'cancel') => {
    setPendingJobId(jobId);
    try {
      if (action === 'retry') {
        await ipc.jobRetry(jobId);
        showInfo('已重新排队');
      } else {
        await ipc.jobCancel(jobId);
        showInfo('已取消');
      }
      await jobs.refetch();
    } catch (caught) {
      showError(caught);
    } finally {
      setPendingJobId(null);
    }
  };

  const orderedSessions = useMemo(
    () => [...sessions].sort((a, b) => b.startedAt - a.startedAt),
    [sessions],
  );

  return (
    <div className="tasks">
      <header className="tasks__head">
        <h1 className="tasks__title">任务中心</h1>
        <p className="tasks__summary">{summary}</p>
      </header>

      {orderedSessions.length > 0 ? (
        <section className="panel" aria-label="扫描进度">
          <h2 className="panel__title">扫描进度</h2>
          <ul className="scans">
            {orderedSessions.map((session) => {
              const scanProgress = progress[session.jobId];
              const finished = isScanFinished(scanProgress);
              const source = snapshot.sources.find((item) => item.id === session.sourceId);
              const state = scanProgress?.state ?? 'queued';
              return (
                <li key={session.scanId} className="scan">
                  <div className="scan__main">
                    <span className="scan__title">{source?.label ?? '来源'}</span>
                    <Badge tone={finished ? jobStateTone(state) : 'brass'}>
                      {finished ? jobStateLabel(state) : '进行中'}
                    </Badge>
                    <span className="scan__text">{scanProgressText(scanProgress, scanPhaseLabel)}</span>
                  </div>
                  {scanProgress && scanProgress.total !== null && scanProgress.total > 0 ? (
                    <ProgressBar ratio={scanProgress.processed / scanProgress.total} />
                  ) : null}
                  {scanProgress?.message ? <p className="scan__message">{scanProgress.message}</p> : null}
                  <div className="scan__actions">
                    {finished ? (
                      <Button size="sm" variant="ghost" onClick={() => scanStore.remove(session.scanId)}>
                        移除
                      </Button>
                    ) : (
                      <Button
                        size="sm"
                        variant="ghost"
                        disabled={readOnly}
                        onClick={() => void cancelScan(session.scanId)}
                      >
                        取消扫描
                      </Button>
                    )}
                  </div>
                </li>
              );
            })}
          </ul>
        </section>
      ) : null}

      <section className="panel" aria-label="任务列表">
        <div className="tasks__tabs">
          <button
            type="button"
            className={cx('tasks__tab', category === 'all' && 'tasks__tab--active')}
            aria-pressed={category === 'all'}
            onClick={() => setCategory('all')}
          >
            全部
          </button>
          {CATEGORIES.map((item) => (
            <button
              key={item}
              type="button"
              className={cx('tasks__tab', category === item && 'tasks__tab--active')}
              aria-pressed={category === item}
              onClick={() => setCategory(item)}
            >
              {item}
              {counts.get(item) ? <span className="tasks__tab-count mono">{counts.get(item)}</span> : null}
            </button>
          ))}
        </div>

        {error ? (
          <Banner
            tone="ember"
            title={presentError(error.code).title}
            description={presentError(error.code).hint}
            actions={
              <Button size="sm" onClick={() => void jobs.refetch()}>
                重试
              </Button>
            }
          />
        ) : null}

        {showSkeleton ? (
          <SkeletonLines count={6} />
        ) : visible.length === 0 && !error ? (
          <EmptyState
            icon={<ListChecks size={24} aria-hidden="true" />}
            title={category === 'all' ? '没有任务' : `没有${category}任务`}
            description={
              category === 'all'
                ? '扫描、匹配、图片与 AI 任务会出现在这里。'
                : '已加载的记录里没有这一类任务；继续加载可以看到更早的记录。'
            }
            primaryAction={
              jobs.hasNextPage ? (
                <Button variant="primary" loading={jobs.isFetchingNextPage} onClick={() => void jobs.fetchNextPage()}>
                  加载更多
                </Button>
              ) : undefined
            }
          />
        ) : (
          <ul className="jobs">
            {visible.map((job) => (
              <li key={job.id} className="job">
                <div className="job__main">
                  <span className="job__kind">{jobKindLabel(job.kind)}</span>
                  <Badge tone={jobStateTone(job.state)} dot={job.state === 'leased' || job.state === 'running'}>
                    {jobStateLabel(job.state)}
                  </Badge>
                  <span className="job__meta mono">
                    第 {job.attempts}/{job.maxAttempts} 次
                    {job.state === 'queued' && job.availableAt > 0 ? ` · 计划于 ${formatDateTime(job.availableAt)}` : ''}
                  </span>
                </div>
                {job.lastErrorMessage ? (
                  <p className="job__error selectable">
                    {job.lastErrorMessage}
                    {job.lastErrorKind ? <span className="job__code mono"> · {job.lastErrorKind}</span> : null}
                  </p>
                ) : null}
                <div className="job__actions">
                  {canCancel(job) ? (
                    <Button
                      size="sm"
                      variant="ghost"
                      disabled={readOnly || pendingJobId === job.id}
                      onClick={() => void runJobAction(job.id, 'cancel')}
                    >
                      取消
                    </Button>
                  ) : null}
                  {canRetry(job) ? (
                    <Button
                      size="sm"
                      disabled={readOnly || pendingJobId === job.id}
                      onClick={() => void runJobAction(job.id, 'retry')}
                    >
                      重试
                    </Button>
                  ) : null}
                </div>
              </li>
            ))}
          </ul>
        )}

        {jobs.hasNextPage && visible.length > 0 ? (
          <div className="tasks__more">
            <Button variant="secondary" loading={jobs.isFetchingNextPage} onClick={() => void jobs.fetchNextPage()}>
              加载更多
            </Button>
          </div>
        ) : null}
      </section>
    </div>
  );
}
