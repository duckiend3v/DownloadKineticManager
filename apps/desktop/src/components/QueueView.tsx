import { ArrowDown, ArrowUp, Pause, Play } from 'lucide-react';
import { formatBytes, formatPercent, formatSpeed } from '../lib/format';
import { isActiveState } from '../lib/filter';
import { getMessages } from '../lib/i18n';
import type { DownloadSnapshot } from '../lib/ipc';
import { useAppStore } from '../store/useAppStore';
import { Button, StateBadge } from './ui/primitives';

interface QueueViewProps {
  items: DownloadSnapshot[];
  maxConcurrent: number;
  onSelect: (id: number) => void;
  onPauseAll: () => void;
  onResumeAll: () => void;
  onReorder: (id: number, direction: -1 | 1) => void;
  onPause: (id: number) => void;
  onResume: (item: DownloadSnapshot) => void;
}

export function QueueView({
  items,
  maxConcurrent,
  onSelect,
  onPauseAll,
  onResumeAll,
  onReorder,
  onPause,
  onResume,
}: QueueViewProps) {
  const locale = useAppStore((s) => s.locale);
  const t = getMessages(locale);
  const activeCount = items.filter((i) => isActiveState(i.state)).length;
  const queued = items.filter((i) => i.queuePosition !== null);

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-hidden p-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h1 className="text-[16px] font-semibold text-[var(--c-e5e7eb)]">{t.queueTitle}</h1>
          <p className="text-[12px] text-[var(--c-94a3b8)]">
            {locale === 'vi'
              ? `Đang chạy ${activeCount}/${maxConcurrent} tác vụ · ${queued.length} đang chờ`
              : `Running ${activeCount} of ${maxConcurrent} concurrent slots · ${queued.length} waiting`}
          </p>
        </div>
        <div className="flex items-center gap-2">
          <Button size="sm" onClick={onResumeAll}>
            <Play size={13} />
            {t.resumeAll}
          </Button>
          <Button size="sm" onClick={onPauseAll}>
            <Pause size={13} />
            {t.pauseAll}
          </Button>
        </div>
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto rounded-lg border border-[var(--c-263244)] bg-[var(--c-111827)]">
        {items.length === 0 ? (
          <div className="flex h-full min-h-[200px] items-center justify-center px-6 text-center text-[12.5px] text-[var(--c-94a3b8)]">
            {t.queueEmpty}
          </div>
        ) : (
          <div className="divide-y divide-[var(--c-1e293b)]">
            {items.map((item) => {
              const pct = formatPercent(item.written, item.total);
              const isQueued = item.queuePosition !== null;
              const isRunning = isActiveState(item.state);
              return (
                <div
                  key={item.id}
                  onClick={() => onSelect(item.id)}
                  className="flex cursor-pointer items-center justify-between gap-3 px-3.5 py-2.5 hover:bg-[var(--c-162032)]"
                >
                  <div className="flex min-w-0 flex-1 items-center gap-3">
                    <span className="w-6 text-center font-mono text-[11px] text-[var(--c-64748b)] tabular-nums">
                      {isQueued ? `#${item.queuePosition}` : isRunning ? '▶' : '—'}
                    </span>
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-2">
                        <span className="truncate text-[12.5px] font-medium text-[var(--c-e5e7eb)]">
                          {item.fileName}
                        </span>
                        <StateBadge state={item.state} />
                      </div>
                      <div className="mt-0.5 font-mono text-[11px] text-[var(--c-94a3b8)] tabular-nums">
                        {formatBytes(item.written)}
                        {item.total !== null ? ` / ${formatBytes(item.total)}` : ''}
                        {pct !== null ? ` · ${pct.toFixed(0)}%` : ''}
                        {isRunning ? ` · ${formatSpeed(item.currentBps)}` : ''}
                      </div>
                    </div>
                  </div>

                  <div
                    className="flex shrink-0 items-center gap-1"
                    onClick={(e) => e.stopPropagation()}
                  >
                    {isQueued && (
                      <>
                        <Button
                          variant="ghost"
                          size="icon"
                          aria-label={`${t.moveUp} ${item.fileName}`}
                          onClick={() => onReorder(item.id, -1)}
                        >
                          <ArrowUp size={13.5} />
                        </Button>
                        <Button
                          variant="ghost"
                          size="icon"
                          aria-label={`${t.moveDown} ${item.fileName}`}
                          onClick={() => onReorder(item.id, 1)}
                        >
                          <ArrowDown size={13.5} />
                        </Button>
                      </>
                    )}
                    {isRunning || isQueued ? (
                      <Button size="sm" onClick={() => onPause(item.id)}>
                        <Pause size={13} />
                        {t.pause}
                      </Button>
                    ) : (
                      <Button size="sm" variant="primary" onClick={() => onResume(item)}>
                        <Play size={13} />
                        {t.resume}
                      </Button>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
}
