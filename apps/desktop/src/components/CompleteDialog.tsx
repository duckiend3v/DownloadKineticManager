import { useCallback, useEffect, useState } from 'react';
import { File, FolderOpen } from 'lucide-react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { api, type FinishedDownload } from '../lib/ipc';
import { formatBytes } from '../lib/format';
import { fill, m14 } from '../lib/i18n14';
import { openDownloadFile } from '../lib/openFile';
import { useAppStore } from '../store/useAppStore';
import { Frame } from './BrowserConfirmDialog';
import { Button } from './ui/primitives';

/**
 * "Download complete", as IDM shows it: the newest finished download with
 * Open, Open folder and Close, in a small window of its own. Nothing is
 * opened unless the user presses a button (executables still ask).
 */
export function CompleteDialog() {
  const locale = useAppStore((s) => s.locale);
  const t = m14(locale);
  const [items, setItems] = useState<FinishedDownload[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const item = items.at(-1);

  const refresh = useCallback(() => {
    void api
      .finishedDownloads()
      .then((list) => {
        setItems(list);
        setLoaded(true);
      })
      .catch(() => {});
  }, []);
  useEffect(() => {
    refresh();
    const off = api.onFinished(refresh);
    return () => void off.then((f) => f());
  }, [refresh]);
  useEffect(() => {
    if (loaded && !item) void getCurrentWindow().hide();
  }, [loaded, item]);
  useEffect(() => setError(null), [item?.id]);

  if (!item) return null;
  const close = () => {
    void api
      .dismissFinished(item.id)
      .catch(() => {})
      .finally(refresh);
  };
  const run = (action: () => Promise<void>) => {
    setError(null);
    void action()
      .then(close)
      .catch((err) => setError(err instanceof Error ? err.message : String(err)));
  };
  const more = items.length - 1;

  const folder = item.destination.replace(/[\\/][^\\/]*$/, '');

  return (
    <Frame onClose={close} title={t.completeTitle}>
      <div className="flex items-center gap-3 rounded-lg border border-[var(--c-263244)] bg-[var(--c-0b0f19)] p-3">
        <div className="flex h-11 w-11 shrink-0 items-center justify-center rounded-lg bg-[var(--c-60a5fa)]/15">
          <File size={22} className="text-[var(--c-60a5fa)]" />
        </div>
        <div className="min-w-0 flex-1">
          <div
            className="truncate text-[14px] font-semibold text-[var(--c-e5e7eb)]"
            title={item.fileName}
          >
            {item.fileName}
          </div>
          <div className="truncate text-[12px] text-[var(--c-94a3b8)]" title={item.destination}>
            {[item.size != null ? formatBytes(item.size) : '', folder].filter(Boolean).join(' · ')}
          </div>
        </div>
      </div>
      {more > 0 && (
        <div className="mt-2 text-[12px] text-[var(--c-94a3b8)]">
          {fill(t.completeMore, { n: more })}
        </div>
      )}
      {error && (
        <div
          role="alert"
          className="mt-2 rounded-md border border-[var(--c-5b222c)] bg-[var(--c-2a1419)] px-3 py-2 text-[12px] text-[var(--c-fca5a5)]"
        >
          {error}
        </div>
      )}
      <div className="mt-auto flex items-center gap-2 pt-3">
        <Button variant="ghost" onClick={close}>
          {t.close}
        </Button>
        <div className="flex-1" />
        <Button onClick={() => run(() => api.revealInFolder(item.id))}>
          <FolderOpen size={14} />
          {t.openFolder}
        </Button>
        <Button
          variant="primary"
          autoFocus
          onClick={() => run(() => openDownloadFile(item.id, item.fileName, locale))}
        >
          <File size={14} />
          {t.openFile}
        </Button>
      </div>
    </Frame>
  );
}
