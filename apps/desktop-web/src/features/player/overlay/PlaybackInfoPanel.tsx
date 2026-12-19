import { X } from 'lucide-react';
import type { PlaybackMediaInfo, PlayerSnapshot } from '../../../bindings';
import {
  formatBitrate,
  formatByteRate,
  formatBytes,
  formatChannels,
  formatDuration,
  formatFps,
  formatMsSeconds,
  formatSampleRate,
  formatSpeed,
  formatTimecode,
} from '../../../shared/format';
import { playbackStateLabel } from '../../../shared/labels';
import { IconButton } from '../../../shared/ui';
import { PICTURE_MODE_LABELS } from '../shortcuts';

export interface PlaybackInfoPanelProps {
  open: boolean;
  onClose: () => void;
  title: string;
  snapshot: PlayerSnapshot | null;
  mediaInfo: PlaybackMediaInfo | null;
  errorCode: string | null;
  pictureMode: string;
  zoomPercent: number;
}

function Row({ label, value }: { label: string; value: string }) {
  return (
    <div className="ov-info__row">
      <span className="ov-info__label">{label}</span>
      <span className="ov-info__value mono selectable">{value}</span>
    </div>
  );
}

function resolution(width: number | null, height: number | null): string {
  if (width === null || height === null || width <= 0 || height <= 0) return '—';
  return `${width} × ${height}`;
}

function hwdecLabel(value: string | null): string {
  if (value === null || value === '') return '—';
  if (value === 'no') return '未启用（软件解码）';
  return value;
}

function boolLabel(value: boolean | null | undefined): string {
  if (value === null || value === undefined) return '—';
  return value ? '是' : '否';
}

function dropFrames(info: PlaybackMediaInfo | null): string {
  if (info === null) return '—';
  const render = info.render.frameDropCount;
  const decode = info.render.decoderDropFrameCount;
  if (render === null && decode === null) return '—';
  return `渲染 ${render ?? '—'} · 解码 ${decode ?? '—'}`;
}

