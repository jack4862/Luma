import { useCallback, useRef, useState } from 'react';

export interface Announcer {
  /** 当前要宣告的文本，直接放进 polite live region。 */
  message: string;
  /** 宣告一条消息；相同文本重复宣告时追加不可见字符，保证被读出。 */
  announce: (text: string) => void;
}

/**
 * 屏幕阅读器宣告器：只在播放/暂停、seek 完成、轨道、字幕、错误时调用，
 * 绝不按时间码频率广播。
 */
export function useAnnouncer(): Announcer {
  const [message, setMessage] = useState('');
  const toggle = useRef(false);

  const announce = useCallback((text: string) => {
    toggle.current = !toggle.current;
    setMessage(toggle.current ? `${text}\u200B` : text);
  }, []);

  return { message, announce };
}
