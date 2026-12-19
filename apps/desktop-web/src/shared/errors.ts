import type { AppError, ErrorCode } from '../bindings';

/**
 * 稳定的错误码清单：前端按码分支，绝不解析 message 文本。
 * 与 bindings.ts 的 ErrorCode 联合类型一一对应。
 */
export const ERROR_CODES = [
  'INVALID_ARGUMENT',
  'NOT_FOUND',
  'CONFLICT',
  'UNAUTHORIZED',
  'FORBIDDEN',
  'RATE_LIMITED',
  'TIMEOUT',
  'UNAVAILABLE',
  'STORAGE_FAILURE',
  'INTERNAL',
  'MEDIA_NOT_FOUND',
  'MEDIA_UNSUPPORTED',
  'GPU_INIT_FAILED',
  'AUDIO_DEVICE_FAILED',
  'MPV_IPC_TIMEOUT',
  'MPV_CRASHED',
  'PLAYBACK_CONFLICT',
  'JOB_NOT_RETRYABLE',
  'AI_UNAVAILABLE',
  'AI_POLICY_BLOCKED',
  'PATH_REJECTED',
  'URL_REJECTED',
  'DB_READ_ONLY',
  'MIGRATION_FAILED',
  'CANCELLED',
] as const satisfies readonly ErrorCode[];

const ERROR_CODE_SET: ReadonlySet<string> = new Set<string>(ERROR_CODES);

export function isErrorCode(value: unknown): value is ErrorCode {
  return typeof value === 'string' && ERROR_CODE_SET.has(value);
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null;
}

/** 判断 reject 值是否是契约里的 AppError。 */
export function isAppError(value: unknown): value is AppError {
  return isRecord(value) && isErrorCode(value.code) && typeof value.message === 'string';
}

/**
 * 归一化任意 reject 值为 AppError。
 * 形状不合法时落到 INTERNAL，不把未知文本透给用户。
 */
export function toAppError(value: unknown): AppError {
  if (isAppError(value)) {
    return {
      code: value.code,
      message: value.message,
      retryable: typeof value.retryable === 'boolean' ? value.retryable : false,
      correlationId: typeof value.correlationId === 'string' ? value.correlationId : '',
    };
  }
  return {
    code: 'INTERNAL',
    message: '应用内部错误',
    retryable: false,
    correlationId: '',
  };
}

/** IPC 层抛出的错误类型：携带稳定错误码，供 UI 按码分支。 */
export class LumaError extends Error {
  readonly code: ErrorCode;
  readonly retryable: boolean;
  readonly correlationId: string;

  constructor(app: AppError) {
    super(app.message);
    this.name = 'LumaError';
    this.code = app.code;
    this.retryable = app.retryable;
    this.correlationId = app.correlationId;
  }
}

export function isLumaError(value: unknown): value is LumaError {
  return value instanceof LumaError;
}

/** 把任意 catch 到的值收敛为 LumaError。 */
export function asLumaError(value: unknown): LumaError {
  return isLumaError(value) ? value : new LumaError(toAppError(value));
}

export type ErrorAction =
  | 'none'
  | 'retry'
  | 'settings'
  | 'sources'
  | 'tasks'
  | 'library'
  | 'diagnostics';

export interface ErrorPresentation {
  /** 面向用户的一句话结论。 */
  title: string;
  /** 下一步建议。 */
  hint: string;
  action: ErrorAction;
  actionLabel: string;
}

