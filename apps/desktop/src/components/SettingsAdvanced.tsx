import { useEffect, useState, type ReactNode } from 'react';
import { Activity, Download, KeyRound, Trash2, Upload } from 'lucide-react';
import { useSettingsDraft } from '../lib/autosave';
import { AutosaveStatus } from './AutosaveStatus';
import { open as openDialog, save as saveDialog } from '@tauri-apps/plugin-dialog';
import { api, type DesktopSettings, type DiagnosticReport } from '../lib/ipc';
import type { Theme } from '../lib/ipcParsers';
import { fill, m14 } from '../lib/i18n14';
import { getMessages } from '../lib/i18n';
import { formatBytes } from '../lib/format';
import {
  formatCategoryLines,
  formatHeaderLines,
  parseCategoryLines,
  parseHeaderLines,
} from '../lib/lists';
import { useAppStore } from '../store/useAppStore';
import { Button, Input, Switch } from './ui/primitives';
import { ImportDialog } from './ImportDialog';
import { UpdateSection } from './UpdateSection';
import { UPDATE_MESSAGES } from '../lib/update';

interface Props {
  settings: DesktopSettings;
  /** Saves only the changed keys, on top of the latest saved settings. */
  onSave: (patch: Partial<DesktopSettings>) => Promise<void>;
}

function Section({ title, desc, children }: { title: string; desc?: string; children: ReactNode }) {
  return (
    <section className="space-y-3 rounded-lg border border-[var(--c-263244)] bg-[var(--c-111827)] p-4">
      <div>
        <h2 className="text-[13px] font-medium text-[var(--c-e5e7eb)]">{title}</h2>
        {desc && <p className="text-[11.5px] text-[var(--c-94a3b8)]">{desc}</p>}
      </div>
      {children}
    </section>
  );
}

function Field({ label, hint, children }: { label: string; hint?: string; children: ReactNode }) {
  return (
    <label className="block space-y-1">
      <span className="text-[12px] font-medium text-[var(--c-cbd5e1)]">{label}</span>
      {children}
      {hint && <span className="block text-[11px] text-[var(--c-64748b)]">{hint}</span>}
    </label>
  );
}

function Toggle({
  label,
  hint,
  checked,
  onChange,
}: {
  label: string;
  hint?: string;
  checked: boolean;
  onChange: (v: boolean) => void;
}) {
  return (
    <div className="flex items-center justify-between gap-3">
      <div>
        <div className="text-[12.5px] text-[var(--c-e5e7eb)]">{label}</div>
        {hint && <div className="text-[11px] text-[var(--c-64748b)]">{hint}</div>}
      </div>
      <Switch checked={checked} onChange={onChange} label={label} />
    </div>
  );
}

/** Theme, its background and accent, for the picker swatches. */
const THEME_SWATCHES: [Theme, string, string][] = [
  ['system', '#64748b', '#f8fafc'],
  ['light', '#f8fafc', '#2563eb'],
  ['dark', '#0b0f19', '#3b82f6'],
  ['ocean', '#081419', '#06b6d4'],
  ['forest', '#08110d', '#10b981'],
  ['sunset', '#140c0a', '#f97316'],
  ['violet', '#0e0b18', '#8b5cf6'],
  ['graphite', '#111111', '#a3a3a3'],
];
const THEME_LABEL = {
  system: 'themeSystem',
  light: 'themeLight',
  dark: 'themeDark',
  ocean: 'themeOcean',
  forest: 'themeForest',
  sunset: 'themeSunset',
  violet: 'themeViolet',
  graphite: 'themeGraphite',
} as const satisfies Record<Theme, string>;

const selectClass =
  'h-8 w-full rounded-md border border-[var(--c-263244)] bg-[var(--c-0d1320)] px-2 text-[12.5px] text-[var(--c-e5e7eb)]';
const areaClass =
  'w-full rounded-md border border-[var(--c-263244)] bg-[var(--c-0d1320)] p-2 font-mono text-[12px] text-[var(--c-e5e7eb)] focus:border-[var(--c-3b82f6)] focus:outline-none';

