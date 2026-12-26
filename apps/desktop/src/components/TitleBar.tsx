import { useEffect, useState } from 'react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { Command, Languages, Minus, Square, Copy, X } from 'lucide-react';
import { formatSpeed } from '../lib/format';
import { getMessages, type Locale } from '../lib/i18n';
import { useAppStore } from '../store/useAppStore';
import { Kbd } from './ui/primitives';

interface TitleBarProps {
  title?: string;
  aggregateBps?: number;
  connected?: boolean;
  onOpenCommand?: () => void;
  onToggleLanguage?: (next: Locale) => void;
  closeBehavior?: 'hide' | 'close';
}

export function TitleBar({
  title,
  aggregateBps = 0,
  connected = true,
  onOpenCommand,
  onToggleLanguage,
  closeBehavior = 'close',
}: TitleBarProps) {
  const locale = useAppStore((s) => s.locale);
  const t = getMessages(locale);
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    const win = getCurrentWindow();
    void win
      .isMaximized()
      .then(setMaximized)
      .catch(() => {});
    const unlistenPromise = win.onResized(() => {
      void win
        .isMaximized()
        .then(setMaximized)
        .catch(() => {});
    });
    return () => {
      void unlistenPromise.then((u) => u()).catch(() => {});
    };
  }, []);

  const handleMinimize = () => {
    void getCurrentWindow().minimize();
  };

  const handleMaximize = () => {
    void getCurrentWindow().toggleMaximize();
  };

  const handleClose = () => {
    const win = getCurrentWindow();
    void (closeBehavior === 'hide' ? win.hide() : win.close());
  };

  const nextLocale: Locale = locale === 'en' ? 'vi' : 'en';

  return (
    <header
      data-tauri-drag-region
      className="flex h-[38px] shrink-0 items-center justify-between border-b border-[var(--c-263244)] bg-[var(--c-0b0f19)] pl-3 select-none"
    >
      <div className="flex items-center gap-2" data-tauri-drag-region>
        <img src="/mark.svg" alt="" draggable={false} className="pointer-events-none size-[20px]" />
        <span
          className="text-[12.5px] font-semibold tracking-tight text-[var(--c-e5e7eb)]"
          title={t.appFull}
          data-tauri-drag-region
        >
          {title ?? t.appShort}
        </span>
        <span
          className="flex items-center gap-1.5 rounded border border-[var(--c-263244)] bg-[var(--c-111827)] px-1.5 py-0.5 text-[10.5px] text-[var(--c-94a3b8)] whitespace-nowrap"
          title={connected ? t.engineConnectedTitle : t.engineUnavailableTitle}
        >
          <span
            className={`h-1.5 w-1.5 rounded-full ${connected ? 'bg-[var(--c-22c55e)]' : 'bg-[var(--c-ef4444)]'}`}
            aria-hidden="true"
          />
          {connected ? t.engineReady : t.engineDisconnected}
        </span>
      </div>

      {onOpenCommand && (
        <button
          type="button"
          onClick={onOpenCommand}
          className="flex h-[24px] w-[240px] max-w-[32vw] items-center justify-between rounded-md border border-[var(--c-263244)] bg-[var(--c-111827)] px-2 text-[11.5px] text-[var(--c-94a3b8)] transition-colors hover:border-[var(--c-334155)] hover:text-[var(--c-e5e7eb)]"
          aria-label={t.openCommandPalette}
        >
          <span className="flex items-center gap-1.5 truncate">
            <Command size={12} />
            <span className="truncate">{t.searchOrCommand}</span>
          </span>
          <span className="flex items-center gap-0.5">
            <Kbd>Ctrl</Kbd>
            <Kbd>K</Kbd>
          </span>
        </button>
      )}

      <div className="flex h-full items-center">
        {aggregateBps > 0 && (
          <span className="mr-2 font-mono text-[11.5px] font-medium whitespace-nowrap text-[var(--c-93c5fd)] tabular-nums">
            {formatSpeed(aggregateBps)}
          </span>
        )}
        {onToggleLanguage && (
          <button
            type="button"
            onClick={() => onToggleLanguage(nextLocale)}
            title={t.switchLanguageLabel}
            aria-label={t.switchLanguageLabel}
            className="mr-1.5 flex h-[22px] items-center gap-1 rounded border border-[var(--c-263244)] bg-[var(--c-111827)] px-1.5 font-mono text-[10.5px] font-medium text-[var(--c-cbd5e1)] transition-colors hover:border-[var(--c-3b82f6)] hover:text-white"
          >
            <Languages size={11.5} className="text-[var(--c-94a3b8)]" />
            <span>{locale.toUpperCase()}</span>
          </button>
        )}
        <button
          type="button"
          onClick={handleMinimize}
          aria-label={t.minimizeWindow}
          className="flex h-full w-10 items-center justify-center text-[var(--c-94a3b8)] transition-colors hover:bg-[var(--c-162032)] hover:text-[var(--c-e5e7eb)]"
        >
          <Minus size={14} />
        </button>
        <button
          type="button"
          onClick={handleMaximize}
          aria-label={maximized ? t.restoreWindow : t.maximizeWindow}
          className="flex h-full w-10 items-center justify-center text-[var(--c-94a3b8)] transition-colors hover:bg-[var(--c-162032)] hover:text-[var(--c-e5e7eb)]"
        >
          {maximized ? <Copy size={11} /> : <Square size={11} />}
        </button>
        <button
          type="button"
          onClick={handleClose}
          aria-label={t.closeWindow}
          className="flex h-full w-10 items-center justify-center text-[var(--c-94a3b8)] transition-colors hover:bg-[var(--c-ef4444)] hover:text-white"
        >
          <X size={14} />
        </button>
      </div>
    </header>
  );
}
