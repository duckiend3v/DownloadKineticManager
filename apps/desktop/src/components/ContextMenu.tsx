import { useEffect, useRef } from 'react';
import {
  ExternalLink,
  File,
  FolderOpen,
  Link2,
  Pause,
  Play,
  RotateCcw,
  Trash2,
  XCircle,
} from 'lucide-react';
import { isActiveState } from '../lib/filter';
import { getMessages } from '../lib/i18n';
import type { DownloadSnapshot } from '../lib/ipc';
import { useAppStore } from '../store/useAppStore';
import { m14 } from '../lib/i18n14';
import { openDownloadFile } from '../lib/openFile';

interface ContextMenuProps {
  item: DownloadSnapshot;
  x: number;
  y: number;
  onClose: () => void;
  onPause: (id: number) => void;
  onResume: (item: DownloadSnapshot) => void;
  onCancel: (id: number, deletePartial: boolean) => void;
  onRemove: (id: number) => void;
  onDetails: (id: number) => void;
  onReveal: (id: number) => void;
}

export function ContextMenu({
  item,
  x,
  y,
  onClose,
  onPause,
  onResume,
  onCancel,
  onRemove,
  onDetails,
  onReveal,
}: ContextMenuProps) {
  const locale = useAppStore((s) => s.locale);
  const t = getMessages(locale);
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const onDown = (e: MouseEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) onClose();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('mousedown', onDown);
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('mousedown', onDown);
      window.removeEventListener('keydown', onKey);
    };
  }, [onClose]);

  const left = Math.max(8, Math.min(x, window.innerWidth - 216));
  const top = Math.max(8, Math.min(y, window.innerHeight - 258));
  const active = isActiveState(item.state) || item.state === 'Queued';
  const terminal = ['Completed', 'Failed', 'Cancelled'].includes(item.state);

  const row = (label: string, icon: typeof Play, onClick: () => void, danger = false) => {
    const Icon = icon;
    return (
      <button
        type="button"
        role="menuitem"
        onClick={() => {
          onClick();
          onClose();
        }}
        className={`flex w-full items-center gap-2 rounded px-2.5 py-1.5 text-left text-[12px] transition-colors ${
          danger
            ? 'text-[var(--c-fca5a5)] hover:bg-[var(--c-2a1419)]'
            : 'text-[var(--c-e5e7eb)] hover:bg-[var(--c-19253b)]'
        }`}
      >
        <Icon
          size={13.5}
          className={danger ? 'text-[var(--c-ef4444)]' : 'text-[var(--c-94a3b8)]'}
        />
        {label}
      </button>
    );
  };

  return (
    <div
      ref={ref}
      role="menu"
      style={{ left, top }}
      className="fixed z-50 w-[206px] rounded-md border border-[var(--c-263244)] bg-[var(--c-111827)] p-1 shadow-2xl"
    >
      {active && row(t.pause, Pause, () => onPause(item.id))}
      {!active &&
        item.state !== 'Completed' &&
        item.state !== 'Cancelled' &&
        row(
          item.needsUrl ? t.renewUrlResume : item.state === 'Failed' ? t.retry : t.resume,
          item.needsUrl ? Link2 : item.state === 'Failed' ? RotateCcw : Play,
          () => onResume(item),
        )}
      {row(t.openDetailsWindow, ExternalLink, () => onDetails(item.id))}
      {item.state === 'Completed' &&
        row(
          m14(locale).openFile,
          File,
          () => void openDownloadFile(item.id, item.fileName, locale).catch(() => {}),
        )}
      {item.state === 'Completed' && row(t.revealInFolder, FolderOpen, () => onReveal(item.id))}
      {!terminal && <div className="my-1 border-t border-[var(--c-263244)]" />}
      {!terminal && row(t.cancelKeepPartial, XCircle, () => onCancel(item.id, false), true)}
      {!terminal && row(t.cancelDeleteFile, Trash2, () => onCancel(item.id, true), true)}
      {terminal && <div className="my-1 border-t border-[var(--c-263244)]" />}
      {terminal && row(t.removeFromList, Trash2, () => onRemove(item.id), true)}
    </div>
  );
}
