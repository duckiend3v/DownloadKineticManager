import {
  ExternalLink,
  File,
  FolderOpen,
  Link2,
  Pause,
  Play,
  RotateCcw,
  Trash2,
  X,
} from 'lucide-react';
import { formatBytes, formatElapsed, formatEta, formatPercent, formatSpeed } from '../lib/format';
import { isActiveState } from '../lib/filter';
import { getMessages } from '../lib/i18n';
import type { DownloadSnapshot } from '../lib/ipc';
import { useAppStore } from '../store/useAppStore';
import { SegmentBar } from './SegmentBar';
import { ThroughputChart } from './ThroughputChart';
import { Button, StateBadge } from './ui/primitives';
import { TaskSpeed } from './TaskSpeed';
import { m14 } from '../lib/i18n14';
import { openDownloadFile } from '../lib/openFile';

interface DownloadDetailsProps {
  item: DownloadSnapshot;
  standalone?: boolean;
  onClose?: () => void;
  onPause: (id: number) => void;
  onResume: (item: DownloadSnapshot) => void;
  onCancel: (id: number, deletePartial: boolean) => void;
  onRemove: (id: number) => void;
  onOpenWindow?: (id: number) => void;
  onReveal: (id: number) => void;
}

export function DownloadDetails({
  item,
  standalone = false,
  onClose,
  onPause,
  onResume,
  onCancel,
  onRemove,
  onOpenWindow,
  onReveal,
}: DownloadDetailsProps) {
  const locale = useAppStore((s) => s.locale);
  const t = getMessages(locale);
  const pushToast = useAppStore((s) => s.pushToast);
  const active = isActiveState(item.state) || item.state === 'Queued';
  const running = isActiveState(item.state);
  const terminal = ['Completed', 'Failed', 'Cancelled'].includes(item.state);
  const pct = formatPercent(item.written, item.total);
  const segCount = item.segments.length || 1;

  const metrics: Array<[string, string]> = [
    [t.metricFileName, item.fileName],
    [t.metricFileSize, item.total !== null ? formatBytes(item.total) : t.unknownSize],
    [
      t.metricDownloadedBytes,
      `${formatBytes(item.written)}${pct !== null ? ` (${pct.toFixed(1)}%)` : ''}`,
    ],
    [t.metricCurrentSpeed, running ? formatSpeed(item.currentBps) : '—'],
    [t.metricAvgSpeed, formatSpeed(item.avgBps)],
    [t.metricEta, running ? formatEta(item.etaSeconds) : '—'],
    [t.metricElapsed, formatElapsed(item.elapsedMs)],
    [t.metricActiveWorkers, `${item.activeWorkers} / ${item.workerLimit} (max ${item.maxWorkers})`],
    [
      t.metricRetryInfo,
      `${item.retries} / ${item.retryBudget}${item.retryRate > 0 ? ` (${(item.retryRate * 100).toFixed(1)}%)` : ''}`,
    ],
  ];

  return (
    <section
      aria-label={`Details for ${item.fileName}`}
      className={`flex min-h-0 flex-col bg-[var(--c-0b0f19)] ${
        standalone
          ? 'h-full'
          : 'h-full w-[380px] shrink-0 border-l border-[var(--c-263244)] max-xl:w-[320px]'
      }`}
    >
      <div className="flex items-start justify-between gap-2 border-b border-[var(--c-263244)] bg-[var(--c-111827)] px-3.5 py-2.5">
        <div className="min-w-0">
          <div className="flex items-center gap-2">
            <h2
              className="truncate text-[13.5px] font-semibold text-[var(--c-e5e7eb)]"
              title={item.fileName}
            >
              {item.fileName}
            </h2>
          </div>
          <div className="mt-1 flex items-center gap-2">
            <StateBadge state={item.state} />
            <span className="font-mono text-[11px] text-[var(--c-64748b)] tabular-nums">
              #{item.id}
            </span>
          </div>
        </div>
        <div className="flex items-center gap-1">
          {!standalone && onOpenWindow && (
            <Button
              variant="ghost"
              size="icon"
              onClick={() => onOpenWindow(item.id)}
              title={t.openDetailsWindow}
              aria-label={t.openDetailsWindow}
            >
              <ExternalLink size={14} />
            </Button>
          )}
          {onClose && (
            <Button
              variant="ghost"
              size="icon"
              onClick={onClose}
              title={t.closeDetails}
              aria-label={t.closeDetails}
            >
              <X size={15} />
            </Button>
          )}
        </div>
      </div>

      <div className="flex flex-wrap items-center gap-1.5 border-b border-[var(--c-263244)] bg-[var(--c-0d1320)] px-3.5 py-2">
        {item.state === 'Completed' && (
          <Button
            variant="primary"
            size="sm"
            onClick={() =>
              void openDownloadFile(item.id, item.fileName, locale).catch((err) =>
                pushToast({
                  id: item.id,
                  kind: 'error',
                  fileName: t.actionFailed,
                  message: String(err),
                }),
              )
            }
          >
            <File size={13} />
            {m14(locale).openFile}
          </Button>
        )}
        {active && (
          <Button size="sm" onClick={() => onPause(item.id)}>
            <Pause size={13} />
            {t.pause}
          </Button>
        )}
        {!active && item.state !== 'Completed' && item.state !== 'Cancelled' && (
          <Button variant="primary" size="sm" onClick={() => onResume(item)}>
            {item.needsUrl ? (
              <Link2 size={13} />
            ) : item.state === 'Failed' ? (
              <RotateCcw size={13} />
            ) : (
              <Play size={13} />
            )}
            {item.needsUrl ? t.renewUrl : item.state === 'Failed' ? t.retry : t.resume}
          </Button>
        )}
        {item.state === 'Completed' && (
          <Button size="sm" onClick={() => onReveal(item.id)}>
            <FolderOpen size={13} />
            {t.revealInFolder}
          </Button>
        )}
        {!terminal && (
          <Button variant="danger" size="sm" onClick={() => onCancel(item.id, false)}>
            {t.cancel}
          </Button>
        )}
        {terminal && (
          <Button variant="danger" size="sm" onClick={() => onRemove(item.id)}>
            <Trash2 size={13} />
            {t.remove}
          </Button>
        )}
      </div>
      {!terminal && <TaskSpeed id={item.id} />}

      <div className="min-h-0 flex-1 space-y-3 overflow-y-auto p-3.5">
        {item.error && (
          <div className="rounded-md border border-[var(--c-5b222c)] bg-[var(--c-2a1419)] px-3 py-2 text-[12px] text-[var(--c-fca5a5)]">
            {item.error}
          </div>
        )}

        <ThroughputChart
          points={item.speedHistory}
          height={standalone ? 150 : 108}
          label={t.transferThroughput}
          liveBps={running ? (item.currentBps ?? 0) : 0}
        />

        <div className="rounded-lg border border-[var(--c-263244)] bg-[var(--c-111827)] p-3">
          <div className="mb-2 flex items-center justify-between text-[12px]">
            <span className="font-medium text-[var(--c-e5e7eb)]">{t.segmentProgress}</span>
            <span className="font-mono text-[11px] text-[var(--c-94a3b8)] tabular-nums">
              {segCount} {segCount === 1 ? t.segmentSingular : t.segmentPlural}
            </span>
          </div>
          <SegmentBar
            segments={item.segments}
            total={item.total}
            written={item.written}
            state={item.state}
            showList={true}
          />
        </div>

        <dl className="divide-y divide-[var(--c-1e293b)] rounded-lg border border-[var(--c-263244)] bg-[var(--c-111827)]">
          {metrics.map(([label, value]) => (
            <div key={label} className="grid grid-cols-[128px_1fr] items-baseline gap-2 px-3 py-2">
              <dt className="text-[11.5px] text-[var(--c-94a3b8)]">{label}</dt>
              <dd
                className="selectable truncate text-right font-mono text-[11.5px] text-[var(--c-e5e7eb)] tabular-nums"
                title={value}
              >
                {value}
              </dd>
            </div>
          ))}
          <div className="px-3 py-2">
            <dt className="text-[11.5px] text-[var(--c-94a3b8)]">{t.sourceUrl}</dt>
            <dd className="selectable mt-1 break-all rounded border border-[var(--c-263244)] bg-[var(--c-0d1320)] px-2 py-1 font-mono text-[11px] text-[var(--c-cbd5e1)]">
              {item.sourceRedacted ?? t.sourceHiddenRestart}
            </dd>
          </div>
          <div className="px-3 py-2">
            <dt className="text-[11.5px] text-[var(--c-94a3b8)]">{t.destination}</dt>
            <dd className="selectable mt-1 break-all font-mono text-[11px] text-[var(--c-94a3b8)]">
              {item.destination}
            </dd>
          </div>
          {item.sha256 && (
            <div className="px-3 py-2">
              <dt className="text-[11.5px] text-[var(--c-94a3b8)]">SHA-256</dt>
              <dd className="selectable mt-1 break-all font-mono text-[10.5px] text-[var(--c-86efac)]">
                {item.sha256}
              </dd>
            </div>
          )}
        </dl>
      </div>
    </section>
  );
}
