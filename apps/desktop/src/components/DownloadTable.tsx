import {
  memo,
  useCallback,
  useEffect,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent,
  type PointerEvent as ReactPointerEvent,
} from 'react';
import {
  AppWindow,
  File,
  FileArchive,
  FileAudio,
  FileImage,
  FileText,
  FileVideo,
  ExternalLink,
  FolderOpen,
  Link2,
  MoreHorizontal,
  Pause,
  Play,
  RotateCcw,
  Trash2,
} from 'lucide-react';
import { fileKind, type FileKind } from '../lib/fileKind';
import { formatBytes, formatEta, formatPercent, formatSpeed } from '../lib/format';
import { isActiveState, type SortDir, type SortField } from '../lib/filter';
import { getMessages } from '../lib/i18n';
import { computeVirtualRange } from '../lib/virtual';
import type { DownloadSnapshot } from '../lib/ipc';
import { useAppStore } from '../store/useAppStore';
import { StateBadge } from './ui/primitives';

const ROW_HEIGHT = 48;
// The file column takes --dkm-name when the user resized it.
const GRID_COLS =
  'grid-cols-[var(--dkm-name,minmax(120px,1.8fr))_110px_152px_80px_92px] @[720px]:grid-cols-[var(--dkm-name,minmax(140px,1.9fr))_116px_152px_86px_54px_94px] @[860px]:grid-cols-[var(--dkm-name,minmax(180px,2.2fr))_120px_152px_92px_68px_60px_104px]';
const NAME_KEY = 'dkm.nameColumn';
const NAME_MIN = 120;
const NAME_MAX = 900;

const KIND_ICON: Record<FileKind, typeof File> = {
  video: FileVideo,
  audio: FileAudio,
  archive: FileArchive,
  document: FileText,
  program: AppWindow,
  image: FileImage,
  other: File,
};
const KIND_COLOR: Record<FileKind, string> = {
  video: '#a78bfa',
  audio: '#f472b6',
  archive: '#fbbf24',
  document: '#60a5fa',
  program: '#34d399',
  image: '#2dd4bf',
  other: '#94a3b8',
};

interface RowProps {
  id: number;
  selected: boolean;
  onSelect: (id: number) => void;
  onPause: (id: number) => void;
  onResume: (item: DownloadSnapshot) => void;
  onRemove: (id: number) => void;
  onDetails: (id: number) => void;
  onReveal: (id: number) => void;
}

function KindIcon({ name }: { name: string }) {
  const kind = fileKind(name);
  const Icon = KIND_ICON[kind];
  return (
    <Icon
      size={18}
      aria-hidden
      className="shrink-0"
      style={{ color: KIND_COLOR[kind] }}
      data-kind={kind}
    />
  );
}

