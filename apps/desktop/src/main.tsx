import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { ask } from '@tauri-apps/plugin-dialog';
import { FileUp, Power, SunMoon, Activity as ActivityIcon, File as FileIcon } from 'lucide-react';
import { applyTheme, bootTheme } from './lib/theme';
import { shortcutFor } from './lib/shortcuts';
import { fill, m14 } from './lib/i18n14';
import { openDownloadFile } from './lib/openFile';
import { ImportDialog } from './components/ImportDialog';
import type { PaletteEntry } from './components/CommandPalette';
import { createRoot } from 'react-dom/client';
import type { SortDir, SortField } from './lib/filter';
import { linksFromText, listFile } from './lib/drop';
import type { ImportPreview } from './lib/ipc';
import { QueryClient, QueryClientProvider, useQuery } from '@tanstack/react-query';
import { Plus, Search, Trash2 } from 'lucide-react';
import { api, type DesktopSettings, type DownloadSnapshot } from './lib/ipc';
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
import { BrowserConfirmDialog } from './components/BrowserConfirmDialog';
import { CompleteDialog } from './components/CompleteDialog';
import { RenewUrlDialog } from './components/RenewUrlDialog';
import { CommandPalette } from './components/CommandPalette';
import { ContextMenu } from './components/ContextMenu';
import { ToastHost } from './components/ToastHost';
import { Button, Input } from './components/ui/primitives';
import './style.css';

const queryClient = new QueryClient();

/**
 * Every settings write goes through this queue: each one applies its
 * change to the latest saved settings after the previous write finished,
 * so concurrent saves (autosave, language or theme toggles) never write
 * back stale values.
 */
let settingsQueue: Promise<unknown> = Promise.resolve();
function writeSettings(change: (current: DesktopSettings) => DesktopSettings) {
  const run = settingsQueue.then(async () => {
    const current =
      queryClient.getQueryData<DesktopSettings>(['settings']) ?? (await api.getSettings());
    const saved = await api.updateSettings(change(current));
    queryClient.setQueryData(['settings'], saved);
    return saved;
  });
  settingsQueue = run.catch(() => {});
  return run;
}

