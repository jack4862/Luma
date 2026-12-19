import { useCallback, useEffect, useState } from 'react';
import type { ReactNode } from 'react';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { listen } from '@tauri-apps/api/event';
import {
  Bell,
  CloudOff,
  Film,
  FolderOpen,
  HardDrive,
  LayoutGrid,
  ListChecks,
  Maximize2,
  Minimize2,
  Minus,
  Settings,
  Sparkles,
  Tv,
  X,
} from 'lucide-react';
import type { AppSnapshot, ItemKind } from '../bindings';
import { cx } from '../shared/cx';
import { asLumaError, presentError } from '../shared/errors';
import type { ErrorAction } from '../shared/errors';
import { formatDateTime } from '../shared/format';
import { ipc } from '../shared/ipc';
import { queryKeys } from '../shared/queryKeys';
import { useDelayedFlag } from '../shared/hooks/useDelayedFlag';
import { Badge, Banner, Button, EmptyState, IconButton, NoticeProvider, Skeleton } from '../shared/ui';
import { DetailView } from '../features/detail/DetailView';
import { LibraryView } from '../features/library/LibraryView';
import { SearchView } from '../features/search/SearchView';
import { DiagnosticsPanel } from '../features/settings/DiagnosticsPanel';
import { SettingsView } from '../features/settings/SettingsView';
import { SourcesView } from '../features/sources/SourcesView';
import { TasksView } from '../features/tasks/TasksView';
import { closeWindow, isMaximizedWindow, minimizeWindow, toggleMaximizeWindow } from './windowControls';
import '../styles/shell.css';

export type ViewId = 'library' | 'detail' | 'search' | 'tasks' | 'sources' | 'settings';

interface NavState {
  view: ViewId;
  libraryKind: ItemKind | null;
  detailItemId: string | null;
  matchFileId: string | null;
  searchItemId: string | null;
  settingsFocus: 'diagnostics' | null;
  /** 详情页返回栈：进入详情前记录上一级页面（含上级详情），关闭详情时优先回到栈顶。 */
  detailStack: DetailReturn[];
}

/** 详情页返回快照：记录上一级页面的导航上下文（不含返回栈本身）。 */
interface DetailReturn {
  view: ViewId;
  libraryKind: ItemKind | null;
  detailItemId: string | null;
  matchFileId: string | null;
  searchItemId: string | null;
  settingsFocus: 'diagnostics' | null;
}

const SNAPSHOT_POLL_MS = 15_000;
const SKELETON_DELAY_MS = 300;

interface Navigation {
  openLibrary: (kind?: ItemKind | null) => void;
  openDetail: (itemId: string, matchFileId?: string | null) => void;
  /** 关闭详情页：返回进入详情前的上一级页面；未播放状态点击关闭（× / 返回）走这里。 */
  closeDetail: () => void;
  openSearch: (itemId?: string | null) => void;
  openTasks: () => void;
  openSources: () => void;
  openSettings: (focus?: 'diagnostics' | null) => void;
  closeMatch: () => void;
  clearSearchScope: () => void;
}

function captureDetailReturn(state: NavState): DetailReturn {
  return {
    view: state.view,
    libraryKind: state.libraryKind,
    detailItemId: state.detailItemId,
    // 返回上一级详情时不重新弹出当时可能打开的手动匹配抽屉。
    matchFileId: null,
    searchItemId: state.searchItemId,
    settingsFocus: state.settingsFocus,
  };
}

