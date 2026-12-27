import { useCallback, useEffect, useState, type FormEvent } from 'react';
import { FolderOpen } from 'lucide-react';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { api, type BrowserOffer } from '../lib/ipc';
import { redactUrlClient } from '../lib/format';
import { getMessages } from '../lib/i18n';
import { m14 } from '../lib/i18n14';
import { useAppStore } from '../store/useAppStore';
import { Button, Dialog, Input } from './ui/primitives';

/**
 * Asks for the file name and folder of a download taken over from the
 * browser before it starts, as IDM does (ADR-030). Offers come one at a
 * time, oldest first; the browser's cookie never reaches this window.
 */
export function BrowserConfirmDialog({ onStarted }: { onStarted: () => void }) {
  const locale = useAppStore((s) => s.locale);
  const t = m14(locale);
  const base = getMessages(locale);
  const [offers, setOffers] = useState<BrowserOffer[]>([]);
  const [fileName, setFileName] = useState('');
  const [directory, setDirectory] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const offer = offers[0];

  const refresh = useCallback(() => {
    void api
      .pendingBrowserDownloads()
      .then(setOffers)
      .catch(() => {});
  }, []);

  // Offers made before this window listened (a cold start from the
  // browser) are fetched once; later ones arrive as events.
  useEffect(() => {
    refresh();
    const off = api.onBrowserConfirm(refresh);
    return () => void off.then((f) => f());
  }, [refresh]);

  useEffect(() => {
    setFileName(offer?.fileName ?? '');
    setDirectory(offer?.directory ?? '');
    setError(null);
  }, [offer?.token, offer?.fileName, offer?.directory]);

  if (!offer) return null;

  const finish = async (start: boolean, e?: FormEvent) => {
    e?.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await api.confirmBrowserDownload(offer.token, fileName, directory, start);
      onStarted();
      refresh();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };
  const discard = () => {
    void api
      .discardBrowserDownload(offer.token)
      .catch(() => {})
      .finally(refresh);
  };
  const browse = async () => {
    const picked = await openDialog({ directory: true, multiple: false, defaultPath: directory });
    if (typeof picked === 'string') setDirectory(picked);
  };

  return (
    <Dialog
      open
      onClose={discard}
      title={t.confirmTitle}
      description={`${t.confirmFrom}: ${redactUrlClient(offer.url)}`}
    >
      <form className="space-y-3" onSubmit={(e) => void finish(true, e)}>
        <label className="block space-y-1">
          <span className="text-[12px] font-medium text-[var(--c-cbd5e1)]">
            {base.fileNameLabel}
          </span>
          <Input
            value={fileName}
            onChange={(e) => setFileName(e.target.value)}
            autoFocus
            required
          />
        </label>
        <label className="block space-y-1">
          <span className="text-[12px] font-medium text-[var(--c-cbd5e1)]">{t.confirmFolder}</span>
          <div className="flex gap-2">
            <Input value={directory} onChange={(e) => setDirectory(e.target.value)} required />
            <Button type="button" onClick={() => void browse()}>
              <FolderOpen size={14} />
              {t.browse}
            </Button>
          </div>
        </label>
        {error && (
          <div
            role="alert"
            className="rounded-md border border-[var(--c-5b222c)] bg-[var(--c-2a1419)] px-3 py-2 text-[12px] text-[var(--c-fca5a5)]"
          >
            {error}
          </div>
        )}
        <div className="flex justify-end gap-2">
          <Button variant="ghost" onClick={discard} disabled={busy}>
            {base.cancel}
          </Button>
          <Button onClick={() => void finish(false)} disabled={busy}>
            {t.downloadLater}
          </Button>
          <Button type="submit" variant="primary" disabled={busy}>
            {t.startDownload}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}
