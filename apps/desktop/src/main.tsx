import { useCallback, useEffect, useMemo, useRef } from 'react';
import { createRoot } from 'react-dom/client';
import { QueryClient, QueryClientProvider, useQuery } from '@tanstack/react-query';
import { Plus, Search, Trash2 } from 'lucide-react';
import { api, type DownloadSnapshot } from './lib/ipc';
import { filterAndSortDownloads, isActiveState, isFailedState, isQueueState } from './lib/filter';
import { getMessages, type Locale } from './lib/i18n';
import { useAppStore } from './store/useAppStore';
import { TitleBar } from './components/TitleBar';
import { Sidebar } from './components/Sidebar';
import { OverviewView } from './components/OverviewView';
import { DownloadTable } from './components/DownloadTable';
import { DownloadDetails } from './components/DownloadDetails';
import { QueueView } from './components/QueueView';
import { SettingsView } from './components/SettingsView';
import { NewDownloadDialog } from './components/NewDownloadDialog';
import { RenewUrlDialog } from './components/RenewUrlDialog';
import { CommandPalette } from './components/CommandPalette';
import { ContextMenu } from './components/ContextMenu';
import { ToastHost } from './components/ToastHost';
import { Button, Input } from './components/ui/primitives';
import './style.css';

const queryClient = new QueryClient();

function DetailsWindowApp({ id }: { id: number }) {
  const item = useAppStore((s) => s.byId[id]);
  const locale = useAppStore((s) => s.locale);
  const setLocale = useAppStore((s) => s.setLocale);
  const setDownloads = useAppStore((s) => s.setDownloads);
  const applyProgressBatch = useAppStore((s) => s.applyProgressBatch);
  const setRenewUrlForId = useAppStore((s) => s.setRenewUrlForId);
  const renewUrlForId = useAppStore((s) => s.renewUrlForId);
  const t = getMessages(locale);

  const initialQuery = useQuery({
    queryKey: ['download-details', id],
    queryFn: () => api.getDownloadDetails(id),
    retry: false,
    refetchOnWindowFocus: false,
  });

  const settingsQuery = useQuery({
    queryKey: ['settings'],
    queryFn: api.getSettings,
    retry: false,
    refetchOnWindowFocus: false,
  });

  useEffect(() => {
    if (initialQuery.data) {
      setDownloads([initialQuery.data]);
    }
  }, [initialQuery.data, setDownloads]);

  useEffect(() => {
    if (settingsQuery.data) {
      setLocale(settingsQuery.data.language);
    }
  }, [settingsQuery.data, setLocale]);

  useEffect(() => {
    document.documentElement.lang = locale;
  }, [locale]);

  useEffect(() => {
    let active = true;
    const unlisteners: Array<() => void> = [];
    void Promise.all([
      api.onProgress((batch) => {
        if (active) applyProgressBatch(batch);
      }),
      api.onChanged((items) => {
        const match = items.find((x) => x.id === id);
        if (active && match) setDownloads([match]);
      }),
      api.onSettingsChanged((next) => {
        if (active) {
          queryClient.setQueryData(['settings'], next);
          setLocale(next.language);
        }
      }),
    ]).then((list) => {
      for (const u of list) unlisteners.push(u);
    });
    return () => {
      active = false;
      for (const u of unlisteners) u();
    };
  }, [id, applyProgressBatch, setDownloads, setLocale]);

  const handleResume = (dl: DownloadSnapshot) => {
    if (dl.needsUrl) {
      setRenewUrlForId(dl.id);
    } else {
      void api.resumeDownload(dl.id);
    }
  };

  return (
    <div className="flex h-full flex-col bg-[#0B0F19]">
      <TitleBar
        title={item ? `${item.fileName} — ${t.appShort}` : t.detailsTitle}
        connected={!initialQuery.isError}
        closeBehavior="close"
      />
      {item ? (
        <DownloadDetails
          item={item}
          standalone={true}
          onPause={(target) => void api.pauseDownload(target)}
          onResume={handleResume}
          onCancel={(target, del) => void api.cancelDownload(target, del)}
          onRemove={(target) => void api.removeDownload(target)}
          onReveal={(target) => void api.revealInFolder(target)}
        />
      ) : (
        <div className="flex flex-1 items-center justify-center text-[12.5px] text-[#94A3B8]">
          {initialQuery.isError ? t.downloadNotFound : t.loadingDetails}
        </div>
      )}
      <RenewUrlDialog
        open={renewUrlForId === id}
        fileName={item?.fileName ?? 'download'}
        onClose={() => setRenewUrlForId(null)}
        onSubmit={async (url) => {
          await api.resumeDownload(id, url);
        }}
      />
      <ToastHost />
    </div>
  );
}

