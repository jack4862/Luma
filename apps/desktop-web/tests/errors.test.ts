import { describe, expect, it } from 'vitest';
import type { AppError } from '../src/bindings';
import {
  ERROR_CODES,
  LumaError,
  asLumaError,
  isAppError,
  isErrorCode,
  isLumaError,
  presentError,
  toAppError,
} from '../src/shared/errors';

const valid: AppError = {
  code: 'MEDIA_NOT_FOUND',
  message: '找不到媒体文件',
  retryable: true,
  correlationId: 'corr-1',
};

describe('toAppError', () => {
  it('合法 AppError 原样归一化', () => {
    expect(toAppError(valid)).toEqual(valid);
  });

  it('缺省字段补默认值', () => {
    const normalized = toAppError({ code: 'TIMEOUT', message: '超时' });
    expect(normalized.retryable).toBe(false);
    expect(normalized.correlationId).toBe('');
  });

  it('形状不合法时落到 INTERNAL，不透传未知文本', () => {
    expect(toAppError(new Error('sql: SELECT * FROM media_items')).code).toBe('INTERNAL');
    expect(toAppError('boom').message).toBe('应用内部错误');
    expect(toAppError(null).code).toBe('INTERNAL');
    expect(toAppError({ code: 'NOT_A_CODE', message: 'x' }).code).toBe('INTERNAL');
    expect(toAppError({ code: 'TIMEOUT' }).code).toBe('INTERNAL');
  });
});

describe('错误码判定', () => {
  it('只接受契约内的错误码', () => {
    expect(isErrorCode('MPV_CRASHED')).toBe(true);
    expect(isErrorCode('mpv_crashed')).toBe(false);
    expect(isErrorCode(42)).toBe(false);
  });

  it('isAppError 要求 code 与 message', () => {
    expect(isAppError(valid)).toBe(true);
    expect(isAppError({ code: 'TIMEOUT' })).toBe(false);
    expect(isAppError({ message: 'x' })).toBe(false);
  });
});

describe('LumaError', () => {
  it('携带稳定错误码与关联编号', () => {
    const error = new LumaError(valid);
    expect(error.code).toBe('MEDIA_NOT_FOUND');
    expect(error.retryable).toBe(true);
    expect(error.correlationId).toBe('corr-1');
    expect(error.message).toBe('找不到媒体文件');
  });

  it('asLumaError 收敛任意值', () => {
    const error = new LumaError(valid);
    expect(asLumaError(error)).toBe(error);
    expect(isLumaError(asLumaError('boom'))).toBe(true);
    expect(asLumaError('boom').code).toBe('INTERNAL');
  });
});

describe('presentError', () => {
  it('每个错误码都有面向用户的结论', () => {
    for (const code of ERROR_CODES) {
      const presentation = presentError(code);
      expect(presentation.title.length).toBeGreaterThan(0);
      expect(presentation.hint.length).toBeGreaterThan(0);
      if (presentation.action !== 'none') {
        expect(presentation.actionLabel.length).toBeGreaterThan(0);
      }
    }
  });

  it('按码分支而不是解析消息文本', () => {
    expect(presentError('MEDIA_NOT_FOUND').action).toBe('sources');
    expect(presentError('DB_READ_ONLY').action).toBe('diagnostics');
    expect(presentError('PLAYBACK_CONFLICT').action).toBe('none');
  });
});