export function App() {
  const queryClient = useQueryClient();
  const [nav, setNav] = useState<NavState>({
    view: 'library',
    libraryKind: null,
    detailItemId: null,
    matchFileId: null,
    searchItemId: null,
    settingsFocus: null,
    detailStack: [],
  });
  const [visited, setVisited] = useState<readonly ViewId[]>(['library']);

  useEffect(() => {
    setVisited((list) => (list.includes(nav.view) ? list : [...list, nav.view]));
  }, [nav.view]);

  // 播放停止广播：刷新播放相关缓存；仅当主动作是“返回媒体库”时才切换主窗口视图。
  // 关闭按钮（×）停止播放时 returnToLibrary=false：播放中 / 播放结束状态都停留在详情页（或原页面），
  // 不会把用户从详情页踢回主页面。
  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | null = null;
    void listen<{ returnToLibrary?: boolean }>('playback_stopped', (event) => {
      if (disposed) return;
      void queryClient.invalidateQueries({ queryKey: queryKeys.snapshot });
      void queryClient.invalidateQueries({ queryKey: ['continue-watching'] });
      void queryClient.invalidateQueries({ queryKey: ['media-detail'] });
      if (event.payload?.returnToLibrary === true) {
        setNav((state) =>
          state.view === 'library' &&
          state.detailItemId === null &&
          state.matchFileId === null &&
          state.detailStack.length === 0
            ? state
            : { ...state, view: 'library', detailItemId: null, matchFileId: null, detailStack: [] },
        );
      }
    })
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      })
      .catch(() => {
        /* 非 Tauri 环境：没有事件源 */
      });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [queryClient]);

  const openLibrary = useCallback(
    (kind: ItemKind | null = null) =>
      setNav((state) => ({
        ...state,
        view: 'library',
        libraryKind: kind,
        detailItemId: null,
        matchFileId: null,
        detailStack: [],
      })),
    [],
  );
  const openDetail = useCallback(
    (itemId: string, matchFileId: string | null = null) =>
      setNav((state) => ({
        ...state,
        view: 'detail',
        detailItemId: itemId,
        matchFileId,
        // 记录进入详情前的页面：从列表 / 搜索进入时是上一级页面，从剧集详情进入分集详情时是上级详情。
        detailStack: [...state.detailStack, captureDetailReturn(state)],
      })),
    [],
  );
  const closeDetail = useCallback(() => {
    setNav((state) => {
      const previous = state.detailStack[state.detailStack.length - 1];
      if (!previous) {
        // 理论上不会出现空栈；兜底回到媒体库而不是丢失页面。
        return { ...state, view: 'library', detailItemId: null, matchFileId: null };
      }
      return {
        ...state,
        ...previous,
        detailStack: state.detailStack.slice(0, -1),
        matchFileId: null,
      };
    });
  }, []);
  const openSearch = useCallback(
    (itemId: string | null = null) =>
      setNav((state) => ({
        ...state,
        view: 'search',
        searchItemId: itemId,
        detailItemId: null,
        matchFileId: null,
        detailStack: [],
      })),
    [],
  );
  const openTasks = useCallback(
    () =>
      setNav((state) => ({
        ...state,
        view: 'tasks',
        detailItemId: null,
        matchFileId: null,
        detailStack: [],
      })),
    [],
  );
  const openSources = useCallback(
    () =>
      setNav((state) => ({
        ...state,
        view: 'sources',
        detailItemId: null,
        matchFileId: null,
        detailStack: [],
      })),
    [],
  );
  const openSettings = useCallback(
    (focus: 'diagnostics' | null = null) =>
      setNav((state) => ({
        ...state,
        view: 'settings',
        settingsFocus: focus,
        detailItemId: null,
        matchFileId: null,
        detailStack: [],
      })),
    [],
  );
  const closeMatch = useCallback(() => setNav((state) => ({ ...state, matchFileId: null })), []);
  const clearSearchScope = useCallback(() => setNav((state) => ({ ...state, searchItemId: null })), []);

  const navigation: Navigation = {
    openLibrary,
    openDetail,
    closeDetail,
    openSearch,
    openTasks,
    openSources,
    openSettings,
    closeMatch,
    clearSearchScope,
  };

  const handleNoticeAction = useCallback(
    (action: ErrorAction) => {
      switch (action) {
        case 'settings':
          openSettings();
          break;
        case 'diagnostics':
          openSettings('diagnostics');
          break;
        case 'sources':
          openSources();
          break;
        case 'tasks':
          openTasks();
          break;
        case 'library':
          openLibrary(nav.libraryKind);
          break;
        default:
          break;
      }
    },
    [nav.libraryKind, openLibrary, openSettings, openSources, openTasks],
  );

  return (
    <NoticeProvider onAction={handleNoticeAction}>
      <Shell nav={nav} visited={visited} navigation={navigation} />
    </NoticeProvider>
  );
}