function MainApp() {
  const searchRef = useRef<HTMLInputElement>(null);
  const byId = useAppStore((s) => s.byId);
  const ids = useAppStore((s) => s.ids);
  const aggregateBps = useAppStore((s) => s.aggregateBps);
  const aggregateHistory = useAppStore((s) => s.aggregateHistory);
  const locale = useAppStore((s) => s.locale);
  const nav = useAppStore((s) => s.nav);
  const searchQuery = useAppStore((s) => s.searchQuery);
  const statusFilter = useAppStore((s) => s.statusFilter);
  const sortBy = useAppStore((s) => s.sortBy);
  const sortDir = useAppStore((s) => s.sortDir);
  const selectedId = useAppStore((s) => s.selectedId);
  const newDialogOpen = useAppStore((s) => s.newDialogOpen);
  const commandOpen = useAppStore((s) => s.commandOpen);
  const renewUrlForId = useAppStore((s) => s.renewUrlForId);
  const contextMenu = useAppStore((s) => s.contextMenu);

  const setDownloads = useAppStore((s) => s.setDownloads);
  const setAggregateHistory = useAppStore((s) => s.setAggregateHistory);
  const applyProgressBatch = useAppStore((s) => s.applyProgressBatch);
  const upsertDownload = useAppStore((s) => s.upsertDownload);
  const setLocale = useAppStore((s) => s.setLocale);
  const setNav = useAppStore((s) => s.setNav);
  const setSearchQuery = useAppStore((s) => s.setSearchQuery);
  const setStatusFilter = useAppStore((s) => s.setStatusFilter);
  const toggleSort = useAppStore((s) => s.toggleSort);
  const setSelectedId = useAppStore((s) => s.setSelectedId);
  const setNewDialogOpen = useAppStore((s) => s.setNewDialogOpen);
  const setCommandOpen = useAppStore((s) => s.setCommandOpen);
  const setRenewUrlForId = useAppStore((s) => s.setRenewUrlForId);
  const setContextMenu = useAppStore((s) => s.setContextMenu);
  const pushToast = useAppStore((s) => s.pushToast);

  const t = getMessages(locale);

  const engineQuery = useQuery({
    queryKey: ['engine-status'],
    queryFn: api.engineStatus,
    retry: false,
    refetchOnWindowFocus: false,
  });

  const downloadsQuery = useQuery({
    queryKey: ['downloads'],
    queryFn: api.listDownloads,
    retry: false,
    refetchOnWindowFocus: false,
  });

  const historyQuery = useQuery({
    queryKey: ['aggregate-history'],
    queryFn: api.getAggregateHistory,
    retry: false,
    refetchOnWindowFocus: false,
  });

  const settingsQuery = useQuery({
    queryKey: ['settings'],
    queryFn: api.getSettings,
    retry: false,
    refetchOnWindowFocus: false,
  });

  useEffect(() => {
    if (downloadsQuery.data) setDownloads(downloadsQuery.data);
  }, [downloadsQuery.data, setDownloads]);

  useEffect(() => {
    if (historyQuery.data) setAggregateHistory(historyQuery.data);
  }, [historyQuery.data, setAggregateHistory]);

  useEffect(() => {
    if (settingsQuery.data) setLocale(settingsQuery.data.language);
  }, [settingsQuery.data, setLocale]);

  useEffect(() => {
    document.documentElement.lang = locale;
  }, [locale]);

  // Event-driven updates: no polling loop on the frontend.
  useEffect(() => {
    let active = true;
    const unlisteners: Array<() => void> = [];
    void Promise.all([
      api.onProgress((batch) => {
        if (active) applyProgressBatch(batch);
      }),
      api.onChanged((items) => {
        if (active) setDownloads(items);
      }),
      api.onNotification((note) => {
        if (active) pushToast(note);
      }),
      api.onSettingsChanged((next) => {
        if (active) {
          queryClient.setQueryData(['settings'], next);
          setLocale(next.language);
        }
      }),
      api.onOpenNewDownload(() => {
        if (active) setNewDialogOpen(true);
      }),
    ]).then((list) => {
      for (const u of list) unlisteners.push(u);
    });
    return () => {
      active = false;
      for (const u of unlisteners) u();
    };
  }, [applyProgressBatch, setDownloads, pushToast, setLocale, setNewDialogOpen]);

  // Global keyboard shortcuts (Linear / Raycast style)
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const mod = e.ctrlKey || e.metaKey;
      if (mod && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        setCommandOpen(!useAppStore.getState().commandOpen);
      } else if (mod && e.key.toLowerCase() === 'n') {
        e.preventDefault();
        setNewDialogOpen(true);
      } else if (mod && e.key === ',') {
        e.preventDefault();
        setNav('settings');
      } else if (mod && e.key.toLowerCase() === 'f') {
        if (
          useAppStore.getState().nav !== 'overview' &&
          useAppStore.getState().nav !== 'settings'
        ) {
          e.preventDefault();
          searchRef.current?.focus();
        }
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [setCommandOpen, setNewDialogOpen, setNav]);

  const notifyError = useCallback(
    (err: unknown) => {
      pushToast({
        id: 0,
        fileName: getMessages(useAppStore.getState().locale).actionFailed,
        kind: 'error',
        message: err instanceof Error ? err.message : String(err),
      });
    },
    [pushToast],
  );

  const handleToggleLanguage = useCallback(
    (nextLocale: Locale) => {
      const current = settingsQuery.data;
      setLocale(nextLocale);
      if (current) {
        const updated = { ...current, language: nextLocale };
        void api
          .updateSettings(updated)
          .then((saved) => {
            queryClient.setQueryData(['settings'], saved);
            setLocale(saved.language);
          })
          .catch((err) => {
            setLocale(current.language);
            notifyError(err);
          });
      }
    },
    [settingsQuery.data, setLocale, notifyError],
  );

  const allItems = useMemo(
    () => ids.map((id) => byId[id]).filter((x): x is DownloadSnapshot => Boolean(x)),
    [ids, byId],
  );

  const counts = useMemo(
    () => ({
      all: allItems.length,
      active: allItems.filter((i) => isActiveState(i.state)).length,
      queue: allItems.filter((i) => isQueueState(i.state)).length,
      completed: allItems.filter((i) => i.state === 'Completed').length,
      failed: allItems.filter((i) => isFailedState(i.state)).length,
    }),
    [allItems],
  );

  const visibleItems = useMemo(
    () =>
      filterAndSortDownloads(allItems, {
        nav,
        query: searchQuery,
        statusFilter,
        sortBy,
        sortDir,
      }),
    [allItems, nav, searchQuery, statusFilter, sortBy, sortDir],
  );
  const visibleIds = useMemo(() => visibleItems.map((i) => i.id), [visibleItems]);

  const selectedItem = selectedId !== null ? (byId[selectedId] ?? null) : null;
  const contextItem = contextMenu ? (byId[contextMenu.id] ?? null) : null;
  const renewItem = renewUrlForId !== null ? (byId[renewUrlForId] ?? null) : null;

  const handleResume = (item: DownloadSnapshot) => {
    if (item.needsUrl) {
      setRenewUrlForId(item.id);
    } else {
      void api.resumeDownload(item.id).catch(notifyError);
    }
  };

  const handleClearCompleted = () => {
    void api.clearCompleted().catch(notifyError);
  };

  const showTable = nav === 'all' || nav === 'completed' || nav === 'failed';
  const viewTitle =
    nav === 'completed' ? t.navCompleted : nav === 'failed' ? t.navFailed : t.navAll;

  return (
    <div className="flex h-full flex-col bg-[#0B0F19]">
      <TitleBar
        aggregateBps={aggregateBps}
        connected={Boolean(engineQuery.data) && !engineQuery.isError}
        onOpenCommand={() => setCommandOpen(true)}
        onToggleLanguage={handleToggleLanguage}
        closeBehavior={settingsQuery.data?.closeToTray ? 'hide' : 'close'}
      />

      <div className="flex min-h-0 flex-1">
        <Sidebar
          active={nav}
          onSelect={setNav}
          onNewDownload={() => setNewDialogOpen(true)}
          counts={counts}
          engine={engineQuery.data ?? null}
        />

        <main className="flex min-w-0 flex-1 flex-col overflow-hidden bg-[#0B0F19]">
          {nav === 'overview' && (
            <OverviewView
              items={allItems}
              aggregateBps={aggregateBps}
              aggregateHistory={aggregateHistory}
              onNewDownload={() => setNewDialogOpen(true)}
              onSelect={(id) => {
                setSelectedId(id);
                setNav('all');
              }}
              onNavigate={(target) => setNav(target)}
            />
          )}

          {showTable && (
            <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-hidden p-4">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-2">
                  <h1 className="text-[16px] font-semibold text-[#E5E7EB]">{viewTitle}</h1>
                  <span className="rounded border border-[#263244] bg-[#111827] px-1.5 py-0.5 font-mono text-[11px] text-[#94A3B8] tabular-nums">
                    {visibleIds.length}
                  </span>
                </div>
                <div className="flex items-center gap-2">
                  <div className="relative w-[220px]">
                    <Search
                      size={13.5}
                      className="pointer-events-none absolute top-1/2 left-2.5 -translate-y-1/2 text-[#64748B]"
                    />
                    <Input
                      ref={searchRef}
                      placeholder={t.filterPlaceholder}
                      aria-label={t.filterAria}
                      value={searchQuery}
                      onChange={(e) => setSearchQuery(e.target.value)}
                      className="pl-8"
                    />
                  </div>
                  <select
                    aria-label={t.filterByStateAria}
                    value={statusFilter}
                    onChange={(e) => setStatusFilter(e.target.value)}
                    className="h-8 rounded-md border border-[#263244] bg-[#0D1320] px-2 text-[12px] text-[#E5E7EB]"
                  >
                    <option value="all">{t.allStates}</option>
                    <option value="Downloading">{t.stateDownloading}</option>
                    <option value="Queued">{t.stateQueued}</option>
                    <option value="Paused">{t.statePaused}</option>
                    <option value="UrlRequired">{t.stateUrlRequired}</option>
                    <option value="Completed">{t.stateCompleted}</option>
                    <option value="Failed">{t.stateFailed}</option>
                    <option value="Cancelled">{t.stateCancelled}</option>
                  </select>
                  {nav === 'completed' && counts.completed > 0 && (
                    <Button size="sm" onClick={handleClearCompleted}>
                      <Trash2 size={13} />
                      {t.clear}
                    </Button>
                  )}
                  <Button variant="primary" size="sm" onClick={() => setNewDialogOpen(true)}>
                    <Plus size={14} />
                    {t.add}
                  </Button>
                </div>
              </div>

              <DownloadTable
                ids={visibleIds}
                selectedId={selectedId}
                sortBy={sortBy}
                sortDir={sortDir}
                emptyTitle={
                  searchQuery
                    ? t.emptySearchTitle
                    : nav === 'completed'
                      ? t.emptyCompletedTitle
                      : nav === 'failed'
                        ? t.emptyFailedTitle
                        : t.noDownloadsTitle
                }
                emptyDescription={searchQuery ? t.emptySearchDesc : t.emptyDefaultDesc}
                onSort={toggleSort}
                onSelect={setSelectedId}
                onPause={(id) => void api.pauseDownload(id).catch(notifyError)}
                onResume={handleResume}
                onRemove={(id) => void api.removeDownload(id).catch(notifyError)}
                onDetails={(id) => void api.openDetailsWindow(id).catch(notifyError)}
                onReveal={(id) => void api.revealInFolder(id).catch(notifyError)}
              />
            </div>
          )}

          {nav === 'queue' && (
            <QueueView
              items={visibleItems}
              maxConcurrent={settingsQuery.data?.maxConcurrentDownloads ?? 3}
              onSelect={setSelectedId}
              onPauseAll={() => void api.pauseAll().catch(notifyError)}
              onResumeAll={() => void api.resumeAll().catch(notifyError)}
              onReorder={(id, dir) => void api.reorderQueue(id, dir).catch(notifyError)}
              onPause={(id) => void api.pauseDownload(id).catch(notifyError)}
              onResume={handleResume}
            />
          )}

          {nav === 'settings' && (
            <SettingsView
              settings={settingsQuery.data ?? null}
              engine={engineQuery.data ?? null}
              engineError={engineQuery.isError}
              engineFetching={engineQuery.isFetching}
              onRefreshEngine={() => void engineQuery.refetch()}
              onQuickLanguage={handleToggleLanguage}
              onSave={async (next) => {
                const saved = await api.updateSettings(next);
                queryClient.setQueryData(['settings'], saved);
                setLocale(saved.language);
              }}
            />
          )}
        </main>

        {selectedItem && nav !== 'settings' && (
          <DownloadDetails
            item={selectedItem}
            onClose={() => setSelectedId(null)}
            onPause={(id) => void api.pauseDownload(id).catch(notifyError)}
            onResume={handleResume}
            onCancel={(id, del) => void api.cancelDownload(id, del).catch(notifyError)}
            onRemove={(id) => void api.removeDownload(id).catch(notifyError)}
            onOpenWindow={(id) => void api.openDetailsWindow(id).catch(notifyError)}
            onReveal={(id) => void api.revealInFolder(id).catch(notifyError)}
          />
        )}
      </div>

      <NewDownloadDialog
        open={newDialogOpen}
        settings={settingsQuery.data ?? null}
        onClose={() => setNewDialogOpen(false)}
        onSubmit={async (input) => {
          const created = await api.addDownload(input);
          upsertDownload(created);
          setNav('all');
        }}
      />

      <RenewUrlDialog
        open={renewItem !== null}
        fileName={renewItem?.fileName ?? 'download'}
        onClose={() => setRenewUrlForId(null)}
        onSubmit={async (url) => {
          if (renewItem) await api.resumeDownload(renewItem.id, url);
        }}
      />

      <CommandPalette
        open={commandOpen}
        downloads={allItems}
        onClose={() => setCommandOpen(false)}
        onNewDownload={() => setNewDialogOpen(true)}
        onNavigate={setNav}
        onSelectDownload={(id) => {
          setSelectedId(id);
          setNav('all');
        }}
        onPauseAll={() => void api.pauseAll().catch(notifyError)}
        onResumeAll={() => void api.resumeAll().catch(notifyError)}
        onClearCompleted={handleClearCompleted}
        onToggleLanguage={handleToggleLanguage}
      />

      {contextItem && contextMenu && (
        <ContextMenu
          item={contextItem}
          x={contextMenu.x}
          y={contextMenu.y}
          onClose={() => setContextMenu(null)}
          onPause={(id) => void api.pauseDownload(id).catch(notifyError)}
          onResume={handleResume}
          onCancel={(id, del) => void api.cancelDownload(id, del).catch(notifyError)}
          onRemove={(id) => void api.removeDownload(id).catch(notifyError)}
          onDetails={(id) => void api.openDetailsWindow(id).catch(notifyError)}
          onReveal={(id) => void api.revealInFolder(id).catch(notifyError)}
        />
      )}

      <ToastHost />
    </div>
  );
}

const params = new URLSearchParams(window.location.search);
const isDetailsWindow = params.get('window') === 'details';
const detailsId = Number(params.get('id'));

createRoot(document.getElementById('root')!).render(
  <QueryClientProvider client={queryClient}>
    {isDetailsWindow && Number.isSafeInteger(detailsId) && detailsId > 0 ? (
      <DetailsWindowApp id={detailsId} />
    ) : (
      <MainApp />
    )}
  </QueryClientProvider>,
);
