import { useEffect, useMemo, useRef, useState } from 'react';
import {
  Activity,
  AlertCircle,
  CheckCircle2,
  Download,
  FileDown,
  Languages,
  ListOrdered,
  Pause,
  Play,
  Plus,
  Search,
  Settings,
  Trash2,
} from 'lucide-react';
import type { NavSection } from '../lib/filter';
import { formatStateLabel, getMessages, type Locale } from '../lib/i18n';
import type { DownloadSnapshot } from '../lib/ipc';
import { useAppStore } from '../store/useAppStore';
import { Kbd } from './ui/primitives';

interface CommandPaletteProps {
  open: boolean;
  downloads: DownloadSnapshot[];
  onClose: () => void;
  onNewDownload: () => void;
  onNavigate: (nav: NavSection) => void;
  onSelectDownload: (id: number) => void;
  onPauseAll: () => void;
  onResumeAll: () => void;
  onClearCompleted: () => void;
  onToggleLanguage: (next: Locale) => void;
  /** Additional commands, listed after the built-in ones. */
  extra?: PaletteEntry[];
}

export interface PaletteEntry {
  id: string;
  label: string;
  hint?: string;
  icon: typeof Plus;
  action: () => void;
}

export function CommandPalette({
  open,
  downloads,
  onClose,
  onNewDownload,
  onNavigate,
  onSelectDownload,
  onPauseAll,
  onResumeAll,
  onClearCompleted,
  onToggleLanguage,
  extra,
}: CommandPaletteProps) {
  const locale = useAppStore((s) => s.locale);
  const t = getMessages(locale);
  const inputRef = useRef<HTMLInputElement>(null);
  const [query, setQuery] = useState('');
  const [activeIndex, setActiveIndex] = useState(0);

  useEffect(() => {
    if (!open) return;
    setQuery('');
    setActiveIndex(0);
    inputRef.current?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, onClose]);

  const entries = useMemo<PaletteEntry[]>(() => {
    const nextLang: Locale = locale === 'en' ? 'vi' : 'en';
    const base: PaletteEntry[] = [
      { id: 'new', label: t.newDownload, hint: 'Ctrl+N', icon: Plus, action: onNewDownload },
      {
        id: 'lang',
        label: t.cmdSwitchLanguage,
        hint: nextLang.toUpperCase(),
        icon: Languages,
        action: () => onToggleLanguage(nextLang),
      },
      { id: 'pause-all', label: t.cmdPauseAll, icon: Pause, action: onPauseAll },
      { id: 'resume-all', label: t.cmdResumeAll, icon: Play, action: onResumeAll },
      { id: 'clear-done', label: t.cmdClearCompleted, icon: Trash2, action: onClearCompleted },
      {
        id: 'nav-overview',
        label: t.cmdGoOverview,
        icon: Activity,
        action: () => onNavigate('overview'),
      },
      {
        id: 'nav-all',
        label: t.cmdGoAll,
        icon: Download,
        action: () => onNavigate('all'),
      },
      {
        id: 'nav-queue',
        label: t.cmdGoQueue,
        icon: ListOrdered,
        action: () => onNavigate('queue'),
      },
      {
        id: 'nav-completed',
        label: t.cmdGoCompleted,
        icon: CheckCircle2,
        action: () => onNavigate('completed'),
      },
      {
        id: 'nav-failed',
        label: t.cmdGoFailed,
        icon: AlertCircle,
        action: () => onNavigate('failed'),
      },
      {
        id: 'nav-settings',
        label: t.cmdGoSettings,
        hint: 'Ctrl+,',
        icon: Settings,
        action: () => onNavigate('settings'),
      },
    ];
    const dlItems: PaletteEntry[] = downloads.slice(0, 20).map((d) => ({
      id: `dl-${d.id}`,
      label: d.fileName,
      hint: formatStateLabel(d.state, locale),
      icon: FileDown,
      action: () => onSelectDownload(d.id),
    }));
    const q = query.trim().toLowerCase();
    const all = [...base, ...(extra ?? []), ...dlItems];
    if (!q) return all;
    return all.filter(
      (e) => e.label.toLowerCase().includes(q) || (e.hint && e.hint.toLowerCase().includes(q)),
    );
  }, [
    downloads,
    query,
    locale,
    t,
    onNewDownload,
    onToggleLanguage,
    onPauseAll,
    onResumeAll,
    onClearCompleted,
    onNavigate,
    onSelectDownload,
    extra,
  ]);

  useEffect(() => {
    setActiveIndex(0);
  }, [query]);

  if (!open) return null;

  const runEntry = (entry?: PaletteEntry) => {
    if (!entry) return;
    entry.action();
    onClose();
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-start justify-center bg-[var(--c-060911)]/75 px-4 pt-[12vh]"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label={t.commandPaletteAria}
        className="w-full max-w-[540px] overflow-hidden rounded-lg border border-[var(--c-263244)] bg-[var(--c-111827)] shadow-2xl"
      >
        <div className="flex items-center gap-2 border-b border-[var(--c-263244)] px-3">
          <Search size={15} className="text-[var(--c-94a3b8)]" />
          <input
            ref={inputRef}
            type="text"
            placeholder={t.commandPlaceholder}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Escape') {
                e.preventDefault();
                onClose();
              } else if (e.key === 'ArrowDown') {
                e.preventDefault();
                setActiveIndex((i) => Math.min(entries.length - 1, i + 1));
              } else if (e.key === 'ArrowUp') {
                e.preventDefault();
                setActiveIndex((i) => Math.max(0, i - 1));
              } else if (e.key === 'Enter') {
                e.preventDefault();
                runEntry(entries[activeIndex]);
              }
            }}
            className="h-10 w-full bg-transparent text-[13px] text-[var(--c-e5e7eb)] placeholder:text-[var(--c-64748b)] focus:outline-none"
          />
          <Kbd>Esc</Kbd>
        </div>
        <div role="listbox" className="max-h-[320px] overflow-y-auto p-1.5">
          {entries.length === 0 ? (
            <div className="py-8 text-center text-[12px] text-[var(--c-94a3b8)]">
              {t.noMatchingCommands}
            </div>
          ) : (
            entries.map((entry, idx) => {
              const Icon = entry.icon;
              const selected = idx === activeIndex;
              return (
                <button
                  key={entry.id}
                  type="button"
                  role="option"
                  aria-selected={selected}
                  onMouseEnter={() => setActiveIndex(idx)}
                  onClick={() => runEntry(entry)}
                  className={`flex w-full items-center justify-between gap-2 rounded-md px-2.5 py-2 text-left text-[12.5px] ${
                    selected
                      ? 'bg-[var(--c-19253b)] text-[var(--c-e5e7eb)]'
                      : 'text-[var(--c-cbd5e1)] hover:bg-[var(--c-162032)]'
                  }`}
                >
                  <span className="flex min-w-0 items-center gap-2.5">
                    <Icon
                      size={14}
                      className={selected ? 'text-[var(--c-3b82f6)]' : 'text-[var(--c-94a3b8)]'}
                    />
                    <span className="truncate">{entry.label}</span>
                  </span>
                  {entry.hint && (
                    <span className="shrink-0 font-mono text-[10.5px] text-[var(--c-64748b)]">
                      {entry.hint}
                    </span>
                  )}
                </button>
              );
            })
          )}
        </div>
      </div>
    </div>
  );
}