interface TitlebarProps {
  view: ViewId;
  showNav: boolean;
  offline: boolean;
  failedJobs: number;
  onOpenLibrary: () => void;
  onOpenSearch: () => void;
  onOpenTasks: () => void;
}

function Titlebar({
  view,
  showNav,
  offline,
  failedJobs,
  onOpenLibrary,
  onOpenSearch,
  onOpenTasks,
}: TitlebarProps) {
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    let cancelled = false;
    const sync = async () => {
      const next = await isMaximizedWindow();
      if (!cancelled) setMaximized(next);
    };
    void sync();
    const timer = window.setInterval(() => void sync(), 600);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, []);

  return (
    <header className="titlebar" data-tauri-drag-region>
      <div className="titlebar__brand">
        <span className="titlebar__logo" aria-hidden="true">
          L
        </span>
        <span className="titlebar__name">Luma</span>
      </div>
      {showNav ? (
        <nav className="titlebar__views" aria-label="视图切换">
          <button
            type="button"
            className="titlebar__tab"
            aria-current={view === 'library' || view === 'detail' ? 'page' : undefined}
            onClick={onOpenLibrary}
          >
            媒体库
          </button>
          <button
            type="button"
            className="titlebar__tab"
            aria-current={view === 'search' ? 'page' : undefined}
            onClick={onOpenSearch}
          >
            AI 搜索
          </button>
        </nav>
      ) : null}
      <div className="titlebar__spacer" data-tauri-drag-region />
      {offline ? (
        <Badge tone="brass" icon={<CloudOff size={12} aria-hidden="true" />}>
          本地模式
        </Badge>
      ) : null}
      <div className="titlebar__alert">
        <IconButton
          label={failedJobs > 0 ? `任务通知：${failedJobs} 项失败` : '任务通知'}
          active={failedJobs > 0}
          onClick={onOpenTasks}
        >
          <Bell size={18} aria-hidden="true" />
        </IconButton>
        {failedJobs > 0 ? (
          <span className="titlebar__count mono" aria-hidden="true">
            {failedJobs}
          </span>
        ) : null}
      </div>
      <div className="titlebar__controls">
        <IconButton label="最小化" onClick={() => void minimizeWindow()}>
          <Minus size={16} aria-hidden="true" />
        </IconButton>
        <IconButton
          label={maximized ? '还原' : '最大化'}
          onClick={() =>
            void (async () => {
              await toggleMaximizeWindow();
              setMaximized(await isMaximizedWindow());
            })()
          }
        >
          {maximized ? (
            <Minimize2 size={16} aria-hidden="true" />
          ) : (
            <Maximize2 size={16} aria-hidden="true" />
          )}
        </IconButton>
        <IconButton label="关闭窗口" onClick={() => void closeWindow()}>
          <X size={16} aria-hidden="true" />
        </IconButton>
      </div>
    </header>
  );
}

interface SidebarItemProps {
  active: boolean;
  icon: ReactNode;
  label: string;
  tag?: string;
  count?: number;
  onClick: () => void;
}

function SidebarItem({ active, icon, label, tag, count, onClick }: SidebarItemProps) {
  return (
    <button type="button" className="sidebar__item" aria-current={active ? 'page' : undefined} onClick={onClick}>
      <span className="sidebar__icon" aria-hidden="true">
        {icon}
      </span>
      <span className="sidebar__label">{label}</span>
      {tag ? <span className="sidebar__tag">{tag}</span> : null}
      {count && count > 0 ? (
        <span className="sidebar__count mono" aria-label={`${count} 项`}>
          {count}
        </span>
      ) : null}
    </button>
  );
}

