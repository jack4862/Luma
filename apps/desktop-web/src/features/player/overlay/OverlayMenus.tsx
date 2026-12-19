import type { TrackInfo } from '../../../bindings';
import { Menu, MenuItem } from '../../../shared/ui';
import { PICTURE_MODE_LABELS, PICTURE_MODE_ORDER } from '../shortcuts';
import { trackDetail, trackLabel, tracksOfKind } from '../tracks';

export type OverlayMenuKind = 'subtitle' | 'audio' | 'speed' | 'volume' | 'picture';

export const SPEED_OPTIONS: readonly number[] = [0.5, 0.75, 1, 1.25, 1.5, 1.75, 2];
export const ZOOM_MIN = 50;
export const ZOOM_MAX = 200;
export const ZOOM_STEP = 5;

export interface OverlayMenusProps {
  openMenu: OverlayMenuKind | null;
  onClose: () => void;
  tracks: TrackInfo[];
  speed: number;
  volume: number;
  muted: boolean;
  pictureMode: string;
  zoomPercent: number;
  onSelectTrack: (kind: 'subtitle' | 'audio', trackId: number | null) => void;
  onSelectSpeed: (speed: number) => void;
  onVolumeChange: (volume: number) => void;
  onToggleMute: () => void;
  onSelectPictureMode: (mode: string) => void;
  onZoomChange: (zoomPercent: number) => void;
  onZoomReset: () => void;
}

/** 字幕 / 音轨 / 倍速 / 音量 / 画面菜单：同一时间只开一个。 */
export function OverlayMenus({
  openMenu,
  onClose,
  tracks,
  speed,
  volume,
  muted,
  pictureMode,
  zoomPercent,
  onSelectTrack,
  onSelectSpeed,
  onVolumeChange,
  onToggleMute,
  onSelectPictureMode,
  onZoomChange,
  onZoomReset,
}: OverlayMenusProps) {
  const subtitles = tracksOfKind(tracks, 'subtitle');
  const audio = tracksOfKind(tracks, 'audio');
  const subtitleSelected = subtitles.some((track) => track.selected);
  const audioSelected = audio.some((track) => track.selected);
  const zoom = Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, Math.round(zoomPercent)));

  return (
    <>
      <Menu open={openMenu === 'subtitle'} title="字幕" onClose={onClose} id="ov-menu-subtitle">
        <MenuItem
          selected={!subtitleSelected}
          onSelect={() => {
            onSelectTrack('subtitle', null);
            onClose();
          }}
        >
          关闭字幕
        </MenuItem>
        {subtitles.map((track) => (
          <MenuItem
            key={track.id}
            selected={track.selected}
            description={trackDetail(track)}
            onSelect={() => {
              onSelectTrack('subtitle', track.id);
              onClose();
            }}
          >
            {trackLabel(track)}
          </MenuItem>
        ))}
        {subtitles.length === 0 ? <p className="menu__section">这个文件没有字幕轨。</p> : null}
      </Menu>

      <Menu open={openMenu === 'audio'} title="音轨" onClose={onClose} id="ov-menu-audio">
        {audio.map((track) => (
          <MenuItem
            key={track.id}
            selected={track.selected}
            description={trackDetail(track)}
            onSelect={() => {
              onSelectTrack('audio', track.id);
              onClose();
            }}
          >
            {trackLabel(track)}
          </MenuItem>
        ))}
        {audio.length === 0 ? (
          <p className="menu__section">
            {audioSelected ? '音轨信息尚未同步。' : '这个文件没有可选音轨。'}
          </p>
        ) : null}
      </Menu>

      <Menu open={openMenu === 'speed'} title="倍速" onClose={onClose} id="ov-menu-speed">
        {SPEED_OPTIONS.map((option) => (
          <MenuItem
            key={option}
            selected={Math.abs(option - speed) < 0.01}
            onSelect={() => {
              onSelectSpeed(option);
              onClose();
            }}
          >
            {option.toFixed(option % 1 === 0 ? 1 : 2)}×
          </MenuItem>
        ))}
      </Menu>

      <Menu open={openMenu === 'volume'} title="音量" onClose={onClose} id="ov-menu-volume">
        <div className="ov-volume">
          <input
            className="ov-volume__range"
            type="range"
            min={0}
            max={100}
            step={1}
            value={Math.round(volume)}
            aria-label="音量"
            aria-valuetext={`${Math.round(volume)}%`}
            onChange={(event) => onVolumeChange(Number(event.target.value))}
          />
          <span className="ov-volume__value mono">{Math.round(volume)}%</span>
        </div>
        <MenuItem selected={muted} onSelect={onToggleMute}>
          {muted ? '取消静音' : '静音'}
        </MenuItem>
      </Menu>

      <Menu open={openMenu === 'picture'} title="画面与缩放" onClose={onClose} id="ov-menu-picture">
        <p className="menu__section">显示模式</p>
        {PICTURE_MODE_ORDER.map((mode) => (
          <MenuItem
            key={mode}
            selected={pictureMode === mode}
            onSelect={() => {
              onSelectPictureMode(mode);
              onClose();
            }}
          >
            {PICTURE_MODE_LABELS[mode] ?? mode}
          </MenuItem>
        ))}
        <p className="menu__section">缩放</p>
        <div className="ov-volume ov-zoom">
          <input
            className="ov-volume__range"
            type="range"
            min={ZOOM_MIN}
            max={ZOOM_MAX}
            step={ZOOM_STEP}
            value={zoom}
            aria-label="画面缩放"
            aria-valuetext={`${zoom}%`}
            onChange={(event) => onZoomChange(Number(event.target.value))}
          />
          <span className="ov-volume__value mono">{zoom}%</span>
        </div>
        <div className="ov-zoom__actions">
          <button
            type="button"
            className="menu__item ov-zoom__btn"
            onClick={() => onZoomChange(Math.max(ZOOM_MIN, zoom - 10))}
          >
            −10%
          </button>
          <button
            type="button"
            className="menu__item ov-zoom__btn"
            onClick={() => onZoomChange(Math.min(ZOOM_MAX, zoom + 10))}
          >
            +10%
          </button>
          <button type="button" className="menu__item ov-zoom__btn" onClick={onZoomReset}>
            重置 100%
          </button>
        </div>
        <p className="menu__hint">拉伸 / 铺满 / 缩放即时生效；默认值可在设置中保存。</p>
      </Menu>
    </>
  );
}
