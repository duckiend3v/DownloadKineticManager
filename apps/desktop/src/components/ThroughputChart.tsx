import { useEffect, useRef, useState } from 'react';
import { formatSpeed } from '../lib/format';
import { getMessages } from '../lib/i18n';
import type { SpeedPoint } from '../lib/ipc';
import { useAppStore } from '../store/useAppStore';

interface ThroughputChartProps {
  points: SpeedPoint[];
  height?: number;
  label?: string;
  liveBps?: number;
}

export function ThroughputChart({ points, height = 132, label, liveBps }: ThroughputChartProps) {
  const locale = useAppStore((s) => s.locale);
  const t = getMessages(locale);
  const containerRef = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(480);

  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;
    const update = () => {
      const next = Math.max(200, Math.round(el.clientWidth));
      setWidth((prev) => (prev === next ? prev : next));
    };
    update();
    const ro = new ResizeObserver(update);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const padTop = 10;
  const padBottom = 16;
  const padLeft = 60;
  const padRight = 6;
  const innerW = Math.max(40, width - padLeft - padRight);
  const innerH = Math.max(24, height - padTop - padBottom);

  const chartLabel = label ?? t.transferThroughput;
  const peak = points.reduce((m, p) => Math.max(m, p.bps), 0);
  const current = liveBps !== undefined ? liveBps : (points.at(-1)?.bps ?? 0);
  const maxY = peak > 0 ? peak * 1.15 : 1;

  const linePath =
    points.length > 1
      ? points
          .map((pt, i) => {
            const x = padLeft + (i / (points.length - 1)) * innerW;
            const y = padTop + innerH - (pt.bps / maxY) * innerH;
            return `${i === 0 ? 'M' : 'L'}${x.toFixed(1)},${y.toFixed(1)}`;
          })
          .join(' ')
      : '';

  const areaPath =
    points.length > 1
      ? `${linePath} L${(padLeft + innerW).toFixed(1)},${(padTop + innerH).toFixed(1)} L${padLeft},${(padTop + innerH).toFixed(1)} Z`
      : '';

  const gridLines = [0, 0.5, 1];

  return (
    <div className="rounded-lg border border-[var(--c-263244)] bg-[var(--c-111827)] p-3">
      <div className="mb-2 flex flex-wrap items-baseline justify-between gap-x-3 gap-y-0.5">
        <span className="text-[12px] font-medium whitespace-nowrap text-[var(--c-e5e7eb)]">
          {chartLabel}
        </span>
        <div className="flex items-center gap-2.5 font-mono text-[10.5px] whitespace-nowrap tabular-nums">
          <span className="text-[var(--c-94a3b8)]">
            {t.peak}{' '}
            <span className="text-[var(--c-e5e7eb)]">{peak > 0 ? formatSpeed(peak) : '—'}</span>
          </span>
          <span className="text-[var(--c-94a3b8)]">
            {t.now}{' '}
            <span className="text-[var(--c-3b82f6)]">
              {current > 0 ? formatSpeed(current) : '—'}
            </span>
          </span>
        </div>
      </div>
      <div ref={containerRef} className="w-full">
        {points.length < 2 ? (
          <div
            style={{ height }}
            className="flex items-center justify-center rounded border border-dashed border-[var(--c-263244)] bg-[var(--c-0d1320)] text-[12px] text-[var(--c-64748b)]"
          >
            {t.noThroughputSamples}
          </div>
        ) : (
          <svg
            viewBox={`0 0 ${width} ${height}`}
            width="100%"
            height={height}
            className="block w-full"
            role="img"
            aria-label={`${chartLabel}, ${t.now} ${formatSpeed(current)}, ${t.peak} ${formatSpeed(peak)}`}
          >
            {gridLines.map((ratio) => {
              const y = padTop + innerH * (1 - ratio);
              const val = maxY * ratio;
              return (
                <g key={ratio}>
                  <line
                    x1={padLeft}
                    y1={y}
                    x2={width - padRight}
                    y2={y}
                    stroke="#1E293B"
                    strokeWidth="1"
                  />
                  <text
                    x={padLeft - 6}
                    y={y + 3.5}
                    textAnchor="end"
                    fill="#94A3B8"
                    fontSize="10"
                    fontFamily="var(--font-mono)"
                  >
                    {ratio === 0 ? '0' : formatSpeed(val)}
                  </text>
                </g>
              );
            })}
            <path d={areaPath} fill="#3B82F6" fillOpacity="0.12" />
            <path
              d={linePath}
              fill="none"
              stroke="#3B82F6"
              strokeWidth="1.75"
              strokeLinejoin="round"
            />
          </svg>
        )}
      </div>
    </div>
  );
}
