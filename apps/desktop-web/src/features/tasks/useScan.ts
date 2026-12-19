import { useCallback, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import type { JobProgress } from '../../bindings';
import { newRequestId } from '../../shared/ids';
import { createChannel, ipc } from '../../shared/ipc';
import { useNotices } from '../../shared/ui';
import { scanStore } from './scanStore';

/** 扫描动作：创建专属 Channel，登记会话，失败按错误码呈现。 */
export function useScanActions(): {
  startScan: (sourceId: string) => Promise<boolean>;
  cancelScan: (scanId: string) => Promise<void>;
  starting: boolean;
} {
  const { showError, showInfo } = useNotices();
  const queryClient = useQueryClient();
  const [starting, setStarting] = useState(false);

  const startScan = useCallback(
    async (sourceId: string): Promise<boolean> => {
      const channel = createChannel<JobProgress>();
      channel.onmessage = (progress) => scanStore.push(progress);
      setStarting(true);
      try {
        const receipt = await ipc.scanStart(sourceId, newRequestId(), channel);
        scanStore.begin({ scanId: receipt.scanId, jobId: receipt.jobId, sourceId });
        if (!receipt.accepted) showInfo('扫描已在队列中', '该来源的扫描任务已经在运行。');
        void queryClient.invalidateQueries({ queryKey: ['snapshot'] });
        return true;
      } catch (error) {
        showError(error);
        return false;
      } finally {
        setStarting(false);
      }
    },
    [queryClient, showError, showInfo],
  );

  const cancelScan = useCallback(
    async (scanId: string) => {
      try {
        await ipc.scanCancel(scanId);
      } catch (error) {
        showError(error);
      }
    },
    [showError],
  );

  return { startScan, cancelScan, starting };
}
