import { useEffect, useState } from 'react';

/** 延迟显示：状态持续不足 delayMs 时不显示骨架，避免闪烁。 */
export function useDelayedFlag(pending: boolean, delayMs: number): boolean {
  const [shown, setShown] = useState(false);

  useEffect(() => {
    if (!pending) {
      setShown(false);
      return;
    }
    const id = window.setTimeout(() => setShown(true), delayMs);
    return () => window.clearTimeout(id);
  }, [pending, delayMs]);

  return shown;
}
