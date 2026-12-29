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

  return (
    <Frame onClose={close} title={t.completeTitle} description={item.destination}>
      <div className="space-y-3">
        <div className="flex items-center gap-3">
          <File size={28} className="shrink-0 text-[var(--c-60a5fa)]" />
          <div className="min-w-0">
            <div
              className="truncate text-[14px] font-semibold text-[var(--c-e5e7eb)]"
              title={item.fileName}
            >
              {item.fileName}
            </div>
            <div className="text-[12px] text-[var(--c-94a3b8)]">
              {item.size != null ? formatBytes(item.size) : ''}
              {more > 0 ? (item.size != null ? ' · ' : '') + fill(t.completeMore, { n: more }) : ''}
            </div>
          </div>
        </div>
        {error && (
          <div
            role="alert"
            className="rounded-md border border-[var(--c-5b222c)] bg-[var(--c-2a1419)] px-3 py-2 text-[12px] text-[var(--c-fca5a5)]"
          >
            {error}
          </div>
        )}
        <div className="flex justify-end gap-2">
          <Button variant="ghost" onClick={close}>
            {t.close}
          </Button>
          <Button onClick={() => run(() => api.revealInFolder(item.id))}>
            <FolderOpen size={14} />
            {t.openFolder}
          </Button>
          <Button
            variant="primary"
            autoFocus
            onClick={() => run(() => openDownloadFile(item.id, item.fileName, locale))}
          >
            {t.openFile}
          </Button>
        </div>
      </div>
    </Frame>
  );
}
