import { describe, expect, it } from 'vitest';
import {
  DEFAULT_SHORTCUT_MAP,
  PICTURE_MODE_LABELS,
  PICTURE_MODE_ORDER,
  SHORTCUT_ACTIONS,
  actionForToken,
  bindingFromEvent,
  bindingsFromMap,
  canonicalToken,
  keyLabel,
  shortcutsToMap,
} from '../src/features/player/shortcuts';

function keyEvent(init: Partial<KeyboardEvent> & { code: string }): KeyboardEvent {
  return {
    code: init.code,
    key: init.key ?? '',
    ctrlKey: init.ctrlKey ?? false,
    altKey: init.altKey ?? false,
    shiftKey: init.shiftKey ?? false,
    metaKey: init.metaKey ?? false,
    isComposing: init.isComposing ?? false,
    keyCode: init.keyCode ?? 0,
  } as KeyboardEvent;
}

describe('播放器快捷键', () => {
  it('每个动作都有默认绑定', () => {
    for (const action of SHORTCUT_ACTIONS) {
      expect(DEFAULT_SHORTCUT_MAP[action.id]).toBeTruthy();
    }
  });

  it('把事件规范化为令牌', () => {
    expect(bindingFromEvent(keyEvent({ code: 'Space', key: ' ' }))).toBe('Space');
    expect(bindingFromEvent(keyEvent({ code: 'ArrowLeft', key: 'ArrowLeft', shiftKey: true }))).toBe(
      'Shift+ArrowLeft',
    );
    expect(bindingFromEvent(keyEvent({ code: 'KeyM', key: 'm', ctrlKey: true }))).toBe('Ctrl+KeyM');
    expect(bindingFromEvent(keyEvent({ code: 'ShiftLeft', key: 'Shift', shiftKey: true }))).toBeNull();
  });

  it('输入法组合态不产生绑定', () => {
    expect(bindingFromEvent(keyEvent({ code: 'KeyM', key: 'm', isComposing: true }))).toBeNull();
  });

  it('外部令牌规范化与后端一致', () => {
    expect(canonicalToken(' shift + arrowleft ')).toBe('Shift+ArrowLeft');
    expect(canonicalToken('m')).toBe('KeyM');
    expect(canonicalToken('=')).toBe('Equal');
    expect(canonicalToken('')).toBe('');
  });

  it('展示文案可读', () => {
    expect(keyLabel('Space')).toBe('空格');
    expect(keyLabel('Shift+ArrowLeft')).toBe('Shift + ←');
    expect(keyLabel('KeyM')).toBe('M');
    expect(keyLabel('Digit0')).toBe('0');
    expect(keyLabel('NumpadAdd')).toBe('小键盘 +');
    expect(keyLabel('')).toBe('未绑定');
  });

  it('绑定列表与动作表可往返', () => {
    const map = shortcutsToMap([
      { action: 'toggle_pause', key: 'KeyK' },
      { action: 'fullscreen', key: '' },
    ]);
    expect(map.toggle_pause).toBe('KeyK');
    expect(map.fullscreen).toBe('');
    expect(map.mute).toBe('KeyM');
    const list = bindingsFromMap(map);
    expect(list.find((b) => b.action === 'toggle_pause')?.key).toBe('KeyK');
    expect(list.find((b) => b.action === 'fullscreen')?.key).toBe('');
    expect(list.length).toBe(SHORTCUT_ACTIONS.length);
  });

  it('按令牌查找动作', () => {
    const map = shortcutsToMap(undefined);
    expect(actionForToken(map, 'Tab')).toBe('info');
    expect(actionForToken(map, 'KeyF')).toBe('fullscreen');
    expect(actionForToken(map, 'KeyQ')).toBeNull();
  });

  it('画面模式文案完整', () => {
    for (const mode of PICTURE_MODE_ORDER) {
      expect(PICTURE_MODE_LABELS[mode]).toBeTruthy();
    }
  });
});