/** Sort menu next to the state filter; header clicks still sort too. */
const SORT_CHOICES = [
  ['id:desc', 'sortNewest'],
  ['id:asc', 'sortOldest'],
  ['name:asc', 'sortName'],
  ['size:desc', 'sortLargest'],
  ['size:asc', 'sortSmallest'],
  ['speed:desc', 'sortFastest'],
] as const;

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

  // Until settings load, the theme painted at boot stays.
  const detailsTheme = settingsQuery.data?.theme;
  useEffect(() => (detailsTheme ? applyTheme(detailsTheme) : undefined), [detailsTheme]);

  useEffect(() => {
    document.documentElement.lang = locale;
  }, [locale]);
  // Its own taskbar title, not the main window's "DKM - Download Kinetic Manager".
  const fileName = item?.fileName;
  useEffect(() => {
    document.title = `${fileName ?? t.detailsTitle} — DKM`;
  }, [fileName, t.detailsTitle]);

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
    <div className="flex h-full flex-col bg-[var(--c-0b0f19)]">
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
        <div className="flex flex-1 items-center justify-center text-[12.5px] text-[var(--c-94a3b8)]">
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
  const setSort = useAppStore((s) => s.setSort);
  const sortDirNow = useAppStore((s) => s.sortDir);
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

  const theme = settingsQuery.data?.theme;
  useEffect(() => (theme ? applyTheme(theme) : undefined), [theme]);

  const [importOpen, setImportOpen] = useState(false);
  const [dropPreview, setDropPreview] = useState<ImportPreview | null>(null);
  const [dragging, setDragging] = useState(false);
  const [clipboardUrl, setClipboardUrl] = useState<string | null>(null);
  const [prefillUrl, setPrefillUrl] = useState<string | undefined>(undefined);
  const [shutdownArmed, setShutdownArmed] = useState(false);
  const [shutdownIn, setShutdownIn] = useState<number | null>(null);
  const t14 = m14(locale);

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
      api.onClipboardUrl((url) => {
        if (active) setClipboardUrl(url);
      }),
      api.onShutdownArmed((armed) => {
        if (active) setShutdownArmed(armed);
      }),
      api.onShutdownStarted((seconds) => {
        if (active) setShutdownIn(seconds);
      }),
    ]).then((list) => {
      for (const u of list) unlisteners.push(u);
    });
    return () => {
      active = false;
      for (const u of unlisteners) u();
    };
  }, [applyProgressBatch, setDownloads, pushToast, setLocale, setNewDialogOpen]);

  const toggleTheme = useCallback(() => {
    const dark = document.documentElement.dataset.theme !== 'light';
    void writeSettings((current) => ({ ...current, theme: dark ? 'light' : 'dark' })).catch(
      () => {},
    );
  }, []);

  const toggleShutdown = useCallback(async () => {
    const tt = m14(useAppStore.getState().locale);
    if (shutdownArmed) {
      await api.cancelShutdown();
      setShutdownIn(null);
      return;
    }
    const yes = await ask(tt.confirmShutdown, { title: tt.confirmShutdownTitle, kind: 'warning' });
    if (yes) await api.armShutdown(true, true);
  }, [shutdownArmed]);

  // Global keyboard shortcuts. Plain keys are ignored while typing.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      const editing =
        !!target &&
        (target.isContentEditable ||
          ['INPUT', 'TEXTAREA', 'SELECT', 'BUTTON'].includes(target.tagName));
      const action = shortcutFor({
        key: e.key,
        ctrlKey: e.ctrlKey,
        metaKey: e.metaKey,
        shiftKey: e.shiftKey,
        altKey: e.altKey,
        editing,
      });
      if (!action) return;
      const state = useAppStore.getState();
      // Dialogs own the keyboard while open.
      if (state.newDialogOpen && action !== 'commandPalette') return;
      const sel = state.selectedId !== null ? state.byId[state.selectedId] : undefined;
      const run: Record<typeof action, () => void> = {
        commandPalette: () => setCommandOpen(!state.commandOpen),
        newDownload: () => setNewDialogOpen(true),
        settings: () => setNav('settings'),
        search: () => {
          if (state.nav !== 'overview' && state.nav !== 'settings') searchRef.current?.focus();
        },
        importList: () => setImportOpen(true),
        pauseAll: () => void api.pauseAll(),
        resumeAll: () => void api.resumeAll(),
        openFile: () => {
          if (sel?.state === 'Completed') void openDownloadFile(sel.id, sel.fileName, state.locale);
        },
        revealFile: () => {
          if (sel) void api.revealInFolder(sel.id);
        },
        toggleSelected: () => {
          if (!sel) return;
          if (isActiveState(sel.state) || sel.state === 'Queued') void api.pauseDownload(sel.id);
          else if (['Paused', 'Failed'].includes(sel.state)) void api.resumeDownload(sel.id);
        },
        removeSelected: () => {
          if (sel && ['Completed', 'Failed', 'Cancelled'].includes(sel.state))
            void api.removeDownload(sel.id);
        },
        toggleTheme,
      };
      e.preventDefault();
      run[action]();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [setCommandOpen, setNewDialogOpen, setNav, toggleTheme]);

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

  // Drop links or a TXT/CSV list anywhere on the window: one link opens
  // New download prefilled, several or a list open the import preview.
  useEffect(() => {
    const editable = (e: DragEvent) =>
      e.target instanceof HTMLElement && !!e.target.closest('input, textarea');
    const wanted = (e: DragEvent) =>
      !!e.dataTransfer &&
      ['Files', 'text/uri-list', 'text/plain'].some((k) => e.dataTransfer!.types.includes(k));
    const over = (e: DragEvent) => {
      if (editable(e) || !wanted(e)) return;
      e.preventDefault();
      if (e.dataTransfer) e.dataTransfer.dropEffect = 'copy';
      setDragging(true);
    };
    const leave = (e: DragEvent) => {
      if (!e.relatedTarget) setDragging(false);
    };
    const preview = (text: string, csv: boolean) =>
      api
        .previewImportText(text, csv)
        .then((p) => {
          setDropPreview(p);
          setImportOpen(true);
        })
        .catch(notifyError);
    const drop = (e: DragEvent) => {
      setDragging(false);
      if (editable(e) || !e.dataTransfer) return;
      e.preventDefault();
      const file = Array.from(e.dataTransfer.files)
        .map((f) => ({ f, list: listFile(f.name, f.size) }))
        .find((x) => x.list);
      if (file?.list) {
        const csv = file.list.csv;
        void file.f.text().then((text: string) => preview(text, csv), notifyError);
        return;
      }
      const links = linksFromText(
        e.dataTransfer.getData('text/uri-list') || e.dataTransfer.getData('text/plain'),
      );
      if (links.length === 1) {
        setPrefillUrl(links[0]);
        setNewDialogOpen(true);
      } else if (links.length > 1) {
        void preview(links.join('\n'), false);
      } else {
        const msg = getMessages(useAppStore.getState().locale).dropNothing;
        pushToast({ id: 0, kind: 'warning', fileName: msg, message: '' });
      }
    };
    window.addEventListener('dragover', over);
    window.addEventListener('dragleave', leave);
    window.addEventListener('drop', drop);
    return () => {
      window.removeEventListener('dragover', over);
      window.removeEventListener('dragleave', leave);
      window.removeEventListener('drop', drop);
    };
  }, [notifyError, pushToast, setNewDialogOpen]);

  const handleToggleLanguage = useCallback(
    (nextLocale: Locale) => {
      const previous = settingsQuery.data?.language;
      setLocale(nextLocale);
      if (previous) {
        void writeSettings((current) => ({ ...current, language: nextLocale }))
          .then((saved) => setLocale(saved.language))
          .catch((err) => {
            setLocale(previous);
            notifyError(err);
          });
      }
    },
    [settingsQuery.data?.language, setLocale, notifyError],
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

  const paletteExtra = useMemo<PaletteEntry[]>(() => {
    const entries: PaletteEntry[] = [
      {
        id: 'import',
        label: t14.importList,
        hint: 'Ctrl+I',
        icon: FileUp,
        action: () => setImportOpen(true),
      },
      {
        id: 'theme',
        label: t14.toggleTheme,
        hint: 'Ctrl+Shift+L',
        icon: SunMoon,
        action: toggleTheme,
      },
      {
        id: 'network-test',
        label: t14.networkTest,
        icon: ActivityIcon,
        action: () => setNav('settings'),
      },
      {
        id: 'shutdown',
        label: shutdownArmed ? t14.shutdownCancel : t14.shutdownWhenDone,
        icon: Power,
        action: () => void toggleShutdown().catch(notifyError),
      },
    ];
    if (selectedItem?.state === 'Completed') {
      const sel = selectedItem;
      entries.unshift({
        id: 'open-file',
        label: `${t14.openFile}: ${sel.fileName}`,
        hint: 'Enter',
        icon: FileIcon,
        action: () => void openDownloadFile(sel.id, sel.fileName, locale).catch(notifyError),
      });
    }
    return entries;
  }, [t14, toggleTheme, toggleShutdown, shutdownArmed, selectedItem, locale, setNav, notifyError]);

  const showTable = nav === 'all' || nav === 'completed' || nav === 'failed';
  const viewTitle =
    nav === 'completed' ? t.navCompleted : nav === 'failed' ? t.navFailed : t.navAll;

  return (
    <div className="flex h-full flex-col bg-[var(--c-0b0f19)]">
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
        />

        <main className="flex min-w-0 flex-1 flex-col overflow-hidden bg-[var(--c-0b0f19)]">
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
                  <h1 className="text-[16px] font-semibold text-[var(--c-e5e7eb)]">{viewTitle}</h1>
                  <span className="rounded border border-[var(--c-263244)] bg-[var(--c-111827)] px-1.5 py-0.5 font-mono text-[11px] text-[var(--c-94a3b8)] tabular-nums">
                    {visibleIds.length}
                  </span>
                </div>
                <div className="flex items-center gap-2">
                  <div className="relative w-[220px]">
                    <Search
                      size={13.5}
                      className="pointer-events-none absolute top-1/2 left-2.5 -translate-y-1/2 text-[var(--c-64748b)]"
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
                    className="h-8 rounded-md border border-[var(--c-263244)] bg-[var(--c-0d1320)] px-2 text-[12px] text-[var(--c-e5e7eb)]"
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
                  <select
                    aria-label={t.sortAria}
                    value={`${sortBy}:${sortDirNow}`}
                    onChange={(e) => {
                      const [field, dir] = e.target.value.split(':') as [SortField, SortDir];
                      setSort(field, dir);
                    }}
                    className="h-8 rounded-md border border-[var(--c-263244)] bg-[var(--c-0d1320)] px-2 text-[12px] text-[var(--c-e5e7eb)]"
                  >
                    {SORT_CHOICES.map(([value, key]) => (
                      <option key={value} value={value}>
                        {t[key]}
                      </option>
                    ))}
                    {!SORT_CHOICES.some(([v]) => v === `${sortBy}:${sortDirNow}`) && (
                      <option value={`${sortBy}:${sortDirNow}`}>{t.sortCustom}</option>
                    )}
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
              onSave={async (patch) => {
                const saved = await writeSettings((current) => ({ ...current, ...patch }));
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
        initialUrl={prefillUrl}
        onClose={() => {
          setNewDialogOpen(false);
          setPrefillUrl(undefined);
        }}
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
        extra={paletteExtra}
      />

      <ImportDialog
        open={importOpen}
        given={dropPreview}
        onClose={() => {
          setImportOpen(false);
          setDropPreview(null);
        }}
      />
      {dragging && (
        <div className="pointer-events-none fixed inset-2 z-50 flex items-center justify-center rounded-xl border-2 border-dashed border-[var(--c-3b82f6)] bg-[var(--c-0b0f19)]/80 text-[14px] font-medium text-[var(--c-e5e7eb)]">
          {t.dropHere}
        </div>
      )}

      {(clipboardUrl || shutdownArmed || shutdownIn !== null) && (
        <div className="pointer-events-none fixed bottom-4 left-1/2 z-40 flex -translate-x-1/2 flex-col gap-2">
          {clipboardUrl && (
            <div
              role="status"
              className="pointer-events-auto flex max-w-[560px] items-center gap-3 rounded-lg border border-[var(--c-1e3a6d)] bg-[var(--c-111827)] px-3 py-2 text-[12.5px] shadow-lg"
            >
              <span className="text-[var(--c-e5e7eb)]">{t14.clipboardOffer}</span>
              <span className="truncate font-mono text-[11.5px] text-[var(--c-94a3b8)]">
                {clipboardUrl}
              </span>
              <Button
                size="sm"
                variant="primary"
                onClick={() => {
                  setPrefillUrl(clipboardUrl);
                  setClipboardUrl(null);
                  setNewDialogOpen(true);
                }}
              >
                {t14.download}
              </Button>
              <Button size="sm" variant="ghost" onClick={() => setClipboardUrl(null)}>
                {t14.dismiss}
              </Button>
            </div>
          )}
          {(shutdownArmed || shutdownIn !== null) && (
            <div
              role="status"
              className="pointer-events-auto flex items-center gap-3 rounded-lg border border-[var(--c-543f18)] bg-[var(--c-251d10)] px-3 py-2 text-[12.5px] text-[var(--c-fcd34d)] shadow-lg"
            >
              <Power size={14} />
              <span>
                {shutdownIn !== null
                  ? fill(t14.shutdownStarted, { n: shutdownIn })
                  : t14.shutdownArmed}
              </span>
              <Button
                size="sm"
                onClick={() =>
                  void api.cancelShutdown().then(() => {
                    setShutdownIn(null);
                    setShutdownArmed(false);
                  })
                }
              >
                {t14.shutdownCancel}
              </Button>
            </div>
          )}
        </div>
      )}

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

/** A small window of its own (the Download file and Download complete
 * dialogs), shown without bringing the main window forward. */
function SmallWindowApp({ children }: { children: ReactNode }) {
  const setLocale = useAppStore((s) => s.setLocale);
  const settingsQuery = useQuery({
    queryKey: ['settings'],
    queryFn: api.getSettings,
    retry: false,
    refetchOnWindowFocus: false,
  });
  const settings = settingsQuery.data;
  useEffect(() => {
    if (settings) setLocale(settings.language);
  }, [settings, setLocale]);
  const theme = settings?.theme;
  useEffect(() => (theme ? applyTheme(theme) : undefined), [theme]);
  useEffect(() => {
    const off = api.onSettingsChanged((next) => {
      queryClient.setQueryData(['settings'], next);
      setLocale(next.language);
    });
    return () => void off.then((f) => f());
  }, [setLocale]);
  return <div className="h-full bg-[var(--c-0b0f19)]">{children}</div>;
}

const params = new URLSearchParams(window.location.search);
const isDetailsWindow = params.get('window') === 'details';
const small = params.get('window');
const detailsId = Number(params.get('id'));

bootTheme();
if (!small) document.documentElement.classList.add('main-window');
createRoot(document.getElementById('root')!).render(
  <QueryClientProvider client={queryClient}>
    {small === 'confirm' ? (
      <SmallWindowApp>
        <BrowserConfirmDialog />
      </SmallWindowApp>
    ) : small === 'complete' ? (
      <SmallWindowApp>
        <CompleteDialog />
      </SmallWindowApp>
    ) : isDetailsWindow && Number.isSafeInteger(detailsId) && detailsId > 0 ? (
      <DetailsWindowApp id={detailsId} />
    ) : (
      <MainApp />
    )}
  </QueryClientProvider>,
);