/** 播放信息面板（类似 PotPlayer 的 Tab 信息页）：展示编码、分辨率、码率、帧率、音频、缓冲与渲染链路。 */
export function PlaybackInfoPanel({
  open,
  onClose,
  title,
  snapshot,
  mediaInfo,
  errorCode,
  pictureMode,
  zoomPercent,
}: PlaybackInfoPanelProps) {
  if (!open) return null;
  const video = mediaInfo?.video;
  const audio = mediaInfo?.audio;
  const buffer = mediaInfo?.buffer;
  const render = mediaInfo?.render;
  const durationMs = snapshot?.durationMs ?? mediaInfo?.durationMs ?? null;
  const positionMs = snapshot?.positionMs ?? 0;
  const sampledAt = mediaInfo ? new Date(mediaInfo.sampledAtMs).toLocaleTimeString('zh-CN', { hour12: false }) : '—';
  const tracks = snapshot?.tracks ?? [];
  const countOf = (kind: string) => tracks.filter((track) => track.kind === kind).length;

  return (
    <section className="ov-info" role="dialog" aria-label="播放信息" aria-modal="false" id="ov-info">
      <header className="ov-info__head">
        <div className="ov-info__titles">
          <h2 className="ov-info__title">播放信息</h2>
          <span className="ov-info__hint">按 Tab 或 Esc 关闭 · 每 0.8 秒刷新</span>
        </div>
        <IconButton label="关闭播放信息" onClick={onClose}>
          <X size={18} aria-hidden="true" />
        </IconButton>
      </header>

      <div className="ov-info__body">
        {errorCode !== null && mediaInfo === null ? (
          <p className="ov-info__error" role="alert">
            读取媒体信息失败（{errorCode}），正在自动重试…
          </p>
        ) : null}
        {mediaInfo === null && errorCode === null ? (
          <p className="ov-info__loading" role="status">
            正在读取媒体信息…
          </p>
        ) : null}

        <div className="ov-info__grid">
          <div className="ov-info__section">
            <h3 className="ov-info__section-title">文件</h3>
            <Row label="片名" value={title || '—'} />
            <Row label="文件名" value={mediaInfo?.filename ?? '—'} />
            <Row label="容器格式" value={mediaInfo?.fileFormat ?? '—'} />
            <Row label="文件大小" value={mediaInfo?.fileSizeBytes != null ? formatBytes(mediaInfo.fileSizeBytes) : '—'} />
            <Row label="总时长" value={durationMs !== null ? `${formatTimecode(durationMs)}（${formatDuration(durationMs)}）` : '—'} />
            <Row label="平均码率" value={formatBitrate(mediaInfo?.overallBitrateBps)} />
          </div>

          <div className="ov-info__section">
            <h3 className="ov-info__section-title">视频</h3>
            <Row label="视频编码" value={video?.codec ?? '—'} />
            <Row label="解码像素格式" value={video?.pixelFormat ?? '—'} />
            {video?.surfaceFormat ? <Row label="硬解表面格式" value={video.surfaceFormat} /> : null}
            <Row label="分辨率" value={resolution(video?.width ?? null, video?.height ?? null)} />
            <Row label="显示尺寸" value={resolution(video?.displayWidth ?? null, video?.displayHeight ?? null)} />
            <Row label="帧率" value={formatFps(video?.fps)} />
            <Row label="容器帧率" value={formatFps(video?.containerFps)} />
            <Row label="视频码率" value={formatBitrate(video?.bitrateBps)} />
            <Row label="宽高比" value={video?.aspectRatio != null ? `${video.aspectRatio.toFixed(2)} : 1` : '—'} />
            <Row label="色彩矩阵 / 范围" value={`${video?.colorMatrix ?? '—'} / ${video?.colorRange ?? '—'}`} />
            <Row label="旋转" value={video?.rotation != null ? `${video.rotation}°` : '—'} />
            <Row label="硬件解码" value={hwdecLabel(video?.hwdec ?? null)} />
          </div>

          <div className="ov-info__section">
            <h3 className="ov-info__section-title">音频</h3>
            <Row label="音频编码" value={audio?.codec ?? '—'} />
            <Row label="采样率" value={formatSampleRate(audio?.samplerateHz)} />
            <Row label="声道" value={formatChannels(audio?.channels)} />
            <Row label="采样格式" value={audio?.sampleFormat ?? '—'} />
            <Row label="音频码率" value={formatBitrate(audio?.bitrateBps)} />
            <Row label="输出设备" value={audio?.outputDevice ?? '—'} />
            <Row
              label="音量"
              value={snapshot ? `${Math.round(snapshot.volume)}%${snapshot.muted ? '（静音）' : ''}` : '—'}
            />
          </div>

          <div className="ov-info__section">
            <h3 className="ov-info__section-title">播放与渲染</h3>
            <Row label="播放状态" value={snapshot ? playbackStateLabel(snapshot.state) : '未连接'} />
            <Row label="播放位置" value={`${formatTimecode(positionMs)} / ${durationMs !== null ? formatTimecode(durationMs) : '—'}`} />
            <Row label="倍速" value={snapshot ? formatSpeed(snapshot.speed) : '—'} />
            <Row label="画面模式" value={PICTURE_MODE_LABELS[pictureMode] ?? pictureMode} />
            <Row label="画面缩放" value={`${Math.round(zoomPercent)}%`} />
            <Row label="全屏" value={boolLabel(snapshot?.fullscreen)} />
            <Row label="视频输出" value={render?.videoOutput ?? '—'} />
            <Row label="当前硬解" value={hwdecLabel(render?.hwdecCurrent ?? null)} />
            <Row label="显示帧率" value={formatFps(render?.displayFps)} />
            <Row label="显示同步" value={boolLabel(render?.displaySyncActive)} />
            <Row label="丢帧" value={dropFrames(mediaInfo)} />
          </div>

          <div className="ov-info__section">
            <h3 className="ov-info__section-title">缓冲状态</h3>
            <Row label="缓存时长" value={formatMsSeconds(buffer?.cacheDurationMs)} />
            <Row
              label="缓冲进度"
              value={buffer?.bufferingPercent != null ? `${Math.round(buffer.bufferingPercent)}%` : '—'}
            />
            <Row label="因缓冲暂停" value={boolLabel(buffer?.pausedForCache)} />
            <Row label="缓存速度" value={formatByteRate(buffer?.cacheSpeedBps)} />
          </div>

          <div className="ov-info__section">
            <h3 className="ov-info__section-title">轨道与章节</h3>
            <Row label="视频轨" value={String(countOf('video'))} />
            <Row label="音轨" value={String(countOf('audio'))} />
            <Row label="字幕轨" value={String(countOf('subtitle'))} />
            <Row label="章节" value={String(snapshot?.chapters.length ?? 0)} />
            <Row label="采样时间" value={sampledAt} />
          </div>
        </div>
      </div>
    </section>
  );
}
