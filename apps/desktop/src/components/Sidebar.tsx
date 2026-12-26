import {
  Activity,
  AlertCircle,
  CheckCircle2,
  Download,
  ListOrdered,
  Plus,
  Settings,
} from 'lucide-react';
import type { NavSection } from '../lib/filter';
import { getMessages } from '../lib/i18n';
import type { EngineStatus } from '../lib/ipc';
import { useAppStore } from '../store/useAppStore';
import { Button, Kbd } from './ui/primitives';

interface SidebarProps {
  active: NavSection;
  onSelect: (nav: NavSection) => void;
  onNewDownload: () => void;
  counts: {
    all: number;
    active: number;
    queue: number;
    completed: number;
    failed: number;
  };
  engine: EngineStatus | null;
}

export function Sidebar({ active, onSelect, onNewDownload, counts, engine }: SidebarProps) {
  const locale = useAppStore((s) => s.locale);
  const t = getMessages(locale);

  const items: Array<{
    id: NavSection;
    label: string;
    icon: typeof Activity;
    countKey?: 'all' | 'queue' | 'completed' | 'failed';
  }> = [
    { id: 'overview', label: t.navOverview, icon: Activity },
    { id: 'all', label: t.navAll, icon: Download, countKey: 'all' },
    { id: 'queue', label: t.navQueue, icon: ListOrdered, countKey: 'queue' },
    { id: 'completed', label: t.navCompleted, icon: CheckCircle2, countKey: 'completed' },
    { id: 'failed', label: t.navFailed, icon: AlertCircle, countKey: 'failed' },
    { id: 'settings', label: t.navSettings, icon: Settings },
  ];

  return (
    <aside
      aria-label={t.primaryNav}
      className="flex w-[204px] shrink-0 flex-col border-r border-[var(--c-263244)] bg-[var(--c-0b0f19)] max-md:w-[56px]"
    >
      <div className="p-2.5">
        <Button
          variant="primary"
          className="w-full justify-between max-md:justify-center max-md:px-0"
          onClick={onNewDownload}
          aria-label={t.newDownload}
        >
          <span className="flex items-center gap-1.5 truncate">
            <Plus size={14} strokeWidth={2.4} className="shrink-0" />
            <span className="truncate max-md:hidden">{t.newDownload}</span>
          </span>
          <Kbd className="shrink-0 border-[var(--c-60a5fa)]/40 bg-[var(--c-2563eb)] text-white max-md:hidden">
            ^N
          </Kbd>
        </Button>
      </div>

      <nav className="flex flex-1 flex-col gap-0.5 px-2">
        {items.map((item) => {
          const Icon = item.icon;
          const isSelected = active === item.id;
          const count = item.countKey ? counts[item.countKey] : null;
          return (
            <button
              key={item.id}
              type="button"
              onClick={() => onSelect(item.id)}
              aria-current={isSelected ? 'page' : undefined}
              className={`flex h-8 w-full items-center justify-between rounded-md px-2 text-[12.5px] font-medium transition-colors max-md:justify-center max-md:px-0 ${
                isSelected
                  ? 'bg-[var(--c-19253b)] text-[var(--c-e5e7eb)]'
                  : 'text-[var(--c-94a3b8)] hover:bg-[var(--c-111827)] hover:text-[var(--c-e5e7eb)]'
              }`}
              title={item.label}
            >
              <span className="flex items-center gap-2 truncate">
                <Icon
                  size={15}
                  className={`shrink-0 ${isSelected ? 'text-[var(--c-3b82f6)]' : 'text-[var(--c-94a3b8)]'}`}
                  aria-hidden="true"
                />
                <span className="truncate max-md:hidden">{item.label}</span>
              </span>
              {count !== null && count > 0 && (
                <span
                  className={`ml-1 shrink-0 font-mono text-[10.5px] tabular-nums max-md:hidden ${
                    item.id === 'failed'
                      ? 'text-[var(--c-fca5a5)]'
                      : isSelected
                        ? 'text-[var(--c-93c5fd)]'
                        : 'text-[var(--c-64748b)]'
                  }`}
                >
                  {count}
                </span>
              )}
            </button>
          );
        })}
      </nav>

      <div className="border-t border-[var(--c-263244)] p-2.5 text-[11px] text-[var(--c-94a3b8)] max-md:hidden">
        <div className="flex items-center justify-between">
          <span>{t.engineLabel}</span>
          <span className="font-mono text-[var(--c-e5e7eb)] tabular-nums">
            {engine ? `v${engine.version}` : '—'}
          </span>
        </div>
        <div className="mt-0.5 flex items-center justify-between">
          <span>{t.activeTransfers}</span>
          <span className="font-mono text-[var(--c-e5e7eb)] tabular-nums">{counts.active}</span>
        </div>
      </div>
    </aside>
  );
}
