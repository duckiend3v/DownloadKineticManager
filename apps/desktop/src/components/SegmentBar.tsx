import { formatBytes } from '../lib/format';
import { getMessages } from '../lib/i18n';
import type { SegmentProgress } from '../lib/ipc';
import { useAppStore } from '../store/useAppStore';

interface SegmentBarProps {
  segments: SegmentProgress[];
  total: number | null;
  written: number;
  state: string;
  showList?: boolean;
}

function formatRange(start: number, end: number): string {
  const s = formatBytes(start);
  const e = formatBytes(end);
  const sParts = s.split(' ');
  const eParts = e.split(' ');
  if (sParts.length === 2 && eParts.length === 2 && sParts[1] === eParts[1]) {
    return `${sParts[0]}–${eParts[0]} ${eParts[1]}`;
  }
  if (start === 0) {
    return `0–${e}`;
  }
  return `${s}–${e}`;
}

export function SegmentBar({ segments, total, written, state, showList = false }: SegmentBarProps) {
  const locale = useAppStore((s) => s.locale);
  const t = getMessages(locale);

  const effectiveTotal =
    total && total > 0 ? total : segments.reduce((max, s) => Math.max(max, s.end), written);

  const normalized: SegmentProgress[] =
    segments.length > 0
      ? segments
      : effectiveTotal > 0
        ? [{ start: 0, end: effectiveTotal, written }]
        : [];

  const fillColor =
    state === 'Completed'
      ? '#22C55E'
      : state === 'Failed'
        ? '#EF4444'
        : state === 'Paused' || state === 'UrlRequired' || state === 'Pausing'
          ? '#F59E0B'
          : '#3B82F6';

  return (
    <div className="space-y-2">
      <div
        className="relative flex h-3 w-full overflow-hidden rounded border border-[var(--c-263244)] bg-[var(--c-0d1320)]"
        role="img"
        aria-label={`${normalized.length} ${normalized.length === 1 ? t.segmentSingular : t.segmentPlural}`}
      >
        {normalized.length === 0 ? (
          <div className="h-full w-full bg-[var(--c-0d1320)]" />
        ) : (
          normalized.map((seg, i) => {
            const segLen = Math.max(0, seg.end - seg.start);
            const widthPct =
              effectiveTotal > 0
                ? Math.max(0.5, (segLen / effectiveTotal) * 100)
                : 100 / normalized.length;
            const segFill = segLen > 0 ? Math.min(100, (seg.written / segLen) * 100) : 0;
            return (
              <div
                key={`${seg.start}-${seg.end}`}
                style={{ width: `${widthPct}%` }}
                className={`relative h-full ${i > 0 ? 'border-l border-[var(--c-0b0f19)]' : ''}`}
                title={`${i + 1}: ${formatBytes(seg.written)} / ${formatBytes(segLen)} (${segFill.toFixed(1)}%)`}
              >
                <div
                  style={{ width: `${segFill}%`, backgroundColor: fillColor }}
                  className="h-full"
                />
              </div>
            );
          })
        )}
      </div>

      {showList && normalized.length > 0 && (
        <div className="max-h-[192px] overflow-x-auto overflow-y-auto rounded border border-[var(--c-263244)] bg-[var(--c-0d1320)]">
          <table className="w-full text-left text-[10.5px]">
            <thead className="sticky top-0 border-b border-[var(--c-263244)] bg-[var(--c-111827)] text-[var(--c-94a3b8)]">
              <tr>
                <th className="px-2 py-1 font-medium">#</th>
                <th className="px-2 py-1 font-medium">{t.segRange}</th>
                <th className="px-2 py-1 text-right font-medium">{t.segWritten}</th>
                <th className="px-2 py-1 text-right font-medium">%</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-[var(--c-1e293b)] font-mono tabular-nums">
              {normalized.map((seg, idx) => {
                const segLen = Math.max(0, seg.end - seg.start);
                const pct = segLen > 0 ? Math.min(100, (seg.written / segLen) * 100) : 0;
                return (
                  <tr
                    key={`${seg.start}-${seg.end}`}
                    className="text-[var(--c-cbd5e1)]"
                    title={`${formatBytes(seg.start)}–${formatBytes(seg.end)}: ${formatBytes(seg.written)} / ${formatBytes(segLen)} (${pct.toFixed(1)}%)`}
                  >
                    <td className="px-2 py-1 whitespace-nowrap text-[var(--c-64748b)]">
                      {idx + 1}
                    </td>
                    <td className="px-2 py-1 whitespace-nowrap text-[var(--c-94a3b8)]">
                      {formatRange(seg.start, seg.end)}
                    </td>
                    <td className="px-2 py-1 text-right whitespace-nowrap">
                      {formatBytes(seg.written)}
                    </td>
                    <td className="px-2 py-1 text-right whitespace-nowrap text-[var(--c-e5e7eb)]">
                      {pct.toFixed(1)}%
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}
