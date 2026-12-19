import type { PlayerHotState } from '../store';
import { formatSpeed, formatTimecode } from '../../../shared/format';
import { endReasonLabel, playbackStateLabel } from '../../../shared/labels';
import { Drawer } from '../../../shared/ui';
import { tracksOfKind } from '../tracks';

export interface DiagnosticsDrawerProps {
  open: boolean;
  onClose: () => void;
  hot: PlayerHotState;
  /** 最近一次命令失败的关联编号（只用于反馈，不含路径或凭据）。 */
  lastCorrelationId: string;
}

function Row({ label, value }: { label: string; value: string }) {
  return (
    <div className="ov-diag__row">
      <span className="ov-diag__label">{label}</span>
      <span className="ov-diag__value mono selectable">{value}</span>
    </div>
  );
}

/** 播放链路诊断抽屉：只读，不是日常主界面。 */
export function DiagnosticsDrawer({
  open,
  onClose,
  hot,
  lastCorrelationId,
}: DiagnosticsDrawerProps) {
  const snapshot = hot.snapshot;

  return (
    <Drawer open={open} title="播放链路" onClose={onClose} id="ov-diagnostics" transparentBackdrop>
      <p className="ov-drawer-note">
        只读诊断：内部代次、会话编号与轨道状态在这里可见，日常操作不需要它们。
      </p>

      <section className="ov-diag">
        <h3 className="ov-diag__title">会话</h3>
        <Row label="状态" value={snapshot ? playbackStateLabel(snapshot.state) : '未连接'} />
        <Row label="会话" value={hot.sessionId ?? '—'} />
        <Row label="代次" value={String(hot.generation)} />
        <Row label="窗口" value="overlay" />
      </section>

      {snapshot ? (
        <section className="ov-diag">
          <h3 className="ov-diag__title">播放</h3>
          <Row
            label="位置"
            value={`${formatTimecode(snapshot.positionMs)} / ${
              snapshot.durationMs === null ? '—' : formatTimecode(snapshot.durationMs)
            }`}
          />
          <Row label="音量" value={`${Math.round(snapshot.volume)}%${snapshot.muted ? '（静音）' : ''}`} />
          <Row label="倍速" value={formatSpeed(snapshot.speed)} />
          <Row label="首帧" value={snapshot.voConfigured && snapshot.fileLoaded ? '已就绪' : '未就绪'} />
          <Row label="输出已配置" value={snapshot.voConfigured ? '是' : '否'} />
          <Row label="文件已载入" value={snapshot.fileLoaded ? '是' : '否'} />
          <Row label="播放到结尾" value={snapshot.eofReached ? '是' : '否'} />
          <Row label="全屏" value={snapshot.fullscreen ? '是' : '否'} />
        </section>
      ) : null}

      {snapshot ? (
        <section className="ov-diag">
          <h3 className="ov-diag__title">轨道与章节</h3>
          <Row label="视频轨" value={String(tracksOfKind(snapshot.tracks, 'video').length)} />
          <Row label="音轨" value={String(tracksOfKind(snapshot.tracks, 'audio').length)} />
          <Row label="字幕" value={String(tracksOfKind(snapshot.tracks, 'subtitle').length)} />
          <Row label="章节" value={String(snapshot.chapters.length)} />
        </section>
      ) : null}

      <section className="ov-diag">
        <h3 className="ov-diag__title">结束与错误</h3>
        <Row label="结束原因" value={hot.ended ? endReasonLabel(hot.ended) : '—'} />
        <Row label="错误码" value={hot.error ? hot.error.code : '—'} />
        <Row label="错误说明" value={hot.error ? hot.error.message : '—'} />
        <Row label="关联编号" value={lastCorrelationId || '—'} />
      </section>
    </Drawer>
  );
}
