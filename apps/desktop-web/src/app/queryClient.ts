import { QueryClient } from '@tanstack/react-query';
import { isLumaError } from '../shared/errors';

/** 只对后端标记为可重试的错误重试，最多两次；其余错误立即呈现。 */
function shouldRetry(failureCount: number, error: unknown): boolean {
  return failureCount < 2 && isLumaError(error) && error.retryable;
}

export function createQueryClient(): QueryClient {
  return new QueryClient({
    defaultOptions: {
      queries: {
        staleTime: 30_000,
        gcTime: 10 * 60_000,
        refetchOnWindowFocus: false,
        retry: shouldRetry,
      },
      mutations: {
        retry: false,
      },
    },
  });
}

export const queryClient = createQueryClient();