export function SettingsAdvanced({ settings, onSave }: Props) {
  const locale = useAppStore((s) => s.locale);
  const pushToast = useAppStore((s) => s.pushToast);
  const t = m14(locale);
  const base = getMessages(locale);
  // Every change saves itself; the text areas save once they parse.
  const { form, setForm, state, error: saveError } = useSettingsDraft(settings, onSave);
  const [headerText, setHeaderText] = useState(formatHeaderLines(settings.network.headers));
  const [categoryText, setCategoryText] = useState(formatCategoryLines(settings.categories));
  const [password, setPassword] = useState('');
  const [testUrl, setTestUrl] = useState('');
  const [report, setReport] = useState<DiagnosticReport | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [importOpen, setImportOpen] = useState(false);

  // Refresh the text areas only when the saved lists differ from what the
  // text already says, so saving never rewrites what is being typed.
  useEffect(() => {
    setHeaderText((text) => {
      const parsed = parseHeaderLines(text);
      return JSON.stringify(parsed) === JSON.stringify(settings.network.headers)
        ? text
        : formatHeaderLines(settings.network.headers);
    });
    setCategoryText((text) => {
      const parsed = parseCategoryLines(text);
      return JSON.stringify(parsed) === JSON.stringify(settings.categories)
        ? text
        : formatCategoryLines(settings.categories);
    });
  }, [settings]);

  const net = form.network;
  const setNet = (patch: Partial<DesktopSettings['network']>) =>
    setForm({ ...form, network: { ...net, ...patch } });
  const toast = (kind: 'completed' | 'error', fileName: string, message = '') =>
    pushToast({ id: 0, kind, fileName, message });
  const fail = (err: unknown) => toast('error', base.actionFailed, String(err));

  /** Fold the text areas into the draft; null when one is malformed. */
  const draft = (): DesktopSettings | null => {
    const headers = parseHeaderLines(headerText);
    if (!Array.isArray(headers)) {
      setError(fill(t.headersBad, { n: headers.badLine }));
      return null;
    }
    const categories = parseCategoryLines(categoryText);
    if (!Array.isArray(categories)) {
      setError(fill(t.categoriesBad, { n: categories.badLine }));
      return null;
    }
    setError(null);
    return { ...form, network: { ...net, headers }, categories };
  };

  // Text areas save as soon as what is typed parses; until then the
  // error names the line and nothing is saved.
  const editHeaders = (text: string) => {
    setHeaderText(text);
    const headers = parseHeaderLines(text);
    if (!Array.isArray(headers)) return setError(fill(t.headersBad, { n: headers.badLine }));
    setError(null);
    setForm({ ...form, network: { ...net, headers } });
  };
  const editCategories = (text: string) => {
    setCategoryText(text);
    const categories = parseCategoryLines(text);
    if (!Array.isArray(categories))
      return setError(fill(t.categoriesBad, { n: categories.badLine }));
    setError(null);
    setForm({ ...form, categories });
  };

  const savePassword = async (value: string | null) => {
    try {
      const saved = await api.setProxyPassword(value);
      setPassword('');
      setForm({
        ...form,
        network: { ...net, proxyPasswordSaved: saved.network.proxyPasswordSaved },
      });
      toast('completed', value ? t.passwordSaved : t.passwordRemoved);
    } catch (err) {
      fail(err);
    }
  };

  const test = async () => {
    const next = draft();
    if (!next) return;
    setBusy(true);
    setReport(null);
    try {
      setReport(await api.diagnoseNetwork(testUrl, next.network, password || null));
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  };

  const exportSettings = async () => {
    const path = await saveDialog({
      defaultPath: 'dkm-settings.json',
      filters: [{ name: 'JSON', extensions: ['json'] }],
    });
    if (path) await api.exportSettings(path).then(() => toast('completed', t.exported, path), fail);
  };
  const importSettings = async () => {
    const path = await openDialog({
      multiple: false,
      filters: [{ name: 'JSON', extensions: ['json'] }],
    });
    if (typeof path === 'string')
      await api
        .importSettings(path)
        .then(() => toast('completed', t.imported, t.settingsNoSecrets), fail);
  };
  const exportHistory = async (csv: boolean) => {
    const ext = csv ? 'csv' : 'json';
    const path = await saveDialog({
      defaultPath: `dkm-history.${ext}`,
      filters: [{ name: ext.toUpperCase(), extensions: [ext] }],
    });
    if (path)
      await api
        .exportHistory(path, csv)
        .then((n) => toast('completed', `${t.exported} (${n})`, path), fail);
  };

  const ms = (v: number | null) => (v === null ? '—' : `${v} ms`);
  return (
    <div className="space-y-4">
      <Section title={t.networkSection} desc={t.networkDesc}>
        <Field label={t.proxyMode}>
          <select
            className={selectClass}
            value={net.proxyMode}
            onChange={(e) => setNet({ proxyMode: e.target.value as typeof net.proxyMode })}
          >
            <option value="system">{t.proxySystem}</option>
            <option value="direct">{t.proxyDirect}</option>
            <option value="manual">{t.proxyManual}</option>
          </select>
        </Field>
        {net.proxyMode === 'manual' && (
          <div className="grid grid-cols-2 gap-3">
            <div className="col-span-2">
              <Field label={t.proxyUrl} hint={t.proxyUrlHint}>
                <Input
                  value={net.proxyUrl}
                  onChange={(e) => setNet({ proxyUrl: e.target.value })}
                  spellCheck={false}
                />
              </Field>
            </div>
            <Field label={t.proxyUser}>
              <Input
                value={net.proxyUser}
                onChange={(e) => setNet({ proxyUser: e.target.value })}
                autoComplete="off"
              />
            </Field>
            <Field
              label={t.proxyPassword}
              hint={net.proxyPasswordSaved ? t.proxyPasswordSaved : t.proxyPasswordNone}
            >
              <Input
                type="password"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                autoComplete="new-password"
              />
            </Field>
            <div className="col-span-2 flex gap-2">
              <Button size="sm" disabled={!password} onClick={() => void savePassword(password)}>
                <KeyRound size={13} />
                {t.savePassword}
              </Button>
              {net.proxyPasswordSaved && (
                <Button size="sm" variant="ghost" onClick={() => void savePassword(null)}>
                  <Trash2 size={13} />
                  {t.forgetPassword}
                </Button>
              )}
            </div>
          </div>
        )}
        <Field label={t.userAgent} hint={t.userAgentHint}>
          <Input
            value={net.userAgent}
            onChange={(e) => setNet({ userAgent: e.target.value })}
            spellCheck={false}
          />
        </Field>
        <Field label={t.headers} hint={t.headersHint}>
          <textarea
            className={areaClass}
            rows={3}
            value={headerText}
            onChange={(e) => editHeaders(e.target.value)}
            spellCheck={false}
          />
        </Field>
        <div className="grid grid-cols-3 gap-3">
          <Field label={t.retryBase}>
            <Input
              type="number"
              min={50}
              max={60000}
              value={net.retryBaseMs}
              onChange={(e) => setNet({ retryBaseMs: Number(e.target.value) })}
            />
          </Field>
          <Field label={t.retryMax}>
            <Input
              type="number"
              min={50}
              max={300000}
              value={net.retryMaxMs}
              onChange={(e) => setNet({ retryMaxMs: Number(e.target.value) })}
            />
          </Field>
          <Field label={t.speedLimit}>
            <Input
              type="number"
              min={0}
              value={net.speedLimitKib}
              onChange={(e) => setNet({ speedLimitKib: Number(e.target.value) })}
            />
          </Field>
        </div>
        <div className="space-y-2 rounded-md border border-[var(--c-263244)] bg-[var(--c-0d1320)] p-3">
          <div className="text-[12px] font-medium text-[var(--c-cbd5e1)]">{t.diagnostics}</div>
          <div className="flex gap-2">
            <Input
              placeholder={t.testUrlHint}
              aria-label={t.testUrl}
              value={testUrl}
              onChange={(e) => setTestUrl(e.target.value)}
              spellCheck={false}
            />
            <Button size="sm" disabled={busy || !testUrl.trim()} onClick={() => void test()}>
              <Activity size={13} />
              {busy ? t.testing : t.testConnection}
            </Button>
          </div>
          {report && (
            <dl className="grid grid-cols-2 gap-x-4 gap-y-1 text-[12px]" aria-live="polite">
              <dt className="text-[var(--c-94a3b8)]">{t.status}</dt>
              <dd className={report.failure ? 'text-[var(--c-fca5a5)]' : 'text-[var(--c-86efac)]'}>
                {report.failure ? (t.failure[report.failure] ?? report.failure) : t.testOk}
                {report.detail ? ` — ${report.detail}` : ''}
              </dd>
              <dt className="text-[var(--c-94a3b8)]">{t.firstHop}</dt>
              <dd className="font-mono">
                {report.firstHop || '—'}{' '}
                {report.addresses.length ? `(${report.addresses.join(', ')})` : ''}
              </dd>
              <dt className="text-[var(--c-94a3b8)]">{t.dns}</dt>
              <dd className="font-mono">{ms(report.dnsMs)}</dd>
              <dt className="text-[var(--c-94a3b8)]">{t.tcp}</dt>
              <dd className="font-mono">{ms(report.connectMs)}</dd>
              <dt className="text-[var(--c-94a3b8)]">{t.response}</dt>
              <dd className="font-mono">
                {ms(report.responseMs)} {report.status !== null ? `· HTTP ${report.status}` : ''}{' '}
                {report.httpVersion ?? ''}
              </dd>
              <dt className="text-[var(--c-94a3b8)]">{t.ranges}</dt>
              <dd>{report.ranges === null ? '—' : report.ranges ? t.yes : t.no}</dd>
              <dt className="text-[var(--c-94a3b8)]">{t.size}</dt>
              <dd className="font-mono">{formatBytes(report.length)}</dd>
            </dl>
          )}
        </div>
      </Section>

      <Section title={t.downloadsSection}>
        <div className="grid grid-cols-2 gap-3">
          <Field label={t.autoRetries}>
            <Input
              type="number"
              min={0}
              max={10}
              value={form.autoRetryAttempts}
              onChange={(e) => setForm({ ...form, autoRetryAttempts: Number(e.target.value) })}
            />
          </Field>
          <Field label={t.autoRetryDelay}>
            <Input
              type="number"
              min={5}
              max={3600}
              value={form.autoRetryDelaySecs}
              onChange={(e) => setForm({ ...form, autoRetryDelaySecs: Number(e.target.value) })}
            />
          </Field>
        </div>
        <Field label={t.duplicate}>
          <select
            className={selectClass}
            value={form.duplicate}
            onChange={(e) =>
              setForm({ ...form, duplicate: e.target.value as DesktopSettings['duplicate'] })
            }
          >
            <option value="rename">{t.duplicateRename}</option>
            <option value="skip">{t.duplicateSkip}</option>
            <option value="overwrite">{t.duplicateOverwrite}</option>
          </select>
        </Field>
        <Toggle
          label={t.organize}
          checked={form.organizeByCategory}
          onChange={(v) => setForm({ ...form, organizeByCategory: v })}
        />
        <Field label={t.categories} hint={t.categoriesHint}>
          <textarea
            className={areaClass}
            rows={6}
            value={categoryText}
            onChange={(e) => editCategories(e.target.value)}
            spellCheck={false}
          />
        </Field>
        <div className="space-y-2">
          <Toggle
            label={t.scheduleEnabled}
            checked={form.schedule.enabled}
            onChange={(v) => setForm({ ...form, schedule: { ...form.schedule, enabled: v } })}
          />
          {form.schedule.enabled && (
            <div className="flex flex-wrap items-end gap-3">
              <Field label={t.scheduleStart}>
                <Input
                  type="time"
                  value={form.schedule.start}
                  onChange={(e) =>
                    setForm({ ...form, schedule: { ...form.schedule, start: e.target.value } })
                  }
                />
              </Field>
              <Field label={t.scheduleStop}>
                <Input
                  type="time"
                  value={form.schedule.stop}
                  onChange={(e) =>
                    setForm({ ...form, schedule: { ...form.schedule, stop: e.target.value } })
                  }
                />
              </Field>
              <div className="flex gap-1" role="group" aria-label={t.schedule}>
                {t.days.map((d, i) => (
                  <button
                    key={d}
                    type="button"
                    aria-pressed={form.schedule.days[i]}
                    onClick={() => {
                      const days = [...form.schedule.days];
                      days[i] = !days[i];
                      setForm({ ...form, schedule: { ...form.schedule, days } });
                    }}
                    className={`h-8 min-w-9 rounded-md border px-2 text-[12px] ${
                      form.schedule.days[i]
                        ? 'border-[var(--c-3b82f6)] bg-[var(--c-10213d)] text-[var(--c-93c5fd)]'
                        : 'border-[var(--c-263244)] text-[var(--c-94a3b8)]'
                    }`}
                  >
                    {d}
                  </button>
                ))}
              </div>
            </div>
          )}
        </div>
        <Toggle
          label={t.confirmBrowser}
          hint={t.confirmBrowserHint}
          checked={form.confirmBrowserDownloads}
          onChange={(v) => setForm({ ...form, confirmBrowserDownloads: v })}
        />
        <Toggle
          label={t.progressShow}
          hint={t.progressShowHint}
          checked={form.showProgressWindow}
          onChange={(v) => setForm({ ...form, showProgressWindow: v })}
        />
        <Toggle
          label={t.completeShow}
          hint={t.completeShowHint}
          checked={form.showCompleteDialog}
          onChange={(v) => setForm({ ...form, showCompleteDialog: v })}
        />
        <Toggle
          label={t.clipboard}
          hint={t.clipboardHint}
          checked={form.clipboardWatch}
          onChange={(v) => setForm({ ...form, clipboardWatch: v })}
        />
      </Section>

      <Section title={t.desktopSection}>
        <Toggle
          label={t.startup}
          checked={form.launchAtStartup}
          onChange={(v) => setForm({ ...form, launchAtStartup: v })}
        />
        <Toggle
          label={t.minimizeToTray}
          checked={form.minimizeToTray}
          onChange={(v) => setForm({ ...form, minimizeToTray: v })}
        />
        <Toggle
          label={t.notifyError}
          checked={form.notifyOnError}
          onChange={(v) => setForm({ ...form, notifyOnError: v })}
        />
        <div className="space-y-1.5">
          <span className="text-[12px] font-medium text-[var(--c-cbd5e1)]">{t.theme}</span>
          <div role="radiogroup" aria-label={t.theme} className="grid grid-cols-4 gap-2">
            {THEME_SWATCHES.map(([id, bg, accent]) => (
              <button
                key={id}
                type="button"
                role="radio"
                aria-checked={form.theme === id}
                onClick={() => setForm({ ...form, theme: id })}
                className={`flex items-center gap-2 rounded-md border px-2 py-1.5 text-left text-[12px] ${
                  form.theme === id
                    ? 'border-[var(--c-3b82f6)] text-[var(--c-e5e7eb)]'
                    : 'border-[var(--c-263244)] text-[var(--c-94a3b8)] hover:text-[var(--c-e5e7eb)]'
                }`}
              >
                <span
                  aria-hidden
                  className="h-4 w-4 shrink-0 rounded-full border border-[var(--c-334155)]"
                  style={{ background: `linear-gradient(135deg, ${bg} 50%, ${accent} 50%)` }}
                />
                {t[THEME_LABEL[id]]}
              </button>
            ))}
          </div>
        </div>
      </Section>

      {error && (
        <p
          role="alert"
          className="rounded-md border border-[var(--c-5b222c)] bg-[var(--c-2a1419)] px-3 py-2 text-[12px] text-[var(--c-fca5a5)]"
        >
          {error}
        </p>
      )}
      <AutosaveStatus state={state} error={saveError} />

      <Section title={t.dataSection} desc={`${t.settingsNoSecrets} ${t.historyRedacted}`}>
        <div className="flex flex-wrap gap-2">
          <Button size="sm" onClick={() => void exportSettings()}>
            <Upload size={13} />
            {t.exportSettings}
          </Button>
          <Button size="sm" onClick={() => void importSettings()}>
            <Download size={13} />
            {t.importSettings}
          </Button>
          <Button size="sm" onClick={() => void exportHistory(true)}>
            <Upload size={13} />
            {t.exportHistoryCsv}
          </Button>
          <Button size="sm" onClick={() => void exportHistory(false)}>
            <Upload size={13} />
            {t.exportHistoryJson}
          </Button>
          <Button size="sm" onClick={() => setImportOpen(true)}>
            <Download size={13} />
            {t.importList}
          </Button>
        </div>
      </Section>
      <Section title={UPDATE_MESSAGES[locale].section}>
        <UpdateSection />
      </Section>
      <ImportDialog open={importOpen} onClose={() => setImportOpen(false)} />
    </div>
  );
}