interface SidebarProps {
  nav: NavState;
  failedJobs: number;
  activeJobs: number;
  aiTag: string;
  navigation: Navigation;
}

function Sidebar({ nav, failedJobs, activeJobs, aiTag, navigation }: SidebarProps) {
  const inLibrary = nav.view === 'library';
  return (
    <aside className="sidebar" aria-label="主导航">
      <section className="sidebar__group">
        <h2 className="sidebar__heading">媒体库</h2>
        <SidebarItem
          active={inLibrary && nav.libraryKind === null}
          icon={<LayoutGrid size={18} />}
          label="全部媒体"
          onClick={() => navigation.openLibrary(null)}
        />
        <SidebarItem
          active={inLibrary && nav.libraryKind === 'movie'}
          icon={<Film size={18} />}
          label="电影"
          onClick={() => navigation.openLibrary('movie')}
        />
        <SidebarItem
          active={inLibrary && nav.libraryKind === 'series'}
          icon={<Tv size={18} />}
          label="剧集"
          onClick={() => navigation.openLibrary('series')}
        />
      </section>

      <section className="sidebar__group">
        <h2 className="sidebar__heading">探索</h2>
        <SidebarItem
          active={nav.view === 'search'}
          icon={<Sparkles size={18} />}
          label="AI 搜索"
          tag={aiTag || undefined}
          onClick={() => navigation.openSearch(nav.searchItemId)}
        />
        <SidebarItem
          active={nav.view === 'tasks'}
          icon={<ListChecks size={18} />}
          label="任务中心"
          count={failedJobs > 0 ? failedJobs : activeJobs}
          onClick={navigation.openTasks}
        />
      </section>

      <section className="sidebar__group">
        <h2 className="sidebar__heading">系统</h2>
        <SidebarItem
          active={nav.view === 'sources'}
          icon={<FolderOpen size={18} />}
          label="媒体来源"
          onClick={navigation.openSources}
        />
        <SidebarItem
          active={nav.view === 'settings'}
          icon={<Settings size={18} />}
          label="设置"
          onClick={() => navigation.openSettings(null)}
        />
      </section>
    </aside>
  );
}

function LoadingScreen() {
  return (
    <div className="loading" aria-busy="true">
      <Skeleton className="loading__title" />
      <div className="loading__grid">
        {Array.from({ length: 8 }, (_, index) => (
          <Skeleton key={index} className="loading__card" />
        ))}
      </div>
    </div>
  );
}

interface ShellProps {
  nav: NavState;
  visited: readonly ViewId[];
  navigation: Navigation;
}

