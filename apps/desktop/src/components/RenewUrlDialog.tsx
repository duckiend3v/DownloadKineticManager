import { useEffect, useRef, useState, type FormEvent } from 'react';
import { isValidHttpUrl } from '../lib/format';
import { getMessages } from '../lib/i18n';
import { useAppStore } from '../store/useAppStore';
import { Button, Dialog, Input } from './ui/primitives';

interface RenewUrlDialogProps {
  open: boolean;
  fileName: string;
  onClose: () => void;
  onSubmit: (url: string) => Promise<void>;
}

export function RenewUrlDialog({ open, fileName, onClose, onSubmit }: RenewUrlDialogProps) {
  const locale = useAppStore((s) => s.locale);
  const t = getMessages(locale);
  const inputRef = useRef<HTMLInputElement>(null);
  const [url, setUrl] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (open) {
      setUrl('');
      setError(null);
      window.setTimeout(() => inputRef.current?.focus(), 20);
    }
  }, [open]);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!isValidHttpUrl(url)) {
      setError(t.errInvalidUrl);
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await onSubmit(url.trim());
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      open={open}
      onClose={onClose}
      title={t.renewUrlTitle}
      description={`${t.renewUrlDesc} ${fileName}.`}
    >
      <form className="space-y-3" onSubmit={(e) => void handleSubmit(e)}>
        <Input
          ref={inputRef}
          placeholder="https://example.com/file?token=..."
          value={url}
          onChange={(e) => {
            setUrl(e.target.value);
            setError(null);
          }}
          required
        />
        {error && (
          <div className="rounded-md border border-[var(--c-5b222c)] bg-[var(--c-2a1419)] px-3 py-2 text-[12px] text-[var(--c-fca5a5)]">
            {error}
          </div>
        )}
        <div className="flex justify-end gap-2">
          <Button variant="ghost" onClick={onClose} disabled={busy}>
            {t.cancel}
          </Button>
          <Button type="submit" variant="primary" disabled={busy}>
            {busy ? t.resuming : t.resumeDownload}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}
