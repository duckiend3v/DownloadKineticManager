import { create } from 'zustand';
import type { NavSection, SortDir, SortField } from '../lib/filter';
import type { Locale } from '../lib/i18n';
import type { DownloadNotification, DownloadSnapshot, ProgressBatch, SpeedPoint } from '../lib/ipc';

export interface ToastItem extends DownloadNotification {
  key: string;
}

export interface ContextMenuState {
  id: number;
  x: number;
  y: number;
}

interface AppState {
  byId: Record<number, DownloadSnapshot>;
  ids: number[];
  aggregateBps: number;
  aggregateHistory: SpeedPoint[];
  locale: Locale;
  nav: NavSection;
  searchQuery: string;
  statusFilter: string;
  sortBy: SortField;
  sortDir: SortDir;
  selectedId: number | null;
  newDialogOpen: boolean;
  commandOpen: boolean;
  renewUrlForId: number | null;
  contextMenu: ContextMenuState | null;
  toasts: ToastItem[];
  setDownloads: (items: DownloadSnapshot[]) => void;
  setAggregateHistory: (history: SpeedPoint[]) => void;
  applyProgressBatch: (batch: ProgressBatch) => void;
  upsertDownload: (item: DownloadSnapshot) => void;
  setLocale: (locale: Locale) => void;
  setNav: (nav: NavSection) => void;
  setSearchQuery: (query: string) => void;
  setStatusFilter: (status: string) => void;
  toggleSort: (field: SortField) => void;
  setSort: (sortBy: SortField, sortDir: SortDir) => void;
  setSelectedId: (id: number | null) => void;
  setNewDialogOpen: (open: boolean) => void;
  setCommandOpen: (open: boolean) => void;
  setRenewUrlForId: (id: number | null) => void;
  setContextMenu: (menu: ContextMenuState | null) => void;
  pushToast: (note: DownloadNotification) => void;
  dismissToast: (key: string) => void;
}

const MAX_HISTORY = 120;

export const useAppStore = create<AppState>((set) => ({
  byId: {},
  ids: [],
  aggregateBps: 0,
  aggregateHistory: [],
  locale: 'en',
  nav: 'overview',
  searchQuery: '',
  statusFilter: 'all',
  sortBy: 'id',
  sortDir: 'desc',
  selectedId: null,
  newDialogOpen: false,
  commandOpen: false,
  renewUrlForId: null,
  contextMenu: null,
  toasts: [],
  setDownloads: (items) =>
    set((state) => {
      const byId: Record<number, DownloadSnapshot> = {};
      const ids: number[] = [];
      let aggregateBps = 0;
      for (const item of items) {
        byId[item.id] = item;
        ids.push(item.id);
        if (item.currentBps && item.currentBps > 0) {
          aggregateBps += item.currentBps;
        }
      }
      const selectedId =
        state.selectedId !== null && byId[state.selectedId] ? state.selectedId : null;
      return { byId, ids, aggregateBps, selectedId };
    }),
  setAggregateHistory: (history) => set({ aggregateHistory: history.slice(-MAX_HISTORY) }),
  applyProgressBatch: (batch) =>
    set((state) => {
      const nextById = { ...state.byId };
      let ids = state.ids;
      let added = false;
      for (const item of batch.items) {
        if (!nextById[item.id]) added = true;
        nextById[item.id] = item;
      }
      if (added) {
        ids = Object.keys(nextById).map(Number);
      }
      const nextHistory = [...state.aggregateHistory, batch.aggregatePoint];
      if (nextHistory.length > MAX_HISTORY) {
        nextHistory.splice(0, nextHistory.length - MAX_HISTORY);
      }
      return {
        byId: nextById,
        ids,
        aggregateBps: batch.aggregateBps,
        aggregateHistory: nextHistory,
      };
    }),
  upsertDownload: (item) =>
    set((state) => ({
      byId: { ...state.byId, [item.id]: item },
      ids: state.byId[item.id] ? state.ids : [item.id, ...state.ids],
      selectedId: item.id,
    })),
  setLocale: (locale) => set({ locale }),
  setNav: (nav) => set({ nav, contextMenu: null }),
  setSearchQuery: (searchQuery) => set({ searchQuery }),
  setStatusFilter: (statusFilter) => set({ statusFilter }),
  setSort: (sortBy, sortDir) => set({ sortBy, sortDir }),
  toggleSort: (field) =>
    set((state) =>
      state.sortBy === field
        ? { sortDir: state.sortDir === 'asc' ? 'desc' : 'asc' }
        : { sortBy: field, sortDir: field === 'name' || field === 'state' ? 'asc' : 'desc' },
    ),
  setSelectedId: (selectedId) => set({ selectedId }),
  setNewDialogOpen: (newDialogOpen) => set({ newDialogOpen }),
  setCommandOpen: (commandOpen) => set({ commandOpen }),
  setRenewUrlForId: (renewUrlForId) => set({ renewUrlForId }),
  setContextMenu: (contextMenu) => set({ contextMenu }),
  pushToast: (note) =>
    set((state) => ({
      toasts: [
        ...state.toasts.slice(-3),
        { ...note, key: `${note.id}-${Date.now()}-${Math.random().toString(16).slice(2, 6)}` },
      ],
    })),
  dismissToast: (key) => set((state) => ({ toasts: state.toasts.filter((t) => t.key !== key) })),
}));
