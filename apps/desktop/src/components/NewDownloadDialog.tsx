import { useEffect, useRef, useState, type FormEvent } from 'react';
import { isValidHttpUrl, parseOptionalSha256, suggestFilename } from '../lib/format';
import { getMessages } from '../lib/i18n';
import type { AddDownloadInput, DesktopSettings } from '../lib/ipc';
import { useAppStore } from '../store/useAppStore';
import { Button, Dialog, Input, Switch } from './ui/primitives';

interface NewDownloadDialogProps {
  open: boolean;
  settings: DesktopSettings | null;
  onClose: () => void;
  onSubmit: (input: AddDownloadInput) => Promise<void>;
}

export function NewDownloadDialog({ open, settings, onClose, onSubmit }: NewDownloadDialogProps) {
  const locale = useAppStore((s) => s.locale);
  const t = getMessages(locale);
  const urlRef = useRef<HTMLInputElement>(null);
  const [url, setUrl] = useState('');
  const [directory, setDirectory] = useState('');
  const [fileName, setFileName] = useState('');
  const [fileEdited, setFileEdited] = useState(false);
  const [workers, setWorkers] = useState('8');
  const [maxRetries, setMaxRetries] = useState('2');
  const [adaptive, setAdaptive] = useState(true);
  const [dynamic, setDynamic] = useState(false);
  const [sha256, setSha256] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (open) {
      setUrl('');
      setDirectory(settings?.downloadDir ?? '');
      setFileName('');
      setFileEdited(false);
      setWorkers(String(settings?.defaultWorkers ?? 8));
      setMaxRetries(String(settings?.maxRetries ?? 2));
      setAdaptive(settings?.adaptiveConcurrency ?? true);
      setDynamic(settings?.dynamicSegmentation ?? false);
      setSha256('');
      setError(null);
      window.setTimeout(() => urlRef.current?.focus(), 20);
    }
  }, [open, settings]);

  const handleUrlChange = (next: string) => {
    setUrl(next);
    setError(null);
    if (!fileEdited) {
      setFileName(suggestFilename(next));
    }
  };

  const submit = async (startImmediately: boolean, e?: FormEvent) => {
    e?.preventDefault();
    if (!isValidHttpUrl(url)) {
      setError(t.errInvalidUrl);
      return;
    }
    const w = Number(workers);
    if (!Number.isInteger(w) || w < 1 || w > 64) {
      setError(t.errWorkersRange);
      return;
    }
    const r = Number(maxRetries);
    if (!Number.isInteger(r) || r < 0 || r > 20) {
      setError(t.errRetriesRange);
      return;
    }
    const parsedHash = parseOptionalSha256(sha256);
    if (parsedHash === null) {
      setError(t.errShaFormat);
      return;
    }
    setSubmitting(true);
    setError(null);
    try {
      await onSubmit({
        url: url.trim(),
        directory: directory.trim() || undefined,
        fileName: fileName.trim() || undefined,
        workers: w,
        maxRetries: r,
        adaptive,
        dynamic,
        expectedSha256: parsedHash || undefined,
        startImmediately,
      });
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Dialog
      open={open}
      onClose={onClose}
      title={t.newDownloadTitle}
      description={t.newDownloadDesc}
    >
      <form className="space-y-3" onSubmit={(e) => void submit(true, e)}>
        <div>
          <label htmlFor="dl-url" className="mb-1 block text-[11.5px] font-medium text-[#CBD5E1]">
            {t.sourceUrlLabel}
          </label>
          <Input
            ref={urlRef}
            id="dl-url"
            name="url"
            placeholder="https://example.com/file.iso"
            value={url}
            onChange={(e) => handleUrlChange(e.target.value)}
            required
          />
        </div>

        <div className="grid grid-cols-2 gap-2.5">
          <div>
            <label
              htmlFor="dl-name"
              className="mb-1 block text-[11.5px] font-medium text-[#CBD5E1]"
            >
              {t.fileNameLabel}
            </label>
            <Input
              id="dl-name"
              placeholder={t.autoDetectedPlaceholder}
              value={fileName}
              onChange={(e) => {
                setFileEdited(true);
                setFileName(e.target.value);
              }}
            />
          </div>
          <div>
            <label htmlFor="dl-dir" className="mb-1 block text-[11.5px] font-medium text-[#CBD5E1]">
              {t.destFolderLabel}
            </label>
            <Input
              id="dl-dir"
              placeholder={t.defaultDownloadsPlaceholder}
              value={directory}
              onChange={(e) => setDirectory(e.target.value)}
            />
          </div>
        </div>

        <div className="grid grid-cols-2 gap-2.5">
          <div>
            <label
              htmlFor="dl-workers"
              className="mb-1 block text-[11.5px] font-medium text-[#CBD5E1]"
            >
              {t.maxWorkersLabel}
            </label>
            <Input
              id="dl-workers"
              type="number"
              min={1}
              max={64}
              value={workers}
              onChange={(e) => setWorkers(e.target.value)}
            />
          </div>
          <div>
            <label
              htmlFor="dl-retries"
              className="mb-1 block text-[11.5px] font-medium text-[#CBD5E1]"
            >
              {t.retryBudgetLabel}
            </label>
            <Input
              id="dl-retries"
              type="number"
              min={0}
              max={20}
              value={maxRetries}
              onChange={(e) => setMaxRetries(e.target.value)}
            />
          </div>
        </div>

        <div>
          <label htmlFor="dl-sha" className="mb-1 block text-[11.5px] font-medium text-[#CBD5E1]">
            {t.expectedShaLabel}
          </label>
          <Input
            id="dl-sha"
            className="font-mono text-[11.5px]"
            placeholder={t.shaPlaceholder}
            value={sha256}
            onChange={(e) => setSha256(e.target.value)}
          />
        </div>

        <div className="grid grid-cols-2 gap-3 rounded-md border border-[#263244] bg-[#0D1320] p-2.5">
          <div className="flex items-center justify-between gap-2">
            <label htmlFor="dl-adaptive" className="text-[12px] text-[#CBD5E1]">
              {t.adaptiveConcurrency}
            </label>
            <Switch
              id="dl-adaptive"
              checked={adaptive}
              onChange={setAdaptive}
              label={t.adaptiveConcurrency}
            />
          </div>
          <div className="flex items-center justify-between gap-2">
            <label htmlFor="dl-dynamic" className="text-[12px] text-[#CBD5E1]">
              {t.dynamicSegments}
            </label>
            <Switch
              id="dl-dynamic"
              checked={dynamic}
              onChange={setDynamic}
              label={t.dynamicSegments}
            />
          </div>
        </div>

        {error && (
          <div
            role="alert"
            className="rounded-md border border-[#5B222C] bg-[#2A1419] px-3 py-2 text-[12px] text-[#FCA5A5]"
          >
            {error}
          </div>
        )}

        <div className="flex items-center justify-end gap-2 pt-1">
          <Button variant="ghost" onClick={onClose} disabled={submitting}>
            {t.cancel}
          </Button>
          <Button onClick={() => void submit(false)} disabled={submitting}>
            {t.addToQueue}
          </Button>
          <Button type="submit" variant="primary" disabled={submitting}>
            {submitting ? t.starting : t.startDownload}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}
