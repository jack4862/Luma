import type { ShortcutBinding } from '../../bindings';

/**
 * 播放器快捷键：动作定义、默认绑定、事件 → 令牌规范化与展示文案。
 * 令牌与 Rust 侧 `luma_domain::settings::canonical_shortcut` 保持同一套规则：
 * 修饰键顺序 Ctrl/Alt/Shift/Meta，主键使用 KeyboardEvent.code。
 */

export interface ShortcutActionDef {
  id: string;
  label: string;
  hint: string;
}

export const SHORTCUT_ACTIONS: readonly ShortcutActionDef[] = [
  { id: 'toggle_pause', label: '播放 / 暂停', hint: '切换播放与暂停' },
  { id: 'seek_backward', label: '快退', hint: '按快退步长后退' },
  { id: 'seek_forward', label: '快进', hint: '按快进步长前进' },
  { id: 'seek_backward_large', label: '大幅快退', hint: '按大跨度步长后退' },
  { id: 'seek_forward_large', label: '大幅快进', hint: '按大跨度步长前进' },
  { id: 'volume_up', label: '增大音量', hint: '按音量步进增大' },
  { id: 'volume_down', label: '减小音量', hint: '按音量步进减小' },
  { id: 'mute', label: '静音 / 取消静音', hint: '切换静音状态' },
  { id: 'fullscreen', label: '切换全屏', hint: '进入或退出全屏' },
  { id: 'subtitles', label: '切换字幕', hint: '在字幕轨之间切换' },
  { id: 'info', label: '播放信息面板', hint: '显示 / 隐藏详细播放信息（Tab）' },
  { id: 'cycle_aspect', label: '切换画面模式', hint: '适应 → 铺满 → 拉伸 → 16:9 → 4:3' },
  { id: 'zoom_in', label: '放大画面', hint: '画面缩放 +10%' },
  { id: 'zoom_out', label: '缩小画面', hint: '画面缩放 −10%' },
  { id: 'zoom_reset', label: '重置缩放', hint: '画面缩放回到 100%' },
];

export const DEFAULT_SHORTCUT_MAP: Readonly<Record<string, string>> = {
  toggle_pause: 'Space',
  seek_backward: 'ArrowLeft',
  seek_forward: 'ArrowRight',
  seek_backward_large: 'Shift+ArrowLeft',
  seek_forward_large: 'Shift+ArrowRight',
  volume_up: 'ArrowUp',
  volume_down: 'ArrowDown',
  mute: 'KeyM',
  fullscreen: 'KeyF',
  subtitles: 'KeyC',
  info: 'Tab',
  cycle_aspect: 'KeyZ',
  zoom_in: 'Equal',
  zoom_out: 'Minus',
  zoom_reset: 'Digit0',
};

export const PICTURE_MODE_LABELS: Readonly<Record<string, string>> = {
  fit: '保持比例适应',
  fill: '铺满窗口（裁剪）',
  stretch: '拉伸填充',
  ratio16x9: '强制 16:9',
  ratio4x3: '强制 4:3',
};

export const PICTURE_MODE_ORDER: readonly string[] = ['fit', 'fill', 'stretch', 'ratio16x9', 'ratio4x3'];

const MODIFIER_CODES: ReadonlySet<string> = new Set([
  'ControlLeft',
  'ControlRight',
  'AltLeft',
  'AltRight',
  'ShiftLeft',
  'ShiftRight',
  'MetaLeft',
  'MetaRight',
  'OSLeft',
  'OSRight',
  'CapsLock',
]);

const SPECIAL_LABELS: Readonly<Record<string, string>> = {
  Space: '空格',
  ArrowLeft: '←',
  ArrowRight: '→',
  ArrowUp: '↑',
  ArrowDown: '↓',
  Enter: '回车',
  Escape: 'Esc',
  Backspace: '退格',
  Delete: 'Del',
  Tab: 'Tab',
  Equal: '=',
  Minus: '-',
  Comma: ',',
  Period: '.',
  Slash: '/',
  Backquote: '`',
  BracketLeft: '[',
  BracketRight: ']',
  Semicolon: ';',
  Quote: "'",
  Backslash: '\\',
  NumpadAdd: '小键盘 +',
  NumpadSubtract: '小键盘 -',
  NumpadMultiply: '小键盘 *',
  NumpadDivide: '小键盘 /',
  NumpadEnter: '小键盘回车',
  NumpadDecimal: '小键盘 .',
  PageUp: 'PageUp',
  PageDown: 'PageDown',
  Home: 'Home',
  End: 'End',
};

const MODIFIER_LABELS: Readonly<Record<string, string>> = {
  Ctrl: 'Ctrl',
  Alt: 'Alt',
  Shift: 'Shift',
  Meta: 'Win',
};

/** 把键盘事件规范化为绑定令牌；纯修饰键/输入法组合态返回 null。 */
export function bindingFromEvent(event: KeyboardEvent): string | null {
  if (event.isComposing || event.keyCode === 229) return null;
  const code = event.code;
  if (!code || MODIFIER_CODES.has(code)) return null;
  const parts: string[] = [];
  if (event.ctrlKey) parts.push('Ctrl');
  if (event.altKey) parts.push('Alt');
  if (event.shiftKey) parts.push('Shift');
  if (event.metaKey) parts.push('Meta');
  parts.push(code);
  return parts.join('+');
}