const DownloadRow = memo(function DownloadRow({
  id,
  selected,
  onSelect,
  onPause,
  onResume,
  onRemove,
  onDetails,
  onReveal,
}: RowProps) {
  const item = useAppStore((s) => s.byId[id]);
  const locale = useAppStore((s) => s.locale);
  const setContextMenu = useAppStore((s) => s.setContextMenu);
  if (!item) return null;

  const t = getMessages(locale);
  const pct = formatPercent(item.written, item.total);
  const active = isActiveState(item.state) || item.state === 'Queued';
  const terminal = ['Completed', 'Failed', 'Cancelled'].includes(item.state);
  const barColor =
    item.state === 'Completed'
      ? '#22C55E'
      : item.state === 'Failed'
        ? '#EF4444'
        : item.state === 'Paused' || item.state === 'UrlRequired' || item.state === 'Pausing'
          ? '#F59E0B'
          : '#3B82F6';

  return (
    <div
      role="row"
      aria-selected={selected}
      data-download-id={item.id}
      style={{ height: ROW_HEIGHT }}
      onClick={() => onSelect(item.id)}
      onDoubleClick={() => onDetails(item.id)}
      onContextMenu={(e) => {
        e.preventDefault();
        onSelect(item.id);
        setContextMenu({ id: item.id, x: e.clientX, y: e.clientY });
      }}
      className={`grid cursor-pointer ${GRID_COLS} items-center gap-2 border-b border-[var(--c-1e293b)] px-3 text-[12px] transition-colors ${
        selected ? 'bg-[var(--c-19253b)]' : 'bg-[var(--c-0b0f19)] hover:bg-[var(--c-111827)]'
      }`}
    >
      <div className="flex min-w-0 items-center gap-2">
        <KindIcon name={item.fileName} />
        <div className="min-w-0">
          <div className="truncate font-medium text-[var(--c-e5e7eb)]" title={item.fileName}>
            {item.fileName}
          </div>
          <div className="mt-0.5 truncate font-mono text-[10.5px] text-[var(--c-64748b)]">
            {item.error ?? item.sourceRedacted ?? item.destination}
          </div>
        </div>
      </div>

      <div>
        <StateBadge state={item.state} />
      </div>

      <div className="min-w-0">
        <div className="flex items-center justify-between gap-1 font-mono text-[10.5px] whitespace-nowrap text-[var(--c-94a3b8)] tabular-nums">
          <span className="truncate">
            {formatBytes(item.written)}
            {item.total !== null ? ` / ${formatBytes(item.total)}` : ''}
          </span>
          {pct !== null && <span className="shrink-0">{pct.toFixed(0)}%</span>}
        </div>
        <div className="mt-1 h-1.5 w-full overflow-hidden rounded-full bg-[var(--c-1e293b)]">
          <div
            style={{ width: `${pct ?? 0}%`, backgroundColor: barColor }}
            className="h-full rounded-full"
          />
        </div>
      </div>

      <div className="text-right font-mono text-[11.5px] whitespace-nowrap text-[var(--c-cbd5e1)] tabular-nums">
        {isActiveState(item.state) ? formatSpeed(item.currentBps) : formatSpeed(item.avgBps)}
      </div>

      <div className="hidden text-right font-mono text-[11.5px] whitespace-nowrap text-[var(--c-94a3b8)] tabular-nums @[720px]:block">
        {isActiveState(item.state) ? formatEta(item.etaSeconds) : '—'}
      </div>

      <div className="hidden text-right font-mono text-[11.5px] whitespace-nowrap text-[var(--c-94a3b8)] tabular-nums @[860px]:block">
        {isActiveState(item.state)
          ? `${item.activeWorkers}/${item.workerLimit}`
          : `${item.maxWorkers}`}
      </div>

      <div className="flex items-center justify-end gap-0.5" onClick={(e) => e.stopPropagation()}>
        {active && (
          <button
            type="button"
            title={t.pause}
            aria-label={`${t.pause} ${item.fileName}`}
            onClick={() => onPause(item.id)}
            className="rounded p-1 text-[var(--c-94a3b8)] hover:bg-[var(--c-1e293b)] hover:text-[var(--c-e5e7eb)]"
          >
            <Pause size={13.5} />
          </button>
        )}
        {!active && item.state !== 'Completed' && item.state !== 'Cancelled' && (
          <button
            type="button"
            title={item.needsUrl ? t.renewUrlResume : item.state === 'Failed' ? t.retry : t.resume}
            aria-label={`${t.resume} ${item.fileName}`}
            onClick={() => onResume(item)}
            className="rounded p-1 text-[var(--c-94a3b8)] hover:bg-[var(--c-1e293b)] hover:text-[var(--c-e5e7eb)]"
          >
            {item.needsUrl ? (
              <Link2 size={13.5} />
            ) : item.state === 'Failed' ? (
              <RotateCcw size={13.5} />
            ) : (
              <Play size={13.5} />
            )}
          </button>
        )}
        {item.state === 'Completed' && (
          <button
            type="button"
            title={t.revealInFolder}
            aria-label={`${t.revealInFolder} ${item.fileName}`}
            onClick={() => onReveal(item.id)}
            className="rounded p-1 text-[var(--c-94a3b8)] hover:bg-[var(--c-1e293b)] hover:text-[var(--c-e5e7eb)]"
          >
            <FolderOpen size={13.5} />
          </button>
        )}
        <button
          type="button"
          title={t.openDetailsWindow}
          aria-label={`${t.openDetailsWindow} ${item.fileName}`}
          onClick={() => onDetails(item.id)}
          className="rounded p-1 text-[var(--c-94a3b8)] hover:bg-[var(--c-1e293b)] hover:text-[var(--c-e5e7eb)]"
        >
          <ExternalLink size={13.5} />
        </button>
        {terminal ? (
          <button
            type="button"
            title={t.removeFromList}
            aria-label={`${t.remove} ${item.fileName}`}
            onClick={() => onRemove(item.id)}
            className="rounded p-1 text-[var(--c-94a3b8)] hover:bg-[var(--c-2a1419)] hover:text-[var(--c-fca5a5)]"
          >
            <Trash2 size={13.5} />
          </button>
        ) : (
          <button
            type="button"
            title={t.moreActions}
            aria-label={`${t.moreActions} ${item.fileName}`}
            onClick={(e) => {
              const rect = e.currentTarget.getBoundingClientRect();
              setContextMenu({ id: item.id, x: rect.left, y: rect.bottom + 4 });
            }}
            className="rounded p-1 text-[var(--c-94a3b8)] hover:bg-[var(--c-1e293b)] hover:text-[var(--c-e5e7eb)]"
          >
            <MoreHorizontal size={13.5} />
          </button>
        )}
      </div>
    </div>
  );
});

