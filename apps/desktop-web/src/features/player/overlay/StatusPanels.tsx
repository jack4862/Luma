import { ArrowLeft, LoaderCircle, RotateCcw, TriangleAlert } from 'lucide-react';
import { Button, Poster } from '../../../shared/ui';
import { formatTimecode } from '../../../shared/format';

export interface FirstFramePanelProps {
  title: string;
  imageBaseUrl: string;
  posterKey: string | null;
  dominantColor: string | null;
  /** 连续 3 s 无首帧后才给出取消与诊断入口。 */
  slow: boolean;
  onCancel: () => void;
  onDiagnostics: () => void;
}

/** 首帧前：封面/主色 + “正在打开”，不把缓冲变成无限 spinner。 */
export function FirstFramePanel({
  title,
  imageBaseUrl,
  posterKey,
  dominantColor,
  slow,
  onCancel,
  onDiagnostics,
}: FirstFramePanelProps) {
  return (
    <div className="ov-panel" role="status">
      <div className="ov-panel__card">
        <Poster
          className="ov-panel__poster"
          imageBaseUrl={imageBaseUrl}
          posterKey={posterKey}
          title={title}
          dominantColor={dominantColor}
        />
        <div className="ov-panel__body">
          <p className="ov-panel__title">正在打开</p>
          <p className="ov-panel__desc">{title}</p>
          {slow ? (
            <>
              <p className="ov-panel__hint">首帧比平时慢，可以取消或查看播放链路。</p>
              <div className="ov-panel__actions">
                <Button variant="secondary" size="sm" onClick={onCancel}>
                  取消
                </Button>
                <Button variant="ghost" size="sm" onClick={onDiagnostics}>
                  查看诊断
                </Button>
              </div>
            </>
          ) : null}
        </div>
      </div>
    </div>
  );
}

export interface CrashPanelProps {
  /** true = 正在自动恢复（最多 2 次）；false = 已停止自动恢复的终态。 */
  recovering: boolean;
  lastPositionMs: number;
  onRetry: () => void;
  onDiagnostics: () => void;
  onBack: () => void;
}

/** mpv 崩溃：恢复中给出非终态提示；恢复失败后保留会话与最后位置，给出三个动作。 */
export function CrashPanel({
  recovering,
  lastPositionMs,
  onRetry,
  onDiagnostics,
  onBack,
}: CrashPanelProps) {
  if (recovering) {
    return (
      <div className="ov-panel" role="status" aria-live="polite">
        <div className="ov-panel__card ov-panel__card--wide">
          <span className="ov-panel__icon ov-panel__icon--spin" aria-hidden="true">
            <LoaderCircle className="spin" size={20} />
          </span>
          <div className="ov-panel__body">
            <p className="ov-panel__title">正在自动恢复播放器</p>
            <p className="ov-panel__desc">
              保留位置 {formatTimecode(lastPositionMs)}，正在重新启动播放器，请稍候…
            </p>
            <div className="ov-panel__actions">
              <Button
                variant="ghost"
                size="sm"
                icon={<ArrowLeft size={16} aria-hidden="true" />}
                onClick={onBack}
              >
                返回媒体库
              </Button>
            </div>
          </div>
        </div>
      </div>
    );
  }

  return (
    <div className="ov-panel ov-panel--risk" role="alert">
      <div className="ov-panel__card ov-panel__card--wide">
        <span className="ov-panel__icon" aria-hidden="true">
          <TriangleAlert size={20} />
        </span>
        <div className="ov-panel__body">
          <p className="ov-panel__title">播放器已中断</p>
          <p className="ov-panel__desc">
            已尝试自动恢复，最后位置 {formatTimecode(lastPositionMs)}。观看进度已保留。
          </p>
          <div className="ov-panel__actions">
            <Button
              variant="primary"
              size="sm"
              icon={<RotateCcw size={16} aria-hidden="true" />}
              onClick={onRetry}
            >
              从断点重试
            </Button>
            <Button variant="secondary" size="sm" onClick={onDiagnostics}>
              查看诊断
            </Button>
            <Button
              variant="ghost"
              size="sm"
              icon={<ArrowLeft size={16} aria-hidden="true" />}
              onClick={onBack}
            >
              返回媒体库
            </Button>
          </div>
        </div>
      </div>
    </div>
  );
}

export interface EndedPanelProps {
  reasonLabel: string;
  onReplay: () => void;
  onBack: () => void;
}

/** 播放结束：重播或返回媒体库。 */
export function EndedPanel({ reasonLabel, onReplay, onBack }: EndedPanelProps) {
  return (
    <div className="ov-panel" role="status">
      <div className="ov-panel__card ov-panel__card--wide">
        <div className="ov-panel__body">
          <p className="ov-panel__title">{reasonLabel}</p>
          <p className="ov-panel__hint">按空格或点击“重播”从头开始；也可以拖动进度条回到任意位置。</p>
          <div className="ov-panel__actions">
            <Button
              variant="primary"
              size="sm"
              icon={<RotateCcw size={16} aria-hidden="true" />}
              onClick={onReplay}
            >
              重播
            </Button>
            <Button
              variant="ghost"
              size="sm"
              icon={<ArrowLeft size={16} aria-hidden="true" />}
              onClick={onBack}
            >
              返回媒体库
            </Button>
          </div>
        </div>
      </div>
    </div>
  );
}
