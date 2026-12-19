import { Fragment } from 'react';
import { useQuery } from '@tanstack/react-query';
import { asLumaError, presentError } from '../../shared/errors';
import { ipc } from '../../shared/ipc';
import { queryKeys } from '../../shared/queryKeys';
import { Banner, Button, SkeletonLines } from '../../shared/ui';

export interface DiagnosticsPanelProps {
  active: boolean;
}

/** 诊断：版本、数据目录、日志位置与计数器。窗口没有打开路径的权限，这里只展示位置。 */
export function DiagnosticsPanel({ active }: DiagnosticsPanelProps) {
  const query = useQuery({
    queryKey: queryKeys.diagnostics,
    queryFn: ipc.diagnosticsInfo,
    enabled: active,
  });

  const info = query.data ?? null;
  const error = query.isError ? asLumaError(query.error) : null;

  return (
    <section className="panel">
      <h2 className="panel__title">诊断</h2>
      <p className="panel__desc">只读信息：版本、数据目录与日志位置。反馈问题时请附上关联编号。</p>

      {query.isPending && active ? <SkeletonLines count={4} /> : null}

      {error ? (
        <Banner
          tone="ember"
          title={presentError(error.code).title}
          description={presentError(error.code).hint}
          actions={
            <Button size="sm" onClick={() => void query.refetch()}>
              重试
            </Button>
          }
        />
      ) : null}

      {info ? (
        <>
          <div className="kv">
            <span className="kv__key">应用版本</span>
            <span className="kv__val mono">{info.appVersion}</span>
            <span className="kv__key">数据库版本</span>
            <span className="kv__val mono">{info.schemaVersion}</span>
            <span className="kv__key">数据目录</span>
            <span className="kv__val mono selectable">{info.dataDir}</span>
            <span className="kv__key">日志目录</span>
            <span className="kv__val mono selectable">{info.logDir}</span>
            <span className="kv__key">数据库文件</span>
            <span className="kv__val mono selectable">{info.dbPath}</span>
          </div>
          {info.counters.length > 0 ? (
            <div className="kv">
              {info.counters.map((counter) => (
                <Fragment key={counter.name}>
                  <span className="kv__key mono">{counter.name}</span>
                  <span className="kv__val mono">{counter.value}</span>
                </Fragment>
              ))}
            </div>
          ) : null}
        </>
      ) : null}
    </section>
  );
}
