import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import type { AppSettings, AppSnapshot, ShortcutBinding } from '../../bindings';
import { cx } from '../../shared/cx';
import { formatDateTime, formatSpeed } from '../../shared/format';
import { ipc } from '../../shared/ipc';
import { aiDecisionLabel, aiReasonLabel, videoOutputLabel } from '../../shared/labels';
import { queryKeys } from '../../shared/queryKeys';
import { Badge, Banner, Button, Switch, useNotices } from '../../shared/ui';
import {
  DEFAULT_SHORTCUT_MAP,
  PICTURE_MODE_LABELS,
  PICTURE_MODE_ORDER,
  SHORTCUT_ACTIONS,
  bindingFromEvent,
  bindingsFromMap,
  keyLabel,
  shortcutsToMap,
} from '../player/shortcuts';
import { DiagnosticsPanel } from './DiagnosticsPanel';
import '../../styles/settings.css';

const SPEEDS = [0.5, 0.75, 1, 1.25, 1.5, 2] as const;
const LANGUAGES = ['zh', 'en', 'ja', 'ko'] as const;
const TMDB_LANGUAGES = ['zh-CN', 'en-US', 'ja-JP'] as const;
const METADATA_SOURCES = [
  { value: 'auto', label: '自动（有 TMDB 凭据用 TMDB，否则用免费公开源）' },
  { value: 'tmdb', label: '仅 TMDB（需要 API 凭据）' },
  { value: 'public', label: '仅免费公开源（无需密钥）' },
] as const;
const VIDEO_OUTPUTS = ['auto-safe', 'gpu', 'software'] as const;
const SEEK_SMALL_STEPS = ['5', '10', '15', '30'] as const;
const SEEK_LARGE_STEPS = ['15', '30', '60', '120'] as const;
const VOLUME_STEPS = ['2', '5', '10'] as const;
const AUTO_HIDE_MIN = 1000;
const AUTO_HIDE_MAX = 15000;
const ZOOM_MIN = 50;
const ZOOM_MAX = 200;
const SUB_FONT_MIN = 24;
const SUB_FONT_MAX = 96;
const SUB_POS_MIN = 0;
const SUB_POS_MAX = 100;

function withCurrent(value: string, base: readonly string[]): string[] {
  return base.includes(value) ? [...base] : [value, ...base];
}

interface ShortcutEditorProps {
  bindings: ShortcutBinding[];
  disabled: boolean;
  onChange: (next: ShortcutBinding[]) => void;
  onConflict: (message: string) => void;
}

