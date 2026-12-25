export type NavSection = 'overview' | 'all' | 'queue' | 'completed' | 'failed' | 'settings';
export type SortField = 'id' | 'name' | 'size' | 'progress' | 'speed' | 'state';
export type SortDir = 'asc' | 'desc';

export interface FilterableItem {
  id: number;
  fileName: string;
  sourceRedacted: string | null;
  state: string;
  written: number;
  total: number | null;
  currentBps: number | null;
  queuePosition: number | null;
}

export interface FilterOptions {
  nav: NavSection;
  query: string;
  statusFilter: string;
  sortBy: SortField;
  sortDir: SortDir;
}

const ACTIVE_STATES = new Set(['Probing', 'Downloading', 'Pausing', 'Verifying']);
const QUEUE_STATES = new Set([
  'Probing',
  'Downloading',
  'Pausing',
  'Verifying',
  'Queued',
  'Paused',
]);
const FAILED_STATES = new Set(['Failed', 'UrlRequired', 'Cancelled']);

export function isActiveState(state: string): boolean {
  return ACTIVE_STATES.has(state);
}

export function isQueueState(state: string): boolean {
  return QUEUE_STATES.has(state);
}

export function isFailedState(state: string): boolean {
  return FAILED_STATES.has(state);
}

export function filterAndSortDownloads<T extends FilterableItem>(
  items: T[],
  options: FilterOptions,
): T[] {
  const q = options.query.trim().toLowerCase();
  const filtered = items.filter((item) => {
    if (options.nav === 'queue' && !QUEUE_STATES.has(item.state)) return false;
    if (options.nav === 'completed' && item.state !== 'Completed') return false;
    if (options.nav === 'failed' && !FAILED_STATES.has(item.state)) return false;
    if (options.statusFilter !== 'all' && item.state !== options.statusFilter) return false;
    if (q.length > 0) {
      const hay = `${item.fileName} ${item.sourceRedacted ?? ''} ${item.state}`.toLowerCase();
      if (!hay.includes(q)) return false;
    }
    return true;
  });

  const dir = options.sortDir === 'asc' ? 1 : -1;
  return [...filtered].sort((a, b) => {
    if (options.nav === 'queue') {
      const qa = a.queuePosition ?? (ACTIVE_STATES.has(a.state) ? 0 : Number.MAX_SAFE_INTEGER);
      const qb = b.queuePosition ?? (ACTIVE_STATES.has(b.state) ? 0 : Number.MAX_SAFE_INTEGER);
      if (qa !== qb) return qa - qb;
    }
    switch (options.sortBy) {
      case 'name':
        return a.fileName.localeCompare(b.fileName) * dir;
      case 'size':
        return ((a.total ?? a.written) - (b.total ?? b.written)) * dir;
      case 'progress': {
        const pa = a.total && a.total > 0 ? a.written / a.total : 0;
        const pb = b.total && b.total > 0 ? b.written / b.total : 0;
        return (pa - pb) * dir;
      }
      case 'speed':
        return ((a.currentBps ?? 0) - (b.currentBps ?? 0)) * dir;
      case 'state':
        return a.state.localeCompare(b.state) * dir;
      case 'id':
      default:
        return (a.id - b.id) * dir;
    }
  });
}