interface DownloadTableProps {
  ids: number[];
  selectedId: number | null;
  sortBy: SortField;
  sortDir: SortDir;
  emptyTitle: string;
  emptyDescription: string;
  onSort: (field: SortField) => void;
  onSelect: (id: number) => void;
  onPause: (id: number) => void;
  onResume: (item: DownloadSnapshot) => void;
  onRemove: (id: number) => void;
  onDetails: (id: number) => void;
  onReveal: (id: number) => void;
}

export function DownloadTable({
  ids,
  selectedId,
  sortBy,
  sortDir,
  emptyTitle,
  emptyDescription,
  onSort,
  onSelect,
  onPause,
  onResume,
  onRemove,
  onDetails,
  onReveal,
}: DownloadTableProps) {
  const locale = useAppStore((s) => s.locale);
  const t = getMessages(locale);
  const scrollerRef = useRef<HTMLDivElement>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [viewportHeight, setViewportHeight] = useState(400);
  const [nameWidth, setNameWidth] = useState<number | null>(() => {
    const v = Number(localStorage.getItem(NAME_KEY));
    return Number.isFinite(v) && v >= NAME_MIN && v <= NAME_MAX ? v : null;
  });
  // Drag the file column's right edge; double-click resets it.
  const startResize = (e: ReactPointerEvent<HTMLSpanElement>) => {
    e.preventDefault();
    const cell = e.currentTarget.parentElement;
    if (!cell) return;
    const startX = e.clientX;
    const startW = cell.getBoundingClientRect().width;
    let last = startW;
    const move = (ev: PointerEvent) => {
      last = Math.round(Math.min(NAME_MAX, Math.max(NAME_MIN, startW + ev.clientX - startX)));
      setNameWidth(last);
    };
    const up = () => {
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', up);
      localStorage.setItem(NAME_KEY, String(last));
    };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', up);
  };
  const resetResize = () => {
    setNameWidth(null);
    localStorage.removeItem(NAME_KEY);
  };

  useEffect(() => {
    const el = scrollerRef.current;
    if (!el) return;
    const update = () => setViewportHeight(el.clientHeight);
    update();
    const ro = new ResizeObserver(update);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  useEffect(() => {
    const el = scrollerRef.current;
    const maxScroll = Math.max(0, ids.length * ROW_HEIGHT - viewportHeight);
    if (el && el.scrollTop > maxScroll) {
      el.scrollTop = maxScroll;
      setScrollTop(maxScroll);
    }
  }, [ids.length, viewportHeight]);

  const range = computeVirtualRange({
    itemCount: ids.length,
    itemHeight: ROW_HEIGHT,
    scrollTop,
    viewportHeight,
    overscan: 6,
  });

  const handleKeyDown = useCallback(
    (e: KeyboardEvent<HTMLDivElement>) => {
      if (ids.length === 0) return;
      const curIdx = selectedId === null ? -1 : ids.indexOf(selectedId);
      if (e.key === 'ArrowDown') {
        e.preventDefault();
        const next = Math.min(ids.length - 1, curIdx + 1);
        const id = ids[next];
        if (id !== undefined) onSelect(id);
      } else if (e.key === 'ArrowUp') {
        e.preventDefault();
        const prev = Math.max(0, curIdx <= 0 ? 0 : curIdx - 1);
        const id = ids[prev];
        if (id !== undefined) onSelect(id);
      } else if (e.key === 'Home') {
        e.preventDefault();
        const first = ids[0];
        if (first !== undefined) onSelect(first);
      } else if (e.key === 'End') {
        e.preventDefault();
        const last = ids[ids.length - 1];
        if (last !== undefined) onSelect(last);
      } else if (e.key === 'Enter' && selectedId !== null) {
        e.preventDefault();
        onDetails(selectedId);
      }
    },
    [ids, selectedId, onSelect, onDetails],
  );

  const headerBtn = (label: string, field: SortField, align: 'left' | 'right' = 'left') => (
    <button
      type="button"
      onClick={() => onSort(field)}
      className={`flex items-center gap-1 text-[11px] font-medium whitespace-nowrap text-[var(--c-94a3b8)] hover:text-[var(--c-e5e7eb)] ${
        align === 'right' ? 'ml-auto' : ''
      }`}
    >
      <span>{label}</span>
      {sortBy === field && (
        <span className="text-[var(--c-3b82f6)]">{sortDir === 'asc' ? '↑' : '↓'}</span>
      )}
    </button>
  );

  return (
    <div
      className="@container flex min-h-0 flex-1 flex-col overflow-hidden rounded-lg border border-[var(--c-263244)] bg-[var(--c-0b0f19)]"
      style={nameWidth ? ({ '--dkm-name': `${nameWidth}px` } as CSSProperties) : undefined}
    >
      <div
        className={`grid h-8 shrink-0 ${GRID_COLS} items-center gap-2 border-b border-[var(--c-263244)] bg-[var(--c-111827)] px-3`}
      >
        <div className="relative flex h-full items-center">
          {headerBtn(t.colFile, 'name')}
          <span
            role="separator"
            aria-orientation="vertical"
            aria-label={t.resizeColumn}
            title={t.resizeColumn}
            onPointerDown={startResize}
            onDoubleClick={resetResize}
            className="absolute top-1 -right-1.5 bottom-1 w-2 cursor-col-resize rounded hover:bg-[var(--c-3b82f6)]/40"
          />
        </div>
        {headerBtn(t.colState, 'state')}
        {headerBtn(t.colProgress, 'progress')}
        {headerBtn(t.colSpeed, 'speed', 'right')}
        <span className="hidden text-right text-[11px] font-medium whitespace-nowrap text-[var(--c-94a3b8)] @[720px]:block">
          {t.colEta}
        </span>
        <span className="hidden text-right text-[11px] font-medium whitespace-nowrap text-[var(--c-94a3b8)] @[860px]:block">
          {t.colWorkers}
        </span>
        <span className="text-right text-[11px] font-medium whitespace-nowrap text-[var(--c-94a3b8)]">
          {t.colActions}
        </span>
      </div>

      <div
        ref={scrollerRef}
        role="grid"
        tabIndex={0}
        aria-label={t.downloadsListAria}
        onKeyDown={handleKeyDown}
        onScroll={(e) => setScrollTop(e.currentTarget.scrollTop)}
        className="min-h-0 flex-1 overflow-y-auto focus:outline-none focus-visible:ring-1 focus-visible:ring-[var(--c-3b82f6)]"
      >
        {ids.length === 0 ? (
          <div className="flex h-full min-h-[200px] flex-col items-center justify-center px-6 text-center">
            <p className="text-[13.5px] font-medium text-[var(--c-e5e7eb)]">{emptyTitle}</p>
            <p className="mt-1 max-w-[360px] text-[12px] text-[var(--c-94a3b8)]">
              {emptyDescription}
            </p>
          </div>
        ) : (
          <div style={{ height: range.totalHeight, position: 'relative' }}>
            <div style={{ transform: `translateY(${range.offsetTop}px)` }}>
              {ids.slice(range.startIndex, range.endIndex).map((id) => (
                <DownloadRow
                  key={id}
                  id={id}
                  selected={id === selectedId}
                  onSelect={onSelect}
                  onPause={onPause}
                  onResume={onResume}
                  onRemove={onRemove}
                  onDetails={onDetails}
                  onReveal={onReveal}
                />
              ))}
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