/** 快捷键编辑器：点击“修改”后按下目标按键即可重新绑定，支持清除与恢复默认。 */
function ShortcutEditor({ bindings, disabled, onChange, onConflict }: ShortcutEditorProps) {
  const map = useMemo(() => shortcutsToMap(bindings), [bindings]);
  const [capturing, setCapturing] = useState<string | null>(null);

  useEffect(() => {
    if (capturing === null) return;
    const onKeyDown = (event: KeyboardEvent) => {
      event.preventDefault();
      event.stopPropagation();
      if (event.key === 'Escape') {
        setCapturing(null);
        return;
      }
      const token = bindingFromEvent(event);
      if (token === null) return;
      const conflict = SHORTCUT_ACTIONS.find((action) => action.id !== capturing && map[action.id] === token);
      if (conflict) {
        onConflict(`按键 ${keyLabel(token)} 已被「${conflict.label}」使用，请换一个按键。`);
        return;
      }
      setCapturing(null);
      onChange(bindingsFromMap({ ...map, [capturing]: token }));
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [capturing, map, onChange, onConflict]);

  useEffect(() => {
    if (disabled && capturing !== null) setCapturing(null);
  }, [disabled, capturing]);

  const clear = (actionId: string) => {
    setCapturing(null);
    onChange(bindingsFromMap({ ...map, [actionId]: '' }));
  };

  const resetAll = () => {
    setCapturing(null);
    onChange(bindingsFromMap(DEFAULT_SHORTCUT_MAP));
  };

  return (
    <div className="shortcuts">
      <div className="shortcuts__head">
        <p className="panel__desc">
          点击“修改”后按下新按键即可完成绑定；捕获时按 Esc 取消。点“清除”表示解绑该动作。
        </p>
        <Button size="sm" variant="ghost" disabled={disabled} onClick={resetAll}>
          恢复默认
        </Button>
      </div>
      <ul className="shortcuts__list">
        {SHORTCUT_ACTIONS.map((action) => {
          const isCapturing = capturing === action.id;
          const token = map[action.id] ?? '';
          return (
            <li
              key={action.id}
              className={cx('shortcut', isCapturing && 'shortcut--capturing')}
              data-shortcut={action.id}
            >
              <div className="shortcut__main">
                <span className="shortcut__label">{action.label}</span>
                <span className="shortcut__hint">{action.hint}</span>
              </div>
              <kbd className="shortcut__key mono">{isCapturing ? '请按下按键…' : keyLabel(token)}</kbd>
              <div className="shortcut__actions">
                <Button
                  size="sm"
                  variant={isCapturing ? 'primary' : 'secondary'}
                  disabled={disabled}
                  onClick={() => setCapturing(isCapturing ? null : action.id)}
                >
                  {isCapturing ? '取消' : '修改'}
                </Button>
                <Button
                  size="sm"
                  variant="ghost"
                  disabled={disabled || token === ''}
                  onClick={() => clear(action.id)}
                >
                  清除
                </Button>
              </div>
            </li>
          );
        })}
      </ul>
    </div>
  );
}

export interface SettingsViewProps {
  active: boolean;
  snapshot: AppSnapshot;
  readOnly: boolean;
  focus: 'diagnostics' | null;
}

export function SettingsView({ active, snapshot, readOnly, focus }: SettingsViewProps) {
  const queryClient = useQueryClient();
  const { showError, showInfo } = useNotices();
  const settings = snapshot.settings;

  const [saving, setSaving] = useState(false);
  const [volume, setVolume] = useState(settings.volume);
  const [zoom, setZoom] = useState(settings.zoomPercent);
  const [subtitleFontSize, setSubtitleFontSize] = useState(settings.subtitleFontSize);
  const [subtitlePosition, setSubtitlePosition] = useState(settings.subtitlePosition);
  const [autoHideMs, setAutoHideMs] = useState(settings.overlayAutoHideMs);
  const [token, setToken] = useState('');
  const [tokenPending, setTokenPending] = useState<'save' | 'clear' | 'test' | null>(null);
  const [rematchPending, setRematchPending] = useState(false);
  const [aiPending, setAiPending] = useState(false);
  const diagnosticsRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    setVolume(settings.volume);
  }, [settings.volume]);
  useEffect(() => {
    setZoom(settings.zoomPercent);
  }, [settings.zoomPercent]);
  useEffect(() => {
    setSubtitleFontSize(settings.subtitleFontSize);
  }, [settings.subtitleFontSize]);
  useEffect(() => {
    setSubtitlePosition(settings.subtitlePosition);
  }, [settings.subtitlePosition]);
  useEffect(() => {
    setAutoHideMs(settings.overlayAutoHideMs);
  }, [settings.overlayAutoHideMs]);

  useEffect(() => {
    if (focus === 'diagnostics') diagnosticsRef.current?.scrollIntoView({ block: 'start' });
  }, [focus]);

  const updateSettings = useCallback(
    async (patch: Partial<AppSettings>) => {
      setSaving(true);
      try {
        const next = await ipc.settingsUpdate({ ...settings, ...patch });
        queryClient.setQueryData<AppSnapshot>(queryKeys.snapshot, (old) =>
          old ? { ...old, settings: next } : old,
        );
        void queryClient.invalidateQueries({ queryKey: queryKeys.snapshot });
      } catch (error) {
        showError(error);
      } finally {
        setSaving(false);
      }
    },
    [queryClient, settings, showError],
  );

  const commitVolume = useCallback(() => {
    if (volume !== settings.volume) void updateSettings({ volume });
  }, [volume, settings.volume, updateSettings]);

  const commitZoom = useCallback(() => {
    if (zoom !== settings.zoomPercent) void updateSettings({ zoomPercent: zoom });
  }, [zoom, settings.zoomPercent, updateSettings]);

  const commitSubtitleFont = useCallback(() => {
    if (subtitleFontSize !== settings.subtitleFontSize) void updateSettings({ subtitleFontSize });
  }, [subtitleFontSize, settings.subtitleFontSize, updateSettings]);

  const commitSubtitlePosition = useCallback(() => {
    if (subtitlePosition !== settings.subtitlePosition) void updateSettings({ subtitlePosition });
  }, [subtitlePosition, settings.subtitlePosition, updateSettings]);

  const commitAutoHide = useCallback(() => {
    if (autoHideMs !== settings.overlayAutoHideMs) void updateSettings({ overlayAutoHideMs: autoHideMs });
  }, [autoHideMs, settings.overlayAutoHideMs, updateSettings]);

  const toggleAi = useCallback(async () => {
    setAiPending(true);
    try {
      const status = await ipc.aiSetEnabled(!snapshot.ai.enabled);
      await queryClient.invalidateQueries({ queryKey: ['snapshot'] });
      if (status.enabled) {
        showInfo(
          '已启用 AI',
          `当前状态：${aiDecisionLabel(status.decision)}（${aiReasonLabel(status.reason)}）`,
        );
      } else {
        showInfo('已暂停 AI');
      }
    } catch (error) {
      showError(error);
    } finally {
      setAiPending(false);
    }
  }, [queryClient, showError, showInfo, snapshot.ai.enabled]);

  const runTokenAction = useCallback(
    async (action: 'save' | 'clear' | 'test') => {
      setTokenPending(action);
      try {
        if (action === 'save') {
          await ipc.tmdbSetToken(token);
          setToken('');
          showInfo(
            '凭据已保存',
            '凭据只保存在系统凭据管理器中，不会回显；如在线元数据已启用，将自动重新匹配未识别作品。',
          );
        } else if (action === 'clear') {
          await ipc.tmdbClearToken();
          showInfo('凭据已清除', '如在线元数据已启用，将按当前来源自动重新匹配未识别作品。');
        } else {
          await ipc.tmdbTest();
          showInfo('连接正常');
        }
        await queryClient.invalidateQueries({ queryKey: ['snapshot'] });
      } catch (error) {
        showError(error);
      } finally {
        setTokenPending(null);
      }
    },
    [queryClient, showError, showInfo, token],
  );

  const runRematch = useCallback(async () => {
    setRematchPending(true);
    try {
      const count = await ipc.rematchUnmatched();
      if (count > 0) {
        showInfo(
          '已开始重新匹配',
          `已为 ${count} 个未识别作品加入匹配任务，完成后会自动显示详情与图片。`,
        );
      } else {
        showInfo('没有需要重新匹配的作品', '当前没有未识别作品，或在线元数据未启用。');
      }
      await queryClient.invalidateQueries({ queryKey: ['snapshot'] });
    } catch (error) {
      showError(error);
    } finally {
      setRematchPending(false);
    }
  }, [queryClient, showError, showInfo]);

  const tmdbAvailable = snapshot.flags.tmdbEnabled;
  const disabled = readOnly || saving;

  return (
    <div className="settings">
      <header className="settings__head">
        <h1 className="settings__title">设置</h1>
        <p className="settings__sub">版本 {snapshot.appVersion}</p>
      </header>

      {readOnly ? (
        <Banner
          tone="ember"
          title="数据库处于只读模式"
          description="当前只能浏览和播放，设置无法保存。"
        />
      ) : null}

      <section className="panel" aria-label="播放与画面设置">
        <h2 className="panel__title">播放与画面</h2>
        <div className="settings__row">
          <label className="settings__label" htmlFor="settings-volume">
            默认音量
          </label>
          <input
            id="settings-volume"
            className="settings__range"
            type="range"
            min={0}
            max={100}
            step={1}
            value={Math.round(volume)}
            disabled={disabled}
            onChange={(event) => setVolume(Number(event.target.value))}
            onPointerUp={commitVolume}
            onKeyUp={commitVolume}
          />
          <span className="settings__value mono">{Math.round(volume)}%</span>
        </div>

        <Switch
          label="默认静音"
          description="启动播放时保持静音。"
          checked={settings.muted}
          disabled={disabled}
          onChange={(checked) => void updateSettings({ muted: checked })}
        />

        <label className="settings__row">
          <span className="settings__label">默认倍速</span>
          <select
            className="select"
            value={String(settings.speed)}
            disabled={disabled}
            onChange={(event) => void updateSettings({ speed: Number(event.target.value) })}
          >
            {withCurrent(String(settings.speed), SPEEDS.map(String)).map((value) => (
              <option key={value} value={value}>
                {formatSpeed(Number(value))}
              </option>
            ))}
          </select>
        </label>

        <label className="settings__row">
          <span className="settings__label">字幕语言</span>
          <select
            className="select"
            value={settings.subtitleLanguage}
            disabled={disabled}
            onChange={(event) => void updateSettings({ subtitleLanguage: event.target.value })}
          >
            {withCurrent(settings.subtitleLanguage, LANGUAGES).map((value) => (
              <option key={value} value={value}>
                {value}
              </option>
            ))}
          </select>
        </label>

        <label className="settings__row">
          <span className="settings__label">首选音轨语言</span>
          <select
            className="select"
            value={settings.preferredAudioLanguage}
            disabled={disabled}
            onChange={(event) => void updateSettings({ preferredAudioLanguage: event.target.value })}
          >
            {withCurrent(settings.preferredAudioLanguage, LANGUAGES).map((value) => (
              <option key={value} value={value}>
                {value}
              </option>
            ))}
          </select>
        </label>

        <label className="settings__row">
          <span className="settings__label">渲染方式</span>
          <select
            className="select"
            value={settings.videoOutput}
            disabled={disabled}
            onChange={(event) => void updateSettings({ videoOutput: event.target.value })}
          >
            {withCurrent(settings.videoOutput, VIDEO_OUTPUTS).map((value) => (
              <option key={value} value={value}>
                {videoOutputLabel(value)}
              </option>
            ))}
          </select>
        </label>
        <p className="panel__desc">渲染方式在下次启动播放时生效；显卡初始化失败时可改为软件渲染。</p>

        <label className="settings__row">
          <span className="settings__label">默认画面模式</span>
          <select
            className="select"
            value={settings.pictureMode}
            disabled={disabled}
            onChange={(event) => void updateSettings({ pictureMode: event.target.value })}
          >
            {withCurrent(settings.pictureMode, PICTURE_MODE_ORDER).map((value) => (
              <option key={value} value={value}>
                {PICTURE_MODE_LABELS[value] ?? value}
              </option>
            ))}
          </select>
        </label>

        <div className="settings__row">
          <label className="settings__label" htmlFor="settings-zoom">
            画面缩放
          </label>
          <input
            id="settings-zoom"
            className="settings__range"
            type="range"
            min={ZOOM_MIN}
            max={ZOOM_MAX}
            step={5}
            value={zoom}
            disabled={disabled}
            onChange={(event) => setZoom(Number(event.target.value))}
            onPointerUp={commitZoom}
            onKeyUp={commitZoom}
          />
          <span className="settings__value mono">{zoom}%</span>
        </div>

        <div className="settings__row">
          <label className="settings__label" htmlFor="settings-sub-font">
            字幕字号
          </label>
          <input
            id="settings-sub-font"
            className="settings__range"
            type="range"
            min={SUB_FONT_MIN}
            max={SUB_FONT_MAX}
            step={1}
            value={subtitleFontSize}
            disabled={disabled}
            onChange={(event) => setSubtitleFontSize(Number(event.target.value))}
            onPointerUp={commitSubtitleFont}
            onKeyUp={commitSubtitleFont}
          />
          <span className="settings__value mono">{subtitleFontSize}px</span>
        </div>

        <div className="settings__row">
          <label className="settings__label" htmlFor="settings-sub-pos">
            字幕位置
          </label>
          <input
            id="settings-sub-pos"
            className="settings__range"
            type="range"
            min={SUB_POS_MIN}
            max={SUB_POS_MAX}
            step={1}
            value={subtitlePosition}
            disabled={disabled}
            onChange={(event) => setSubtitlePosition(Number(event.target.value))}
            onPointerUp={commitSubtitlePosition}
            onKeyUp={commitSubtitlePosition}
          />
          <span className="settings__value mono">{subtitlePosition}%</span>
        </div>
        <p className="panel__desc">画面模式、缩放与字幕样式会立即作用于当前播放，并作为下次播放的默认值。</p>

        <label className="settings__row">
          <span className="settings__label">快退 / 快进步长</span>
          <select
            className="select"
            value={String(settings.seekSmallSeconds)}
            disabled={disabled}
            onChange={(event) => void updateSettings({ seekSmallSeconds: Number(event.target.value) })}
          >
            {withCurrent(String(settings.seekSmallSeconds), [...SEEK_SMALL_STEPS]).map((value) => (
              <option key={value} value={value}>
                {value} 秒
              </option>
            ))}
          </select>
        </label>

        <label className="settings__row">
          <span className="settings__label">大幅快退 / 快进步长</span>
          <select
            className="select"
            value={String(settings.seekLargeSeconds)}
            disabled={disabled}
            onChange={(event) => void updateSettings({ seekLargeSeconds: Number(event.target.value) })}
          >
            {withCurrent(String(settings.seekLargeSeconds), [...SEEK_LARGE_STEPS]).map((value) => (
              <option key={value} value={value}>
                {value} 秒
              </option>
            ))}
          </select>
        </label>

        <label className="settings__row">
          <span className="settings__label">音量步进</span>
          <select
            className="select"
            value={String(settings.volumeStep)}
            disabled={disabled}
            onChange={(event) => void updateSettings({ volumeStep: Number(event.target.value) })}
          >
            {withCurrent(String(settings.volumeStep), [...VOLUME_STEPS]).map((value) => (
              <option key={value} value={value}>
                {value}%
              </option>
            ))}
          </select>
        </label>
      </section>

      <section className="panel" aria-label="播放器界面设置">
        <h2 className="panel__title">播放器界面</h2>
        <div className="settings__row">
          <label className="settings__label" htmlFor="settings-autohide">
            控制层自动隐藏延迟
          </label>
          <input
            id="settings-autohide"
            className="settings__range"
            type="range"
            min={AUTO_HIDE_MIN}
            max={AUTO_HIDE_MAX}
            step={500}
            value={autoHideMs}
            disabled={disabled}
            onChange={(event) => setAutoHideMs(Number(event.target.value))}
            onPointerUp={commitAutoHide}
            onKeyUp={commitAutoHide}
          />
          <span className="settings__value mono">{(autoHideMs / 1000).toFixed(1)}s</span>
        </div>

        <label className="settings__row">
          <span className="settings__label">进度时间显示</span>
          <select
            className="select"
            value={settings.overlayTimeMode}
            disabled={disabled}
            onChange={(event) => void updateSettings({ overlayTimeMode: event.target.value })}
          >
            <option value="total">已播 / 总时长</option>
            <option value="remaining">已播 / 剩余时间</option>
          </select>
        </label>
        <p className="panel__desc">自动隐藏延迟与时间显示方式在控制层打开期间即时生效。</p>
      </section>

      <section className="panel" aria-label="默认行为设置">
        <h2 className="panel__title">默认行为</h2>
        <label className="settings__row">
          <span className="settings__label">起播位置</span>
          <select
            className="select"
            value={settings.resumeMode}
            disabled={disabled}
            onChange={(event) => void updateSettings({ resumeMode: event.target.value })}
          >
            <option value="resume">续播上次位置</option>
            <option value="restart">总是从头播放</option>
          </select>
        </label>

        <Switch
          label="全屏时按 Esc 直接退出全屏"
          description="关闭后，Esc 先隐藏控制层，再按一次退出全屏。"
          checked={settings.fullscreenEscExits}
          disabled={disabled}
          onChange={(checked) => void updateSettings({ fullscreenEscExits: checked })}
        />

        <label className="settings__row">
          <span className="settings__label">单击画面</span>
          <select
            className="select"
            value={settings.clickAction}
            disabled={disabled}
            onChange={(event) => void updateSettings({ clickAction: event.target.value })}
          >
            <option value="toggle_pause">播放 / 暂停</option>
            <option value="none">无操作</option>
          </select>
        </label>

        <label className="settings__row">
          <span className="settings__label">双击画面</span>
          <select
            className="select"
            value={settings.doubleClickAction}
            disabled={disabled}
            onChange={(event) => void updateSettings({ doubleClickAction: event.target.value })}
          >
            <option value="fullscreen">切换全屏</option>
            <option value="toggle_pause">播放 / 暂停</option>
            <option value="none">无操作</option>
          </select>
        </label>

        <Switch
          label="起播时显示播放信息面板"
          description="打开播放时自动展开 Tab 播放信息（编码、分辨率、码率、帧率、缓冲状态等）。"
          checked={settings.showInfoOnStart}
          disabled={disabled}
          onChange={(checked) => void updateSettings({ showInfoOnStart: checked })}
        />
      </section>

      <section className="panel" aria-label="快捷键设置">
        <h2 className="panel__title">快捷键</h2>
        <ShortcutEditor
          bindings={settings.shortcuts}
          disabled={disabled}
          onChange={(next) => void updateSettings({ shortcuts: next })}
          onConflict={(message) => showInfo('按键冲突', message)}
        />
      </section>

      <section className="panel">
        <h2 className="panel__title">元数据（TMDB / 免费公开源）</h2>
        {tmdbAvailable ? (
          <>
            <div className="settings__row">
              <span className="settings__label">当前数据源</span>
              <Badge tone={snapshot.tmdb.configured ? 'sea' : 'neutral'} dot={snapshot.tmdb.configured}>
                {snapshot.tmdb.configured ? snapshot.tmdb.providerLabel : '未启用'}
              </Badge>
            </div>

            {snapshot.tmdb.circuitOpen ? (
              <Banner
                tone="brass"
                title="元数据服务暂时不可用"
                description={`将在 ${formatDateTime(snapshot.tmdb.retryAtMs)} 重试；本地媒体库仍可浏览和播放。`}
              />
            ) : null}
            {snapshot.tmdb.lastError ? (
              <p className="panel__desc">最近一次错误：{snapshot.tmdb.lastError}</p>
            ) : null}

            <label className="settings__row">
              <span className="settings__label">元数据来源</span>
              <select
                className="select"
                value={settings.metadataSource}
                disabled={disabled || !settings.tmdbEnabled}
                onChange={(event) => void updateSettings({ metadataSource: event.target.value })}
              >
                {withCurrent(
                  settings.metadataSource,
                  METADATA_SOURCES.map((item) => item.value),
                ).map((value) => (
                  <option key={value} value={value}>
                    {METADATA_SOURCES.find((item) => item.value === value)?.label ?? value}
                  </option>
                ))}
              </select>
            </label>

            <Switch
              label="启用在线元数据"
              description="关闭后不再请求 TMDB 或免费公开源，已有条目保留。"
              checked={settings.tmdbEnabled}
              disabled={disabled}
              onChange={(checked) => void updateSettings({ tmdbEnabled: checked })}
            />

            <p className="panel__desc">
              免费公开源无需申请 API Key：电影/剧集检索、详情与海报背景来自 Cinemeta 公开接口，剧集检索失败时自动回退
              TVmaze；返回英文元数据。公开接口没有服务等级保证，如需中文元数据或更完整信息，可填写 TMDB
              凭据并将来源设为“自动”或“仅
              TMDB”。
            </p>

            <label className="settings__row">
              <span className="settings__label">元数据语言（TMDB）</span>
              <select
                className="select"
                value={settings.tmdbLanguage}
                disabled={disabled || !settings.tmdbEnabled}
                onChange={(event) => void updateSettings({ tmdbLanguage: event.target.value })}
              >
                {withCurrent(settings.tmdbLanguage, TMDB_LANGUAGES).map((value) => (
                  <option key={value} value={value}>
                    {value}
                  </option>
                ))}
              </select>
            </label>

            <div className="settings__row">
              <span className="settings__label">TMDB 凭据状态</span>
              <Badge
                tone={snapshot.tmdb.tokenConfigured ? 'sea' : 'neutral'}
                dot={snapshot.tmdb.tokenConfigured}
              >
                {snapshot.tmdb.tokenConfigured ? '已保存' : '未保存'}
              </Badge>
            </div>

            <label className="field">
              <span className="field__label">TMDB 凭据（v3 API Key 或 v4 Read Access Token，可选）</span>
              <input
                className="input"
                type="password"
                autoComplete="off"
                spellCheck={false}
                value={token}
                placeholder={snapshot.tmdb.tokenConfigured ? '已配置，留空则保持不变' : '粘贴凭据（可留空，直接使用免费公开源）'}
                disabled={readOnly}
                onChange={(event) => setToken(event.target.value)}
              />
              <span className="field__hint">凭据只写入系统凭据管理器，保存后不会回显。</span>
            </label>

            <div className="settings__actions">
              <Button
                size="sm"
                variant="primary"
                disabled={readOnly || token.trim().length === 0}
                loading={tokenPending === 'save'}
                onClick={() => void runTokenAction('save')}
              >
                保存凭据
              </Button>
              <Button
                size="sm"
                disabled={readOnly || !snapshot.tmdb.configured}
                loading={tokenPending === 'test'}
                onClick={() => void runTokenAction('test')}
              >
                测试连接
              </Button>
              <Button
                size="sm"
                variant="ghost"
                disabled={readOnly || !snapshot.tmdb.tokenConfigured}
                loading={tokenPending === 'clear'}
                onClick={() => void runTokenAction('clear')}
              >
                清除凭据
              </Button>
              <Button
                size="sm"
                disabled={readOnly || !snapshot.tmdb.configured}
                loading={rematchPending}
                onClick={() => void runRematch()}
              >
                重新匹配未识别作品
              </Button>
            </div>
          </>
        ) : (
          <p className="panel__desc">此版本没有启用外部元数据，匹配与海报功能不可用。</p>
        )}
        <p className="panel__desc">
          本产品使用 TMDB API，但未获 TMDB 认可或认证。This product uses the TMDB API but is not
          endorsed or certified by TMDB.
        </p>
        <p className="panel__desc">
          免费公开源声明：剧集数据由 TVmaze（tvmaze.com）提供；电影/剧集元数据与图片由 Cinemeta（Stremio
          公开接口）提供。公开接口由第三方维护，可用性与字段可能变化，且不提供 SLA。
        </p>
      </section>

      <section className="panel">
        <h2 className="panel__title">AI 与隐私</h2>
        {snapshot.flags.aiEnrichment ? (
          <>
            <Switch
              label="启用 AI"
              description="字幕片段索引与语义检索；仅在空闲时运行，播放期间自动暂停。"
              checked={snapshot.ai.enabled}
              disabled={readOnly || aiPending}
              onChange={() => void toggleAi()}
            />
            <div className="kv">
              <span className="kv__key">运行时</span>
              <span className="kv__val">{snapshot.ai.runtimeAvailable ? '可用' : '此设备暂不可用'}</span>
              <span className="kv__key">当前状态</span>
              <span className="kv__val">
                {aiDecisionLabel(snapshot.ai.decision)}（{aiReasonLabel(snapshot.ai.reason)}）
              </span>
              <span className="kv__key">已索引</span>
              <span className="kv__val mono">
                {snapshot.ai.indexedItems} 部作品 · {snapshot.ai.chunkCount} 个片段
              </span>
              <span className="kv__key">模型</span>
              <span className="kv__val mono">{snapshot.ai.modelId ?? '—'}</span>
            </div>
            <p className="panel__desc">
              不上传字幕、帧、向量或查询；嵌入向量只在本地库。加速组件的下载由系统更新管理，与“是否启用 AI”分开控制。
            </p>
          </>
        ) : (
          <p className="panel__desc">此版本没有启用 AI 功能。</p>
        )}

        <Switch
          label="发送匿名使用统计"
          description="默认关闭。开启后只发送不含片名、路径与播放内容的计数，可随时关闭。"
          checked={settings.telemetryEnabled}
          disabled={disabled}
          onChange={(checked) => void updateSettings({ telemetryEnabled: checked })}
        />
      </section>

      <section className="panel">
        <h2 className="panel__title">更新</h2>
        {snapshot.flags.autoUpdate ? (
          <Switch
            label="自动更新"
            description="有新版本时自动下载并提示安装。"
            checked={settings.autoUpdateEnabled}
            disabled={disabled}
            onChange={(checked) => void updateSettings({ autoUpdateEnabled: checked })}
          />
        ) : (
          <p className="panel__desc">此版本没有包含自动更新。当前版本 {snapshot.appVersion} 仍可正常使用。</p>
        )}
      </section>

      <div className="settings__diagnostics" ref={diagnosticsRef}>
        <DiagnosticsPanel active={active} />
      </div>
    </div>
  );
}