/** 与后端保持一致地规范化外部传入的令牌（用于冲突检测与展示）。 */
export function canonicalToken(raw: string): string {
  const trimmed = raw.trim();
  if (trimmed === '') return '';
  const parts = trimmed
    .split('+')
    .map((part) => part.trim())
    .filter((part) => part.length > 0);
  if (parts.length === 0) return '';
  let ctrl = false;
  let alt = false;
  let shift = false;
  let meta = false;
  for (const part of parts.slice(0, -1)) {
    switch (part.toLowerCase()) {
      case 'ctrl':
      case 'control':
        ctrl = true;
        break;
      case 'alt':
      case 'option':
        alt = true;
        break;
      case 'shift':
        shift = true;
        break;
      case 'meta':
      case 'win':
      case 'super':
      case 'cmd':
      case 'command':
        meta = true;
        break;
      default:
        break;
    }
  }
  let code = parts[parts.length - 1];
  const lower = code.toLowerCase();
  const aliases: Record<string, string> = {
    spacebar: 'Space',
    space: 'Space',
    esc: 'Escape',
    escape: 'Escape',
    return: 'Enter',
    enter: 'Enter',
    del: 'Delete',
    delete: 'Delete',
    backspace: 'Backspace',
    tab: 'Tab',
    plus: 'Equal',
    equal: 'Equal',
    minus: 'Minus',
    '-': 'Minus',
    '=': 'Equal',
    arrowleft: 'ArrowLeft',
    left: 'ArrowLeft',
    arrowright: 'ArrowRight',
    right: 'ArrowRight',
    arrowup: 'ArrowUp',
    up: 'ArrowUp',
    arrowdown: 'ArrowDown',
    down: 'ArrowDown',
    home: 'Home',
    end: 'End',
    pageup: 'PageUp',
    pagedown: 'PageDown',
  };
  const alias = aliases[lower];
  if (alias !== undefined) {
    code = alias;
  } else if (/^key[a-z]$/.test(lower)) {
    code = `Key${lower.slice(3).toUpperCase()}`;
  } else if (/^digit[0-9]$/.test(lower)) {
    code = `Digit${lower.slice(5)}`;
  } else if (/^f([1-9]|1[0-9]|2[0-4])$/.test(lower)) {
    code = lower.toUpperCase();
  } else if (code.length === 1) {
    if (/[a-zA-Z]/.test(code)) code = `Key${code.toUpperCase()}`;
    else if (/[0-9]/.test(code)) code = `Digit${code}`;
    else if (code === ' ') code = 'Space';
  }
  const out: string[] = [];
  if (ctrl) out.push('Ctrl');
  if (alt) out.push('Alt');
  if (shift) out.push('Shift');
  if (meta) out.push('Meta');
  out.push(code);
  return out.join('+');
}

/** 绑定令牌 → 界面展示文案（未绑定显示“未绑定”）。 */
export function keyLabel(token: string): string {
  const normalized = canonicalToken(token);
  if (normalized === '') return '未绑定';
  const parts = normalized.split('+');
  const code = parts[parts.length - 1];
  const mods = parts.slice(0, -1).map((mod) => MODIFIER_LABELS[mod] ?? mod);
  let main: string;
  if (SPECIAL_LABELS[code] !== undefined) {
    main = SPECIAL_LABELS[code];
  } else if (code.startsWith('Key') && code.length === 4) {
    main = code.slice(3);
  } else if (code.startsWith('Digit') && code.length === 6) {
    main = code.slice(5);
  } else if (code.startsWith('Numpad') && code.length === 7) {
    main = `小键盘 ${code.slice(6)}`;
  } else if (/^F\d{1,2}$/.test(code)) {
    main = code;
  } else {
    main = code;
  }
  return [...mods, main].join(' + ');
}

/** 把绑定列表合并进完整动作表（缺失动作回落默认）。 */
export function shortcutsToMap(bindings: readonly ShortcutBinding[] | null | undefined): Record<string, string> {
  const map: Record<string, string> = { ...DEFAULT_SHORTCUT_MAP };
  if (bindings) {
    for (const binding of bindings) {
      if (binding.action in DEFAULT_SHORTCUT_MAP) {
        map[binding.action] = canonicalToken(binding.key);
      }
    }
  }
  return map;
}

/** 完整动作表 → 持久化列表（固定动作顺序）。 */
export function bindingsFromMap(map: Readonly<Record<string, string>>): ShortcutBinding[] {
  return SHORTCUT_ACTIONS.map((action) => ({
    action: action.id,
    key: canonicalToken(map[action.id] ?? ''),
  }));
}

/** 令牌 → 动作 id；未命中返回 null。 */
export function actionForToken(map: Readonly<Record<string, string>>, token: string): string | null {
  for (const action of SHORTCUT_ACTIONS) {
    const bound = map[action.id];
    if (bound !== undefined && bound !== '' && bound === token) return action.id;
  }
  return null;
}

export function actionLabel(actionId: string): string {
  return SHORTCUT_ACTIONS.find((action) => action.id === actionId)?.label ?? actionId;
}