const PRESENTATIONS: Record<ErrorCode, ErrorPresentation> = {
  INVALID_ARGUMENT: {
    title: '请求参数无效',
    hint: '请检查输入后重试。',
    action: 'none',
    actionLabel: '',
  },
  NOT_FOUND: {
    title: '找不到这项内容',
    hint: '它可能已被移除，刷新媒体库后再试。',
    action: 'library',
    actionLabel: '返回媒体库',
  },
  CONFLICT: {
    title: '操作冲突',
    hint: '另一项操作正在进行，稍后重试。',
    action: 'retry',
    actionLabel: '重试',
  },
  UNAUTHORIZED: {
    title: '凭据无效',
    hint: '请在设置中更新 TMDB 凭据。',
    action: 'settings',
    actionLabel: '打开设置',
  },
  FORBIDDEN: {
    title: '当前窗口不允许该操作',
    hint: '请在主窗口中完成。',
    action: 'none',
    actionLabel: '',
  },
  RATE_LIMITED: {
    title: '请求过于频繁',
    hint: '稍后重试。',
    action: 'retry',
    actionLabel: '重试',
  },
  TIMEOUT: {
    title: '操作超时',
    hint: '请检查网络或系统代理是否可用，稍后重试；也可在元数据设置中改用免费公开源。',
    action: 'retry',
    actionLabel: '重试',
  },
  UNAVAILABLE: {
    title: '服务暂不可用',
    hint: '本地媒体库仍可浏览和播放。',
    action: 'retry',
    actionLabel: '重试',
  },
  STORAGE_FAILURE: {
    title: '本地存储写入失败',
    hint: '请检查磁盘空间与数据目录权限。',
    action: 'diagnostics',
    actionLabel: '查看诊断',
  },
  INTERNAL: {
    title: '应用内部错误',
    hint: '请查看诊断信息并附上关联编号反馈。',
    action: 'diagnostics',
    actionLabel: '查看诊断',
  },
  MEDIA_NOT_FOUND: {
    title: '找不到媒体文件',
    hint: '来源可能离线，或文件已被移动。',
    action: 'sources',
    actionLabel: '查看来源',
  },
  MEDIA_UNSUPPORTED: {
    title: '不支持的编码或容器',
    hint: '换一个版本，或在详情中查看探测信息。',
    action: 'library',
    actionLabel: '返回媒体库',
  },
  GPU_INIT_FAILED: {
    title: '显卡初始化失败',
    hint: '可重试，或在设置中切换渲染方式。',
    action: 'settings',
    actionLabel: '打开设置',
  },
  AUDIO_DEVICE_FAILED: {
    title: '音频设备不可用',
    hint: '检查系统声音设置后重试。',
    action: 'retry',
    actionLabel: '重试',
  },
  MPV_IPC_TIMEOUT: {
    title: '播放器响应超时',
    hint: '重启会话后重试。',
    action: 'retry',
    actionLabel: '重试',
  },
  MPV_CRASHED: {
    title: '播放器进程中断',
    hint: '可从断点重试。',
    action: 'retry',
    actionLabel: '从断点重试',
  },
  PLAYBACK_CONFLICT: {
    title: '正在切换另一部影片',
    hint: '等待切换完成，或先停止当前播放。',
    action: 'none',
    actionLabel: '',
  },
  JOB_NOT_RETRYABLE: {
    title: '该任务当前不可重试',
    hint: '只有失败或已取消的任务可以重试。',
    action: 'tasks',
    actionLabel: '查看任务',
  },
  AI_UNAVAILABLE: {
    title: 'AI 运行时不可用',
    hint: '可在设置中启用或查看原因。',
    action: 'settings',
    actionLabel: '打开设置',
  },
  AI_POLICY_BLOCKED: {
    hint: 'AI 已被策略暂停，例如正在播放或处于全屏。',
    title: 'AI 已暂停',
    action: 'settings',
    actionLabel: '查看原因',
  },
  PATH_REJECTED: {
    title: '该目录不允许添加',
    hint: '请选择普通媒体目录，而不是系统或程序目录。',
    action: 'sources',
    actionLabel: '查看来源',
  },
  URL_REJECTED: {
    title: '链接不在允许名单内',
    hint: '只能打开受信任的外部链接。',
    action: 'none',
    actionLabel: '',
  },
  DB_READ_ONLY: {
    title: '数据库处于只读模式',
    hint: '当前只能浏览和播放，写入操作已停用。',
    action: 'diagnostics',
    actionLabel: '查看诊断',
  },
  MIGRATION_FAILED: {
    title: '数据库迁移失败',
    hint: '请查看诊断信息中的数据目录与备份位置。',
    action: 'diagnostics',
    actionLabel: '查看诊断',
  },
  CANCELLED: {
    title: '操作已取消',
    hint: '没有做出更改。',
    action: 'none',
    actionLabel: '',
  },
};

export function presentError(code: ErrorCode): ErrorPresentation {
  return PRESENTATIONS[code];
}
