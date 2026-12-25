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
      className="flex w-[204px] shrink-0 flex-col border-r border-[#263244] bg-[#0B0F19] max-md:w-[56px]"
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
          <Kbd className="shrink-0 border-[#60A5FA]/40 bg-[#2563EB] text-white max-md:hidden">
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
                  ? 'bg-[#19253B] text-[#E5E7EB]'
                  : 'text-[#94A3B8] hover:bg-[#111827] hover:text-[#E5E7EB]'
              }`}
              title={item.label}
            >
              <span className="flex items-center gap-2 truncate">
                <Icon
                  size={15}
                  className={`shrink-0 ${isSelected ? 'text-[#3B82F6]' : 'text-[#94A3B8]'}`}
                  aria-hidden="true"
                />
                <span className="truncate max-md:hidden">{item.label}</span>
              </span>
              {count !== null && count > 0 && (
                <span
                  className={`ml-1 shrink-0 font-mono text-[10.5px] tabular-nums max-md:hidden ${
                    item.id === 'failed'
                      ? 'text-[#FCA5A5]'
                      : isSelected
                        ? 'text-[#93C5FD]'
                        : 'text-[#64748B]'
                  }`}
                >
                  {count}
                </span>
              )}
            </button>
          );
        })}
      </nav>

      <div className="border-t border-[#263244] p-2.5 text-[11px] text-[#94A3B8] max-md:hidden">
        <div className="flex items-center justify-between">
          <span>{t.engineLabel}</span>
          <span className="font-mono text-[#E5E7EB] tabular-nums">
            {engine ? `v${engine.version}` : '—'}
          </span>
        </div>
        <div className="mt-0.5 flex items-center justify-between">
          <span>{t.activeTransfers}</span>
          <span className="font-mono text-[#E5E7EB] tabular-nums">{counts.active}</span>
        </div>
      </div>
    </aside>
  );
}
