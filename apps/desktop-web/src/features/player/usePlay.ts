import { useCallback, useState } from 'react';
import { useNotices } from '../../shared/ui';
import { startPlayback } from './session';

/**
 * 主窗口里的“播放”动作：发起会话，失败按错误码呈现。
 * `pendingFileId` 供按钮显示进行态，不做乐观的成功假设。
 */
export function usePlay(): {
  play: (fileId: string, startMs?: number | null) => Promise<void>;
  pendingFileId: string | null;
} {
  const { showError } = useNotices();
  const [pendingFileId, setPendingFileId] = useState<string | null>(null);

  const play = useCallback(
    async (fileId: string, startMs: number | null = null) => {
      setPendingFileId(fileId);
      try {
        await startPlayback(fileId, startMs);
      } catch (error) {
        showError(error);
      } finally {
        setPendingFileId(null);
      }
    },
    [showError],
  );

  return { play, pendingFileId };
}
