import { useEffect, useRef } from 'react';
import { AlertCircle, AlertTriangle, CheckCircle2, X } from 'lucide-react';
import { getMessages } from '../lib/i18n';
import { useAppStore } from '../store/useAppStore';

export function ToastHost() {
  const toasts = useAppStore((s) => s.toasts);
  const locale = useAppStore((s) => s.locale);
  const dismissToast = useAppStore((s) => s.dismissToast);
  const setSelectedId = useAppStore((s) => s.setSelectedId);
  const timersRef = useRef<Map<string, number>>(new Map());
  const t = getMessages(locale);

  useEffect(() => {
    const timers = timersRef.current;
    const activeKeys = new Set(toasts.map((item) => item.key));
    for (const item of toasts) {
      if (!timers.has(item.key)) {
        const handle = window.setTimeout(() => {
          timers.delete(item.key);
          dismissToast(item.key);
        }, 5000);
        timers.set(item.key, handle);
      }
    }
    for (const [key, handle] of timers.entries()) {
      if (!activeKeys.has(key)) {
        window.clearTimeout(handle);
        timers.delete(key);
      }
    }
  }, [toasts, dismissToast]);

  useEffect(() => {
    const timers = timersRef.current;
    return () => {
      for (const handle of timers.values()) {
        window.clearTimeout(handle);
      }
      timers.clear();
    };
  }, []);

  if (toasts.length === 0) return null;

  return (
    <div
      className="pointer-events-none fixed right-3 bottom-3 z-50 flex w-[340px] max-w-[calc(100vw-24px)] flex-col gap-2"
      role="status"
      aria-live="polite"
    >
      {toasts.map((item) => {
        const Icon =
          item.kind === 'completed'
            ? CheckCircle2
            : item.kind === 'warning'
              ? AlertTriangle
              : AlertCircle;
        const color =
          item.kind === 'completed'
            ? 'text-[var(--c-22c55e)]'
            : item.kind === 'warning'
              ? 'text-[var(--c-f59e0b)]'
              : 'text-[var(--c-ef4444)]';
        return (
          <div
            key={item.key}
            className="pointer-events-auto flex items-start gap-2.5 rounded-lg border border-[var(--c-263244)] bg-[var(--c-111827)] p-3 shadow-xl"
          >
            <Icon size={16} className={`mt-0.5 shrink-0 ${color}`} />
            <button
              type="button"
              onClick={() => {
                if (item.id > 0) setSelectedId(item.id);
                dismissToast(item.key);
              }}
              className="min-w-0 flex-1 text-left"
            >
              <div className="truncate text-[12.5px] font-medium text-[var(--c-e5e7eb)]">
                {item.fileName}
              </div>
              <div className="mt-0.5 text-[11.5px] text-[var(--c-94a3b8)]">{item.message}</div>
            </button>
            <button
              type="button"
              onClick={() => dismissToast(item.key)}
              aria-label={t.dismissNotification}
              className="rounded p-0.5 text-[var(--c-64748b)] hover:bg-[var(--c-162032)] hover:text-[var(--c-e5e7eb)]"
            >
              <X size={13} />
            </button>
          </div>
        );
      })}
    </div>
  );
}
