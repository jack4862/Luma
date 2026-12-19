import type { LibraryQuery, SearchRequest } from '../bindings';

/**
 * TanStack Query 的 queryKey 约定：后端为源，按 key 失效，游标只作为 pageParam。
 * 分页查询的 key 不含 cursor，避免翻页时换 key。
 */

export type LibraryFilters = Omit<LibraryQuery, 'cursor'>;
export type SearchFilters = Omit<SearchRequest, 'cursor'>;

export const queryKeys = {
  snapshot: ['snapshot'] as const,
  continueWatching: (limit: number) => ['continue-watching', limit] as const,
  library: (filters: LibraryFilters) => ['library', filters] as const,
  libraryProbe: ['library-probe'] as const,
  detail: (itemId: string) => ['media-detail', itemId] as const,
  matchCandidates: (fileId: string) => ['match-candidates', fileId] as const,
  manualMatchSearch: (fileId: string, query: string) => ['match-manual-search', fileId, query] as const,
  playbackPreview: (sessionId: string, bucketMs: number) =>
    ['playback-preview', sessionId, bucketMs] as const,
  jobs: (kind: string | null) => ['jobs', kind] as const,
  search: (filters: SearchFilters) => ['ai-search', filters] as const,
  diagnostics: ['diagnostics'] as const,
} as const;
