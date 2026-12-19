import { useEffect } from 'react';
import type { ReactNode } from 'react';
import { QueryClientProvider } from '@tanstack/react-query';
import type { QueryClient } from '@tanstack/react-query';
import { bindBackendEvents } from './backendEvents';

export interface AppProvidersProps {
  client: QueryClient;
  children: ReactNode;
}

/** 两个窗口共用的根：Query 客户端 + 后端事件绑定。 */
export function AppProviders({ client, children }: AppProvidersProps) {
  useEffect(() => bindBackendEvents(client), [client]);

  return <QueryClientProvider client={client}>{children}</QueryClientProvider>;
}
