import { useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { FolderOpen, FolderPlus, ScanLine, Trash2 } from 'lucide-react';
import type { AppSnapshot, SourceSummary } from '../../bindings';
import { asLumaError } from '../../shared/errors';
import { formatDateTime } from '../../shared/format';
import { newRequestId } from '../../shared/ids';
import { ipc } from '../../shared/ipc';
import { onlineStateLabel, onlineStateTone } from '../../shared/labels';
import { Badge, Button, EmptyState, Modal, useNotices } from '../../shared/ui';
import { isScanFinished, useScanState } from '../tasks/scanStore';
import { useScanActions } from '../tasks/useScan';
import '../../styles/tasks.css';

export interface SourcesViewProps {
  snapshot: AppSnapshot;
  readOnly: boolean;
}

export function SourcesView({ snapshot, readOnly }: SourcesViewProps) {
  const queryClient = useQueryClient();
  const { showError, showInfo } = useNotices();
  const { startScan, cancelScan } = useScanActions();
  const { sessions, progress } = useScanState();

  const [adding, setAdding] = useState(false);
  const [removeTarget, setRemoveTarget] = useState<SourceSummary | null>(null);
  const [removing, setRemoving] = useState(false);

  const addSource = async () => {
    setAdding(true);
    try {
      const source = await ipc.sourceAdd(newRequestId());
      await queryClient.invalidateQueries({ queryKey: ['snapshot'] });
      showInfo(`已添加来源「${source.label}」`, '可以立即扫描。');
    } catch (error) {
      // 关闭系统文件夹选择框属于正常取消，不弹错误提示。
      if (asLumaError(error).code === 'CANCELLED') return;
      showError(error);
    } finally {
      setAdding(false);
    }
  };

  const removeSource = async () => {
    if (removeTarget === null) return;
    setRemoving(true);
    try {
      await ipc.sourceRemove(removeTarget.id);
      await queryClient.invalidateQueries({ queryKey: ['snapshot'] });
      void queryClient.invalidateQueries({ queryKey: ['library'] });
      showInfo(`已移除来源「${removeTarget.label}」`, '磁盘上的文件没有被删除。');
      setRemoveTarget(null);
    } catch (error) {
      showError(error);
    } finally {
      setRemoving(false);
    }
  };

  return (
    <div className="sources">
      <header className="sources__head">
        <div>
          <h1 className="sources__title">媒体来源</h1>
          <p className="sources__sub">来源目录只由系统对话框选择；移除来源不会删除磁盘上的文件。</p>
        </div>
        <Button
          variant="primary"
          icon={<FolderPlus size={16} aria-hidden="true" />}
          loading={adding}
          disabled={readOnly}
          onClick={() => void addSource()}
        >
          添加来源
        </Button>
      </header>

      {snapshot.sources.length === 0 ? (
        <EmptyState
          icon={<FolderOpen size={24} aria-hidden="true" />}
          title="还没有来源"
          description="添加一个存放电影或剧集的目录，Luma 会扫描其中的内容。"
          primaryAction={
            <Button variant="primary" loading={adding} disabled={readOnly} onClick={() => void addSource()}>
              添加来源
            </Button>
          }
        />
      ) : (
        <ul className="sources__list">
          {snapshot.sources.map((source) => {
            const session = sessions.find((item) => item.sourceId === source.id);
            const scanProgress = session ? progress[session.jobId] : undefined;
            const scanning = session !== undefined && !isScanFinished(scanProgress);
            return (
              <li key={source.id} className="source">
                <div className="source__main">
                  <div className="source__title-row">
                    <span className="source__label">{source.label}</span>
                    <Badge tone={onlineStateTone(source.onlineState)} dot>
                      {onlineStateLabel(source.onlineState)}
                    </Badge>
                    {source.enabled ? null : <Badge>已停用</Badge>}
                  </div>
                  <span className="source__path mono selectable">{source.rootPath}</span>
                  <span className="source__meta">
                    {source.fileCount} 个文件 · {source.itemCount} 部作品 · 上次扫描 {formatDateTime(source.lastScanAt)}
                  </span>
                </div>
                <div className="source__actions">
                  {scanning && session ? (
                    <Button
                      size="sm"
                      variant="ghost"
                      disabled={readOnly}
                      onClick={() => void cancelScan(session.scanId)}
                    >
                      取消扫描
                    </Button>
                  ) : (
                    <Button
                      size="sm"
                      icon={<ScanLine size={14} aria-hidden="true" />}
                      disabled={readOnly || !source.enabled}
                      onClick={() => void startScan(source.id)}
                    >
                      扫描
                    </Button>
                  )}
                  <Button
                    size="sm"
                    variant="ghost"
                    icon={<Trash2 size={14} aria-hidden="true" />}
                    disabled={readOnly}
                    onClick={() => setRemoveTarget(source)}
                  >
                    移除
                  </Button>
                </div>
              </li>
            );
          })}
        </ul>
      )}

      <Modal
        open={removeTarget !== null}
        title={removeTarget ? `移除来源「${removeTarget.label}」？` : '移除来源？'}
        onClose={() => setRemoveTarget(null)}
        id="source-remove"
        tone="risk"
        footer={
          <>
            <Button variant="ghost" onClick={() => setRemoveTarget(null)}>
              取消
            </Button>
            <Button variant="primary" loading={removing} onClick={() => void removeSource()}>
              移除
            </Button>
          </>
        }
      >
        <p>磁盘上的文件不会被删除或移动。</p>
        <p>该来源下的媒体条目、观看进度与 AI 索引会从媒体库中移除；重新添加后需要重新扫描。</p>
      </Modal>
    </div>
  );
}
