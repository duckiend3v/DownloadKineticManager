import { useEffect, useRef, useState, type FormEvent } from 'react';
import { ask } from '@tauri-apps/plugin-dialog';
import { isValidHttpUrl, suggestFilename } from '../lib/format';
import { getMessages } from '../lib/i18n';
import { fill, m14 } from '../lib/i18n14';
import { normalizeChecksum, parseHeaderLines } from '../lib/lists';
import type { AddDownloadInput, DesktopSettings, DuplicatePolicy } from '../lib/ipc';
import { useAppStore } from '../store/useAppStore';
import { Button, Dialog, Input, Switch } from './ui/primitives';

interface NewDownloadDialogProps {
  open: boolean;
  settings: DesktopSettings | null;
  onClose: () => void;
  onSubmit: (input: AddDownloadInput) => Promise<void>;
  /** Prefilled URL, e.g. from a clipboard offer. */
  initialUrl?: string;
}

export function NewDownloadDialog({
  open,
  settings,
  onClose,
  onSubmit,
  initialUrl,
}: NewDownloadDialogProps) {
  const locale = useAppStore((s) => s.locale);
  const t = getMessages(locale);
  const t14 = m14(locale);
  const [speedKib, setSpeedKib] = useState('0');
  const [proxyMode, setProxyMode] = useState<NonNullable<AddDownloadInput['proxyMode']>>('global');
  const [proxyUrl, setProxyUrl] = useState('');
  const [proxyUser, setProxyUser] = useState('');
  const [proxyPassword, setProxyPassword] = useState('');
  const [userAgent, setUserAgent] = useState('');
  const [headerText, setHeaderText] = useState('');
  const [duplicate, setDuplicate] = useState<DuplicatePolicy>('rename');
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
      setUrl(initialUrl ?? '');
      // Empty lets the engine pick the category folder (or the default).
      setDirectory('');
      setFileName(initialUrl ? suggestFilename(initialUrl) : '');
      setSpeedKib('0');
      setProxyMode('global');
      setProxyUrl('');
      setProxyUser('');
      setProxyPassword('');
      setUserAgent('');
      setHeaderText('');
      setDuplicate(settings?.duplicate ?? 'rename');
      setFileEdited(false);
      setWorkers(String(settings?.defaultWorkers ?? 8));
      setMaxRetries(String(settings?.maxRetries ?? 2));
      setAdaptive(settings?.adaptiveConcurrency ?? true);
      setDynamic(settings?.dynamicSegmentation ?? false);
      setSha256('');
      setError(null);
      window.setTimeout(() => urlRef.current?.focus(), 20);
    }
  }, [open, settings, initialUrl]);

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
    const checksum = normalizeChecksum(sha256);
    if (checksum === null) {
      setError(t14.checksumBad);
      return;
    }
    const headers = parseHeaderLines(headerText);
    if (!Array.isArray(headers)) {
      setError(fill(t14.headersBad, { n: headers.badLine }));
      return;
    }
    const speed = Number(speedKib || '0');
    if (!Number.isInteger(speed) || speed < 0) {
      setError(t14.speedLimit);
      return;
    }
    const input: AddDownloadInput = {
      url: url.trim(),
      directory: directory.trim() || undefined,
      fileName: fileName.trim() || undefined,
      workers: w,
      maxRetries: r,
      adaptive,
      dynamic,
      checksum: checksum || undefined,
      startImmediately,
      speedLimitKib: speed || undefined,
      proxyMode,
      proxyUrl: proxyMode === 'manual' ? proxyUrl.trim() : undefined,
      proxyUser: proxyMode === 'manual' ? proxyUser.trim() : undefined,
      proxyPassword: proxyMode === 'manual' && proxyPassword ? proxyPassword : undefined,
      userAgent: userAgent.trim() || undefined,
      headers: headers.length ? headers : undefined,
      duplicate,
    };
    setSubmitting(true);
    setError(null);
    try {
      try {
        await onSubmit(input);
      } catch (err) {
        const msg = err instanceof Error ? err.message : String(err);
        if (!msg.startsWith('Confirm replacing')) throw err;
        const name = fileName.trim() || suggestFilename(url);
        const yes = await ask(fill(t14.confirmOverwrite, { name }), {
          title: t14.confirmOverwriteTitle,
          kind: 'warning',
        });
        if (!yes) return;
        await onSubmit({ ...input, confirmOverwrite: true });
      }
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
          <label
            htmlFor="dl-url"
            className="mb-1 block text-[11.5px] font-medium text-[var(--c-cbd5e1)]"
          >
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
              className="mb-1 block text-[11.5px] font-medium text-[var(--c-cbd5e1)]"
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
            <label
              htmlFor="dl-dir"
              className="mb-1 block text-[11.5px] font-medium text-[var(--c-cbd5e1)]"
            >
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
              className="mb-1 block text-[11.5px] font-medium text-[var(--c-cbd5e1)]"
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
              className="mb-1 block text-[11.5px] font-medium text-[var(--c-cbd5e1)]"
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
          <label
            htmlFor="dl-sha"
            className="mb-1 block text-[11.5px] font-medium text-[var(--c-cbd5e1)]"
          >
            {t14.checksum}
          </label>
          <Input
            id="dl-sha"
            className="font-mono text-[11.5px]"
            placeholder={t14.checksumHint}
            value={sha256}
            onChange={(e) => setSha256(e.target.value)}
          />
        </div>

        <div className="grid grid-cols-2 gap-3 rounded-md border border-[var(--c-263244)] bg-[var(--c-0d1320)] p-2.5">
          <div className="flex items-center justify-between gap-2">
            <label htmlFor="dl-adaptive" className="text-[12px] text-[var(--c-cbd5e1)]">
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
            <label htmlFor="dl-dynamic" className="text-[12px] text-[var(--c-cbd5e1)]">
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

        <details className="rounded-md border border-[var(--c-263244)] bg-[var(--c-0d1320)] p-2.5">
          <summary className="cursor-pointer text-[12px] font-medium text-[var(--c-cbd5e1)]">
            {t14.advanced}
          </summary>
          <div className="mt-2.5 space-y-2.5">
            <div className="grid grid-cols-2 gap-2.5">
              <label className="block text-[11.5px] text-[var(--c-cbd5e1)]">
                {t14.speedLimit}
                <Input
                  type="number"
                  min={0}
                  value={speedKib}
                  onChange={(e) => setSpeedKib(e.target.value)}
                />
              </label>
              <label className="block text-[11.5px] text-[var(--c-cbd5e1)]">
                {t14.duplicate}
                <select
                  className="h-8 w-full rounded-md border border-[var(--c-263244)] bg-[var(--c-0d1320)] px-2 text-[12.5px] text-[var(--c-e5e7eb)]"
                  value={duplicate}
                  onChange={(e) => setDuplicate(e.target.value as DuplicatePolicy)}
                >
                  <option value="rename">{t14.duplicateRename}</option>
                  <option value="skip">{t14.duplicateSkip}</option>
                  <option value="overwrite">{t14.duplicateOverwrite}</option>
                </select>
              </label>
            </div>
            <label className="block text-[11.5px] text-[var(--c-cbd5e1)]">
              {t14.proxyMode}
              <select
                className="h-8 w-full rounded-md border border-[var(--c-263244)] bg-[var(--c-0d1320)] px-2 text-[12.5px] text-[var(--c-e5e7eb)]"
                value={proxyMode}
                onChange={(e) => setProxyMode(e.target.value as typeof proxyMode)}
              >
                <option value="global">{t14.proxyGlobal}</option>
                <option value="system">{t14.proxySystem}</option>
                <option value="direct">{t14.proxyDirect}</option>
                <option value="manual">{t14.proxyManual}</option>
              </select>
            </label>
            {proxyMode === 'manual' && (
              <div className="grid grid-cols-3 gap-2.5">
                <Input
                  aria-label={t14.proxyUrl}
                  placeholder={t14.proxyUrl}
                  value={proxyUrl}
                  onChange={(e) => setProxyUrl(e.target.value)}
                  spellCheck={false}
                />
                <Input
                  aria-label={t14.proxyUser}
                  placeholder={t14.proxyUser}
                  value={proxyUser}
                  onChange={(e) => setProxyUser(e.target.value)}
                  autoComplete="off"
                />
                <Input
                  aria-label={t14.proxyPassword}
                  placeholder={t14.proxyPassword}
                  type="password"
                  value={proxyPassword}
                  onChange={(e) => setProxyPassword(e.target.value)}
                  autoComplete="new-password"
                />
              </div>
            )}
            <label className="block text-[11.5px] text-[var(--c-cbd5e1)]">
              {t14.userAgent}
              <Input
                placeholder={t14.userAgentHint}
                value={userAgent}
                onChange={(e) => setUserAgent(e.target.value)}
                spellCheck={false}
              />
            </label>
            <label className="block text-[11.5px] text-[var(--c-cbd5e1)]">
              {t14.headers}
              <textarea
                className="w-full rounded-md border border-[var(--c-263244)] bg-[var(--c-0b0f19)] p-2 font-mono text-[12px] text-[var(--c-e5e7eb)]"
                rows={3}
                value={headerText}
                onChange={(e) => setHeaderText(e.target.value)}
                spellCheck={false}
              />
              <span className="text-[11px] text-[var(--c-64748b)]">
                {t14.perDownloadHeadersHint}
              </span>
            </label>
          </div>
        </details>

        {error && (
          <div
            role="alert"
            className="rounded-md border border-[var(--c-5b222c)] bg-[var(--c-2a1419)] px-3 py-2 text-[12px] text-[var(--c-fca5a5)]"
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