function Shell({ nav, visited, navigation }: ShellProps) {
  const snapshotQuery = useQuery({
    queryKey: queryKeys.snapshot,
    queryFn: ipc.appSnapshot,
    refetchInterval: SNAPSHOT_POLL_MS,
  });
  const snapshot: AppSnapshot | null = snapshotQuery.data ?? null;
  const showSkeleton = useDelayedFlag(snapshotQuery.isPending, SKELETON_DELAY_MS);
  const error = snapshotQuery.isError ? asLumaError(snapshotQuery.error) : null;

  const [tmdbDismissed, setTmdbDismissed] = useState(false);
  const [offlineDismissed, setOfflineDismissed] = useState(false);
  const [showDiagnostics, setShowDiagnostics] = useState(false);

  const failedJobs = snapshot?.jobs.failed ?? 0;
  const activeJobs = (snapshot?.jobs.queued ?? 0) + (snapshot?.jobs.running ?? 0);
  const offlineSources = snapshot?.sources.filter((source) => source.onlineState === 'offline') ?? [];
  const aiTag =
    snapshot === null || !snapshot.flags.aiEnrichment
      ? ''
      : !snapshot.ai.enabled
        ? '已暂停'
        : snapshot.ai.decision !== 'run'
          ? '已延后'
          : !snapshot.ai.runtimeAvailable
            ? '仅词法'
            : 'LAB';

  const viewClass = (id: ViewId) => cx('view', nav.view === id && 'view--active');

  // 详情页返回目标由进入详情前的页面决定（列表 / 搜索 / 上级详情），不再固定回媒体库首页。
  const detailReturn = nav.detailStack[nav.detailStack.length - 1] ?? null;
  const detailBackLabel =
    detailReturn === null || detailReturn.view === 'library'
      ? '返回媒体库'
      : detailReturn.view === 'search'
        ? '返回搜索'
        : detailReturn.view === 'detail'
          ? '返回上一级'
          : '返回上一页';

  // 只读恢复页：保留标题栏与窗口控制，写入操作全部停用。
  if (snapshot !== null && snapshot.readOnly) {
    return (
      <div className="shell">
        <Titlebar
          view={nav.view}
          showNav={false}
          offline={snapshot.offline}
          failedJobs={failedJobs}
          onOpenLibrary={() => navigation.openLibrary(nav.libraryKind)}
          onOpenSearch={() => navigation.openSearch(nav.searchItemId)}
          onOpenTasks={navigation.openTasks}
        />
        <main className="recovery">
          <EmptyState
            icon={<HardDrive size={24} aria-hidden="true" />}
            title="数据库处于只读模式"
            description={`当前只能浏览和播放，写入操作已停用。数据目录：${snapshot.dataDir}`}
            primaryAction={
              <Button
                variant="primary"
                loading={snapshotQuery.isFetching}
                onClick={() => void snapshotQuery.refetch()}
              >
                重试恢复
              </Button>
            }
            secondaryAction={
              <Button variant="ghost" onClick={() => setShowDiagnostics((value) => !value)}>
                {showDiagnostics ? '收起诊断' : '查看诊断'}
              </Button>
            }
          />
          {showDiagnostics ? (
            <div className="recovery__diagnostics">
              <DiagnosticsPanel active />
            </div>
          ) : null}
        </main>
      </div>
    );
  }

  return (
    <div className="shell">
      <Titlebar
        view={nav.view}
        showNav
        offline={snapshot?.offline ?? false}
        failedJobs={failedJobs}
        onOpenLibrary={() => navigation.openLibrary(nav.libraryKind)}
        onOpenSearch={() => navigation.openSearch(nav.searchItemId)}
        onOpenTasks={navigation.openTasks}
      />
      <div className="shell__body">
        <Sidebar
          nav={nav}
          failedJobs={failedJobs}
          activeJobs={activeJobs}
          aiTag={aiTag}
          navigation={navigation}
        />
        <main className="main">
          {snapshot !== null && !tmdbDismissed && snapshot.tmdb.circuitOpen ? (
            <div className="main__banners">
              <Banner
                tone="brass"
                icon={<CloudOff size={16} aria-hidden="true" />}
                title="元数据服务暂时不可用"
                description={`${snapshot.tmdb.providerLabel || '在线元数据'} 将在 ${formatDateTime(snapshot.tmdb.retryAtMs)} 重试；本地媒体库仍可浏览和播放。`}
                actions={
                  <>
                    <Button size="sm" onClick={() => void snapshotQuery.refetch()}>
                      稍后重试
                    </Button>
                    <Button size="sm" variant="ghost" onClick={() => setTmdbDismissed(true)}>
                      继续本地使用
                    </Button>
                  </>
                }
              />
            </div>
          ) : null}
          {snapshot !== null && !offlineDismissed && offlineSources.length > 0 ? (
            <div className="main__banners">
              <Banner
                tone="ember"
                icon={<HardDrive size={16} aria-hidden="true" />}
                title={`来源离线：${offlineSources.map((source) => source.label).join('、')}`}
                description="历史条目与观看进度都保留着，重新连接后可以继续。"
                actions={
                  <>
                    <Button size="sm" onClick={navigation.openSources}>
                      查看来源
                    </Button>
                    <Button size="sm" variant="ghost" onClick={() => setOfflineDismissed(true)}>
                      知道了
                    </Button>
                  </>
                }
              />
            </div>
          ) : null}

          <div className="views">
            {snapshot === null ? (
              <div className="view view--active">
                {error ? (
                  <div className="recovery">
                    <EmptyState
                      icon={<CloudOff size={24} aria-hidden="true" />}
                      title={presentError(error.code).title}
                      description={presentError(error.code).hint}
                      primaryAction={
                        <Button variant="primary" onClick={() => void snapshotQuery.refetch()}>
                          重试
                        </Button>
                      }
                    />
                  </div>
                ) : showSkeleton ? (
                  <LoadingScreen />
                ) : null}
              </div>
            ) : (
              <>
                {visited.includes('library') ? (
                  <section
                    className={viewClass('library')}
                    aria-label="媒体库"
                    aria-hidden={nav.view !== 'library'}
                    inert={nav.view !== 'library'}
                  >
                    <LibraryView
                      active={nav.view === 'library'}
                      snapshot={snapshot}
                      kind={nav.libraryKind}
                      readOnly={snapshot.readOnly}
                      onOpenDetail={navigation.openDetail}
                      onOpenSources={navigation.openSources}
                      onOpenTasks={navigation.openTasks}
                    />
                  </section>
                ) : null}

                {visited.includes('detail') ? (
                  <section
                    className={viewClass('detail')}
                    aria-label="作品详情"
                    aria-hidden={nav.view !== 'detail'}
                    inert={nav.view !== 'detail'}
                  >
                    <DetailView
                      active={nav.view === 'detail'}
                      itemId={nav.detailItemId}
                      snapshot={snapshot}
                      readOnly={snapshot.readOnly}
                      matchFileId={nav.matchFileId}
                      onCloseMatch={navigation.closeMatch}
                      onBack={navigation.closeDetail}
                      backLabel={detailBackLabel}
                      onOpenDetail={(itemId) => navigation.openDetail(itemId)}
                      onOpenSearch={(itemId) => navigation.openSearch(itemId)}
                    />
                  </section>
                ) : null}

                {visited.includes('search') ? (
                  <section
                    className={viewClass('search')}
                    aria-label="AI 搜索"
                    aria-hidden={nav.view !== 'search'}
                    inert={nav.view !== 'search'}
                  >
                    <SearchView
                      active={nav.view === 'search'}
                      snapshot={snapshot}
                      scopeItemId={nav.searchItemId}
                      onClearScope={navigation.clearSearchScope}
                      onOpenDetail={(itemId) => navigation.openDetail(itemId)}
                      onOpenSettings={() => navigation.openSettings(null)}
                    />
                  </section>
                ) : null}

                {visited.includes('tasks') ? (
                  <section
                    className={viewClass('tasks')}
                    aria-label="任务中心"
                    aria-hidden={nav.view !== 'tasks'}
                    inert={nav.view !== 'tasks'}
                  >
                    <TasksView active={nav.view === 'tasks'} snapshot={snapshot} readOnly={snapshot.readOnly} />
                  </section>
                ) : null}

                {visited.includes('sources') ? (
                  <section
                    className={viewClass('sources')}
                    aria-label="媒体来源"
                    aria-hidden={nav.view !== 'sources'}
                    inert={nav.view !== 'sources'}
                  >
                    <SourcesView snapshot={snapshot} readOnly={snapshot.readOnly} />
                  </section>
                ) : null}

                {visited.includes('settings') ? (
                  <section
                    className={viewClass('settings')}
                    aria-label="设置"
                    aria-hidden={nav.view !== 'settings'}
                    inert={nav.view !== 'settings'}
                  >
                    <SettingsView
                      active={nav.view === 'settings'}
                      snapshot={snapshot}
                      readOnly={snapshot.readOnly}
                      focus={nav.settingsFocus}
                    />
                  </section>
                ) : null}
              </>
            )}
          </div>
        </main>
      </div>
    </div>
  );
}
