import { useEffect, useState, type FormEvent } from 'react';
import { RefreshCw, Save } from 'lucide-react';
import { duration } from '../status';
import { getMessages, type Locale } from '../lib/i18n';
import type { DesktopSettings, EngineStatus } from '../lib/ipc';
import { useAppStore } from '../store/useAppStore';
import { Button, Input, Switch } from './ui/primitives';

interface SettingsViewProps {
  settings: DesktopSettings | null;
  engine: EngineStatus | null;
  engineError: boolean;
  engineFetching: boolean;
  onRefreshEngine: () => void;
  onSave: (next: DesktopSettings) => Promise<void>;
  onQuickLanguage?: (locale: Locale) => void;
}

export function SettingsView({
  settings,
  engine,
  engineError,
  engineFetching,
  onRefreshEngine,
  onSave,
  onQuickLanguage,
}: SettingsViewProps) {
  const locale = useAppStore((s) => s.locale);
  const t = getMessages(locale);
  const [form, setForm] = useState<DesktopSettings | null>(settings);
  const [saving, setSaving] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    setForm(settings);
  }, [settings]);

  if (!form) {
    return (
      <div className="flex flex-1 items-center justify-center text-[12.5px] text-[#94A3B8]">
        {t.loadingSettings}
      </div>
    );
  }

  const updateNum = (field: keyof DesktopSettings, raw: string, fallback: number) => {
    const parsed = raw.trim() === '' ? fallback : Number(raw);
    if (Number.isFinite(parsed)) {
      setForm({ ...form, [field]: parsed });
    }
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setSaving(true);
    setMessage(null);
    setError(null);
    try {
      await onSave(form);
      setMessage(getMessages(form.language).settingsSaved);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  };

  const handleLanguagePick = (next: Locale) => {
    setForm({ ...form, language: next });
    setMessage(null);
    setError(null);
    if (onQuickLanguage) {
      onQuickLanguage(next);
    }
  };

  return (
    <div className="min-h-0 flex-1 overflow-y-auto p-4">
      <div className="mx-auto max-w-[700px] space-y-4">
        <div>
          <h1 className="text-[16px] font-semibold text-[#E5E7EB]">{t.settingsTitle}</h1>
          <p className="text-[12px] text-[#94A3B8]">{t.settingsSubtitle}</p>
        </div>

        <form className="space-y-4" onSubmit={(e) => void handleSubmit(e)}>
          <div className="rounded-lg border border-[#263244] bg-[#111827] p-4">
            <h2 className="text-[13px] font-medium text-[#E5E7EB]">{t.languageSection}</h2>
            <div className="mt-2.5 flex flex-wrap items-center justify-between gap-3">
              <div>
                <div className="text-[12.5px] font-medium text-[#E5E7EB]">{t.languageLabel}</div>
                <p className="text-[11px] text-[#94A3B8]">{t.languageDesc}</p>
              </div>
              <div
                role="radiogroup"
                aria-label={t.languageLabel}
                className="inline-flex rounded-md border border-[#263244] bg-[#0D1320] p-0.5"
              >
                {(
                  [
                    { id: 'en', label: 'English' },
                    { id: 'vi', label: 'Tiếng Việt' },
                  ] as const
                ).map((opt) => {
                  const selected = form.language === opt.id;
                  return (
                    <button
                      key={opt.id}
                      type="button"
                      role="radio"
                      aria-checked={selected}
                      onClick={() => handleLanguagePick(opt.id)}
                      className={`rounded px-3 py-1 text-[12px] font-medium transition-colors ${
                        selected ? 'bg-[#3B82F6] text-white' : 'text-[#94A3B8] hover:text-[#E5E7EB]'
                      }`}
                    >
                      {opt.label}
                    </button>
                  );
                })}
              </div>
            </div>
          </div>

          <div className="space-y-3 rounded-lg border border-[#263244] bg-[#111827] p-4">
            <h2 className="text-[13px] font-medium text-[#E5E7EB]">{t.transfersStorageHeading}</h2>
            <div>
              <label
                htmlFor="set-dir"
                className="mb-1 block text-[11.5px] font-medium text-[#CBD5E1]"
              >
                {t.defaultDownloadDir}
              </label>
              <Input
                id="set-dir"
                value={form.downloadDir}
                onChange={(e) => setForm({ ...form, downloadDir: e.target.value })}
              />
            </div>

            <div>
              <label
                htmlFor="set-ffmpeg"
                className="mb-1 block text-[11.5px] font-medium text-[#CBD5E1]"
              >
                {t.ffmpegDirLabel}
              </label>
              <Input
                id="set-ffmpeg"
                value={form.ffmpegDir ?? ''}
                placeholder={t.ffmpegDirPlaceholder}
                onChange={(e) => setForm({ ...form, ffmpegDir: e.target.value.trim() || null })}
              />
              <p className="mt-1 text-[11px] text-[#94A3B8]">{t.ffmpegDirDesc}</p>
            </div>

            <div className="grid grid-cols-3 gap-3 max-sm:grid-cols-1">
              <div>
                <label
                  htmlFor="set-concurrent"
                  className="mb-1 block text-[11.5px] font-medium text-[#CBD5E1]"
                >
                  {t.concurrentDownloadsLabel}
                </label>
                <Input
                  id="set-concurrent"
                  type="number"
                  min={1}
                  max={8}
                  value={form.maxConcurrentDownloads}
                  onChange={(e) => updateNum('maxConcurrentDownloads', e.target.value, 1)}
                />
              </div>
              <div>
                <label
                  htmlFor="set-workers"
                  className="mb-1 block text-[11.5px] font-medium text-[#CBD5E1]"
                >
                  {t.defaultWorkersLabel}
                </label>
                <Input
                  id="set-workers"
                  type="number"
                  min={1}
                  max={64}
                  value={form.defaultWorkers}
                  onChange={(e) => updateNum('defaultWorkers', e.target.value, 1)}
                />
              </div>
              <div>
                <label
                  htmlFor="set-retries"
                  className="mb-1 block text-[11.5px] font-medium text-[#CBD5E1]"
                >
                  {t.defaultRetriesLabel}
                </label>
                <Input
                  id="set-retries"
                  type="number"
                  min={0}
                  max={20}
                  value={form.maxRetries}
                  onChange={(e) => updateNum('maxRetries', e.target.value, 0)}
                />
              </div>
            </div>

            <div className="grid grid-cols-3 gap-3 max-sm:grid-cols-1">
              <div>
                <label
                  htmlFor="set-block"
                  className="mb-1 block text-[11.5px] font-medium text-[#CBD5E1]"
                >
                  {t.diskBlockSizeLabel}
                </label>
                <select
                  id="set-block"
                  value={form.blockKib}
                  onChange={(e) => updateNum('blockKib', e.target.value, 256)}
                  className="h-8 w-full rounded-md border border-[#263244] bg-[#0D1320] px-2 text-[12.5px] text-[#E5E7EB]"
                >
                  {[64, 128, 256, 512, 1024].map((kb) => (
                    <option key={kb} value={kb}>
                      {kb} KiB
                    </option>
                  ))}
                </select>
              </div>
              <div>
                <label
                  htmlFor="set-mem"
                  className="mb-1 block text-[11.5px] font-medium text-[#CBD5E1]"
                >
                  {t.bufferBudgetLabel}
                </label>
                <Input
                  id="set-mem"
                  type="number"
                  min={1}
                  max={2048}
                  value={form.memoryMib}
                  onChange={(e) => updateNum('memoryMib', e.target.value, 64)}
                />
              </div>
              <div>
                <label
                  htmlFor="set-hz"
                  className="mb-1 block text-[11.5px] font-medium text-[#CBD5E1]"
                >
                  {t.progressHzLabel}
                </label>
                <Input
                  id="set-hz"
                  type="number"
                  min={4}
                  max={10}
                  value={form.progressHz}
                  onChange={(e) => updateNum('progressHz', e.target.value, 6)}
                />
              </div>
            </div>

            <div className="divide-y divide-[#1E293B] rounded-md border border-[#263244] bg-[#0D1320] px-3">
              {[
                {
                  id: 'set-adaptive',
                  label: t.adaptiveConcurrency,
                  desc: t.adaptiveDesc,
                  checked: form.adaptiveConcurrency,
                  onChange: (v: boolean) => setForm({ ...form, adaptiveConcurrency: v }),
                },
                {
                  id: 'set-dynamic',
                  label: t.dynamicSegments,
                  desc: t.dynamicDesc,
                  checked: form.dynamicSegmentation,
                  onChange: (v: boolean) => setForm({ ...form, dynamicSegmentation: v }),
                },
                {
                  id: 'set-prealloc',
                  label: t.preallocateLabel,
                  desc: t.preallocateDesc,
                  checked: form.preallocate,
                  onChange: (v: boolean) => setForm({ ...form, preallocate: v }),
                },
                {
                  id: 'set-tray',
                  label: t.closeToTrayLabel,
                  desc: t.closeToTrayDesc,
                  checked: form.closeToTray,
                  onChange: (v: boolean) => setForm({ ...form, closeToTray: v }),
                },
                {
                  id: 'set-notify',
                  label: t.notifyOnCompleteLabel,
                  desc: t.notifyOnCompleteDesc,
                  checked: form.notifyOnComplete,
                  onChange: (v: boolean) => setForm({ ...form, notifyOnComplete: v }),
                },
              ].map((opt) => (
                <div key={opt.id} className="flex items-center justify-between gap-3 py-2.5">
                  <div>
                    <label htmlFor={opt.id} className="text-[12.5px] font-medium text-[#E5E7EB]">
                      {opt.label}
                    </label>
                    <p className="text-[11px] text-[#94A3B8]">{opt.desc}</p>
                  </div>
                  <Switch
                    id={opt.id}
                    checked={opt.checked}
                    onChange={opt.onChange}
                    label={opt.label}
                  />
                </div>
              ))}
            </div>

            {error && (
              <div className="rounded-md border border-[#5B222C] bg-[#2A1419] px-3 py-2 text-[12px] text-[#FCA5A5]">
                {error}
              </div>
            )}
            {message && (
              <div
                role="status"
                className="rounded-md border border-[#1E4D31] bg-[#0F2418] px-3 py-2 text-[12px] text-[#86EFAC]"
              >
                {message}
              </div>
            )}

            <div className="flex justify-end">
              <Button type="submit" variant="primary" disabled={saving}>
                <Save size={14} />
                {saving ? t.saving : t.saveSettings}
              </Button>
            </div>
          </div>
        </form>

        <div className="rounded-lg border border-[#263244] bg-[#111827] p-4">
          <div className="flex items-center justify-between gap-2">
            <div>
              <h2 className="text-[13px] font-medium text-[#E5E7EB]">
                {engineFetching
                  ? t.checkingEngine
                  : engine && !engineError
                    ? t.engineConnected
                    : t.engineUnavailable}
              </h2>
              <p className="text-[11.5px] text-[#94A3B8]">{t.engineSnapshotDesc}</p>
            </div>
            <Button size="sm" onClick={onRefreshEngine} disabled={engineFetching}>
              <RefreshCw size={13} />
              {t.checkAgain}
            </Button>
          </div>
          <dl className="mt-3 divide-y divide-[#1E293B] rounded-md border border-[#263244] bg-[#0D1320]">
            <div className="flex items-center justify-between px-3 py-2 text-[12px]">
              <dt className="text-[#94A3B8]">{t.engineVersion}</dt>
              <dd className="font-mono text-[#E5E7EB] tabular-nums">
                {engine && !engineError ? `v${engine.version}` : '—'}
              </dd>
            </div>
            <div className="flex items-center justify-between px-3 py-2 text-[12px]">
              <dt className="text-[#94A3B8]">{t.platform}</dt>
              <dd className="font-mono text-[#E5E7EB]">
                {engine && !engineError ? `${engine.platform} / ${engine.architecture}` : '—'}
              </dd>
            </div>
            <div className="flex items-center justify-between px-3 py-2 text-[12px]">
              <dt className="text-[#94A3B8]">{t.uptimeLastCheck}</dt>
              <dd className="font-mono text-[#E5E7EB] tabular-nums">
                {engine && !engineError ? duration(engine.uptimeMs) : '—'}
              </dd>
            </div>
          </dl>
        </div>
      </div>
    </div>
  );
}
