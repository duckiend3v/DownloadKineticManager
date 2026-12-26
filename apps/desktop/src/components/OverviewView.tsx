import { Activity, AlertCircle, CheckCircle2, Gauge, HardDrive, Plus } from 'lucide-react';
import { formatBytes, formatPercent, formatSpeed } from '../lib/format';
import { isActiveState, isFailedState, isQueueState } from '../lib/filter';
import { getMessages } from '../lib/i18n';
import type { DownloadSnapshot, SpeedPoint } from '../lib/ipc';
import { useAppStore } from '../store/useAppStore';
import { SegmentBar } from './SegmentBar';
import { ThroughputChart } from './ThroughputChart';
import { Button, StateBadge } from './ui/primitives';

interface OverviewViewProps {
  items: DownloadSnapshot[];
  aggregateBps: number;
  aggregateHistory: SpeedPoint[];
  onNewDownload: () => void;
  onSelect: (id: number) => void;
  onNavigate: (nav: 'all' | 'queue' | 'completed' | 'failed') => void;
}

export function OverviewView({
  items,
  aggregateBps,
  aggregateHistory,
  onNewDownload,
  onSelect,
  onNavigate,
}: OverviewViewProps) {
  const locale = useAppStore((s) => s.locale);
  const t = getMessages(locale);
  const active = items.filter((i) => isActiveState(i.state));
  const queued = items.filter((i) => isQueueState(i.state) && !isActiveState(i.state));
  const completed = items.filter((i) => i.state === 'Completed');
  const failed = items.filter((i) => isFailedState(i.state));
  const totalDownloaded = items.reduce((sum, i) => sum + i.written, 0);

  const cards = [
    {
      label: t.liveSpeed,
      value: aggregateBps > 0 ? formatSpeed(aggregateBps) : '0 B/s',
      sub: `${active.length} ${t.runningNow}`,
      icon: Gauge,
      color: 'text-[var(--c-3b82f6)]',
      onClick: () => onNavigate('all'),
    },
    {
      label: t.queuedLabel,
      value: String(queued.length),
      sub: `${active.length} ${t.runningNow}`,
      icon: Activity,
      color: 'text-[var(--c-cbd5e1)]',
      onClick: () => onNavigate('queue'),
    },
    {
      label: t.completedLabel,
      value: String(completed.length),
      sub: `${formatBytes(totalDownloaded)} ${t.totalWritten}`,
      icon: CheckCircle2,
      color: 'text-[var(--c-22c55e)]',
      onClick: () => onNavigate('completed'),
    },
    {
      label: t.failedActionNeeded,
      value: String(failed.length),
      sub: failed.length > 0 ? t.reviewErrorDetails : t.noFailedTransfers,
      icon: AlertCircle,
      color: failed.length > 0 ? 'text-[var(--c-ef4444)]' : 'text-[var(--c-64748b)]',
      onClick: () => onNavigate('failed'),
    },
  ];

  const recent = items.slice(0, 8);

  return (
    <div className="min-h-0 flex-1 space-y-3 overflow-y-auto p-4">
      <div className="flex items-center justify-between gap-3">
        <div>
          <h1 className="text-[16px] font-semibold text-[var(--c-e5e7eb)]">{t.overviewTitle}</h1>
          <p className="text-[12px] text-[var(--c-94a3b8)]">{t.overviewSubtitle}</p>
        </div>
        <Button variant="primary" size="sm" onClick={onNewDownload}>
          <Plus size={14} />
          {t.newDownload}
        </Button>
      </div>

      <div className="grid grid-cols-4 gap-2.5 max-lg:grid-cols-2">
        {cards.map((c) => {
          const Icon = c.icon;
          return (
            <button
              key={c.label}
              type="button"
              onClick={c.onClick}
              className="rounded-lg border border-[var(--c-263244)] bg-[var(--c-111827)] p-3 text-left transition-colors hover:border-[var(--c-334155)] hover:bg-[var(--c-162032)]"
            >
              <div className="flex items-center justify-between gap-1 text-[11.5px] text-[var(--c-94a3b8)]">
                <span className="truncate">{c.label}</span>
                <Icon size={14} className={`shrink-0 ${c.color}`} aria-hidden="true" />
              </div>
              <div className="mt-1.5 font-mono text-[19px] font-semibold text-[var(--c-e5e7eb)] tabular-nums">
                {c.value}
              </div>
              <div className="mt-0.5 truncate text-[11px] text-[var(--c-64748b)]">{c.sub}</div>
            </button>
          );
        })}
      </div>

      <ThroughputChart
        points={aggregateHistory}
        height={156}
        label={t.aggregateThroughput}
        liveBps={aggregateBps}
      />

      <div className="rounded-lg border border-[var(--c-263244)] bg-[var(--c-111827)]">
        <div className="flex items-center justify-between border-b border-[var(--c-263244)] px-3.5 py-2.5">
          <div className="flex items-center gap-2 text-[12.5px] font-medium text-[var(--c-e5e7eb)]">
            <HardDrive size={14} className="text-[var(--c-94a3b8)]" />
            <span>{active.length > 0 ? t.activeTransfersHeading : t.recentDownloadsHeading}</span>
          </div>
          {items.length > 0 && (
            <button
              type="button"
              onClick={() => onNavigate('all')}
              className="text-[11.5px] text-[var(--c-3b82f6)] hover:underline"
            >
              {t.viewAll}
            </button>
          )}
        </div>

        {(active.length > 0 ? active : recent).length === 0 ? (
          <div className="flex flex-col items-center justify-center px-4 py-10 text-center">
            <p className="text-[13px] font-medium text-[var(--c-e5e7eb)]">{t.noDownloadsTitle}</p>
            <p className="mt-1 text-[12px] text-[var(--c-94a3b8)]">{t.noDownloadsOverviewDesc}</p>
          </div>
        ) : (
          <div className="divide-y divide-[var(--c-1e293b)]">
            {(active.length > 0 ? active : recent).map((item) => {
              const pct = formatPercent(item.written, item.total);
              return (
                <button
                  key={item.id}
                  type="button"
                  onClick={() => onSelect(item.id)}
                  className="flex w-full flex-col gap-1.5 px-3.5 py-2.5 text-left transition-colors hover:bg-[var(--c-162032)]"
                >
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex min-w-0 items-center gap-2">
                      <span className="truncate text-[12.5px] font-medium text-[var(--c-e5e7eb)]">
                        {item.fileName}
                      </span>
                      <StateBadge state={item.state} />
                    </div>
                    <span className="shrink-0 font-mono text-[11px] text-[var(--c-94a3b8)] tabular-nums">
                      {isActiveState(item.state)
                        ? formatSpeed(item.currentBps)
                        : pct !== null
                          ? `${pct.toFixed(0)}%`
                          : formatBytes(item.written)}
                    </span>
                  </div>
                  <SegmentBar
                    segments={item.segments}
                    total={item.total}
                    written={item.written}
                    state={item.state}
                  />
                </button>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
}
