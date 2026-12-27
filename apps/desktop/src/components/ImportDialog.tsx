import { useEffect, useState } from 'react';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { api, type ImportPreview } from '../lib/ipc';
import { fill, m14 } from '../lib/i18n14';
import { getMessages } from '../lib/i18n';
import { useAppStore } from '../store/useAppStore';
import { Button, Dialog } from './ui/primitives';

/**
 * Pick a TXT or CSV list, preview what is valid, then queue it. `given`
 * is a preview made from links or a list dropped on the window.
 */
export function ImportDialog({
  open,
  onClose,
  given,
}: {
  open: boolean;
  onClose: () => void;
  given?: ImportPreview | null;
}) {
  const locale = useAppStore((s) => s.locale);
  const pushToast = useAppStore((s) => s.pushToast);
  const t = m14(locale);
  const base = getMessages(locale);
  const [preview, setPreview] = useState<ImportPreview | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    setPreview(given ?? null);
    setError(null);
    if (given) return;
    void openDialog({
      multiple: false,
      filters: [{ name: 'TXT / CSV', extensions: ['txt', 'csv'] }],
    })
      .then(async (path) => {
        if (cancelled) return;
        if (typeof path !== 'string') return onClose();
        setPreview(await api.previewImport(path));
      })
      .catch((err) => setError(String(err)));
    return () => {
      cancelled = true;
    };
  }, [open, onClose, given]);

  const add = async (start: boolean) => {
    if (!preview) return;
    setBusy(true);
    try {
      const issues = await api.importDownloads(preview.rows, start);
      const added = preview.rows.length - issues.length;
      pushToast({
        id: 0,
        kind: issues.length ? 'warning' : 'completed',
        fileName: `${t.imported}: ${added}`,
        message: issues
          .slice(0, 3)
          .map((i) => `${fill(t.importLine, { n: i.line })}: ${i.message}`)
          .join('; '),
      });
      onClose();
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      open={open && (preview !== null || error !== null)}
      onClose={onClose}
      title={t.importTitle}
    >
      <div className="space-y-3 text-[12.5px]">
        {preview && (
          <>
            <p className="text-[var(--c-e5e7eb)]">
              {preview.rows.length ? fill(t.importReady, { n: preview.rows.length }) : t.importNone}
            </p>
            {preview.rows.length > 0 && (
              <ul className="max-h-40 overflow-y-auto rounded-md border border-[var(--c-263244)] bg-[var(--c-0d1320)] p-2 font-mono text-[11.5px] text-[var(--c-cbd5e1)]">
                {preview.rows.slice(0, 200).map((r) => (
                  <li key={r.line} className="truncate">
                    {r.fileName ? `${r.fileName} ← ` : ''}
                    {r.url}
                  </li>
                ))}
              </ul>
            )}
            {preview.issues.length > 0 && (
              <div>
                <div className="text-[12px] font-medium text-[var(--c-fcd34d)]">
                  {t.importIssues}
                </div>
                <ul className="max-h-28 overflow-y-auto text-[11.5px] text-[var(--c-94a3b8)]">
                  {preview.issues.slice(0, 200).map((i) => (
                    <li key={`${i.line}-${i.message}`}>
                      {fill(t.importLine, { n: i.line })}: {i.message}
                    </li>
                  ))}
                </ul>
              </div>
            )}
          </>
        )}
        {error && (
          <p role="alert" className="text-[var(--c-fca5a5)]">
            {error}
          </p>
        )}
        <div className="flex justify-end gap-2">
          <Button onClick={onClose}>{base.cancel}</Button>
          {preview && preview.rows.length > 0 && (
            <>
              <Button disabled={busy} onClick={() => void add(false)}>
                {t.importAddPaused}
              </Button>
              <Button variant="primary" disabled={busy} onClick={() => void add(true)}>
                {t.importStartNow}
              </Button>
            </>
          )}
        </div>
      </div>
    </Dialog>
  );
}
