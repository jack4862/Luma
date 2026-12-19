import { createContext, useCallback, useContext, useMemo, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import { X } from 'lucide-react';
import { cx } from '../cx';
import { asLumaError, presentError } from '../errors';
import type { ErrorAction } from '../errors';
import { useAnnouncer } from '../hooks/useAnnouncer';
import { Button, IconButton } from './Button';

/**
 * 主窗口通知：错误按稳定错误码呈现（结论 + 下一步 + 关联编号），
 * 成功类提示只给一句话。错误不自动消失，提示 6 s 后自动消失。
 */

export interface Notice {
  id: number;
  tone: 'error' | 'info';
  title: string;
  hint: string;
  correlationId: string;
  action: ErrorAction;
  actionLabel: string;
}

export interface NoticeApi {
  showError: (error: unknown) => void;
  showInfo: (title: string, hint?: string) => void;
  dismiss: (id: number) => void;
}

const NoticeContext = createContext<NoticeApi | null>(null);

export function useNotices(): NoticeApi {
  const api = useContext(NoticeContext);
  if (api === null) throw new Error('useNotices 必须在 NoticeProvider 内使用');
  return api;
}

const NAVIGABLE: ReadonlySet<ErrorAction> = new Set<ErrorAction>([
  'settings',
  'sources',
  'tasks',
  'library',
  'diagnostics',
]);

const INFO_TIMEOUT_MS = 6000;
const MAX_NOTICES = 4;

export interface NoticeProviderProps {
  /** 错误建议动作的跳转回调；`retry` / `none` 不渲染按钮。 */
  onAction?: (action: ErrorAction) => void;
  children: ReactNode;
}

export function NoticeProvider({ onAction, children }: NoticeProviderProps) {
  const [notices, setNotices] = useState<Notice[]>([]);
  const nextId = useRef(1);
  const { message, announce } = useAnnouncer();

  const dismiss = useCallback((id: number) => {
    setNotices((list) => list.filter((item) => item.id !== id));
  }, []);

  const push = useCallback(
    (notice: Omit<Notice, 'id'>) => {
      const id = nextId.current;
      nextId.current += 1;
      setNotices((list) => [...list.slice(-(MAX_NOTICES - 1)), { ...notice, id }]);
      if (notice.tone === 'info') {
        window.setTimeout(() => dismiss(id), INFO_TIMEOUT_MS);
      }
    },
    [dismiss],
  );

  const showError = useCallback(
    (error: unknown) => {
      const luma = asLumaError(error);
      const presentation = presentError(luma.code);
      // 参数校验与策略错误的后端 message 已是面向用户的安全文案（不含路径/凭据/SQL），优先展示具体原因。
      const specificHint =
        (luma.code === 'INVALID_ARGUMENT' || luma.code === 'AI_POLICY_BLOCKED') && luma.message
          ? luma.message
          : presentation.hint;
      push({
        tone: 'error',
        title: presentation.title,
        hint: specificHint,
        correlationId: luma.correlationId,
        action: presentation.action,
        actionLabel: presentation.actionLabel,
      });
      announce(`出错了：${presentation.title}`);
    },
    [push, announce],
  );

  const showInfo = useCallback(
    (title: string, hint = '') => {
      push({ tone: 'info', title, hint, correlationId: '', action: 'none', actionLabel: '' });
      announce(title);
    },
    [push, announce],
  );

  const api = useMemo<NoticeApi>(
    () => ({ showError, showInfo, dismiss }),
    [showError, showInfo, dismiss],
  );

  return (
    <NoticeContext.Provider value={api}>
      {children}
      {notices.length > 0 ? (
        <div className="notices" role="region" aria-label="通知">
          {notices.map((notice) => (
            <div
              key={notice.id}
              className={cx('notice', `notice--${notice.tone}`)}
              role={notice.tone === 'error' ? 'alert' : 'status'}
            >
              <div className="notice__body">
                <p className="notice__title">{notice.title}</p>
                {notice.hint ? <p className="notice__desc">{notice.hint}</p> : null}
                {notice.correlationId ? (
                  <p className="notice__id mono">关联编号 {notice.correlationId}</p>
                ) : null}
              </div>
              <div className="notice__actions">
                {onAction && NAVIGABLE.has(notice.action) ? (
                  <Button
                    size="sm"
                    variant="secondary"
                    onClick={() => {
                      onAction(notice.action);
                      dismiss(notice.id);
                    }}
                  >
                    {notice.actionLabel}
                  </Button>
                ) : null}
                <IconButton label="关闭通知" onClick={() => dismiss(notice.id)}>
                  <X size={16} aria-hidden="true" />
                </IconButton>
              </div>
            </div>
          ))}
        </div>
      ) : null}
      <div className="sr-only" role="status" aria-live="polite" aria-atomic="true">
        {message}
      </div>
    </NoticeContext.Provider>
  );
}
