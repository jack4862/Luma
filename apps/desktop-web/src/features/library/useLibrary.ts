import { useInfiniteQuery, useQuery } from '@tanstack/react-query';
import type { MediaCard, MediaCardPage } from '../../bindings';
import { ipc } from '../../shared/ipc';
import { queryKeys } from '../../shared/queryKeys';
import type { LibraryFilters } from '../../shared/queryKeys';

export const LIBRARY_PAGE_SIZE = 60;
export const CONTINUE_WATCHING_LIMIT = 12;

/** 媒体库分页：游标只作为 pageParam 追加，不进 queryKey。 */
export function useLibraryQuery(filters: LibraryFilters, enabled: boolean) {
  return useInfiniteQuery({
    queryKey: queryKeys.library(filters),
    initialPageParam: null as string | null,
    queryFn: ({ pageParam }) =>
      ipc.libraryQuery({ ...filters, cursor: pageParam, limit: LIBRARY_PAGE_SIZE }),
    getNextPageParam: (lastPage) => lastPage.nextCursor,
    enabled,
  });
}

export function useContinueWatching(enabled: boolean) {
  return useQuery({
    queryKey: queryKeys.continueWatching(CONTINUE_WATCHING_LIMIT),
    queryFn: () => ipc.continueWatching(CONTINUE_WATCHING_LIMIT),
    enabled,
  });
}

export function flattenPages(pages: MediaCardPage[] | undefined): MediaCard[] {
  if (pages === undefined) return [];
  return pages.flatMap((page) => page.items);
}
