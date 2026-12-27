import { useEffect, useState } from 'react';
import { getVersion } from '@tauri-apps/api/app';
import { Download, RefreshCw } from 'lucide-react';
import { api } from '../lib/ipc';
import { fill } from '../lib/i18n14';
import {
  UPDATE_MESSAGES,
  updatePercent,
  type UpdateInfo,
  type UpdateProgress,
} from '../lib/update';
import { useAppStore } from '../store/useAppStore';

/**
 * Version and one-click update in the sidebar footer. Checks once when the
 * window opens (quietly: a failed check only shows on a manual check);
 * Settings → Updates keeps the full details and release notes.
 */
export function SidebarUpdate() {
  const t = UPDATE_MESSAGES[useAppStore((s) => s.locale)];
  const [version, setVersion] = useState('');
  const [info, setInfo] = useState<UpdateInfo | null | undefined>(undefined);
  const [progress, setProgress] = useState<UpdateProgress | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const check = async (quiet: boolean) => {
    setBusy(true);
    setError(null);
    try {
      setInfo(await api.checkUpdate());
    } catch (e) {
      if (!quiet) setError(String(e));
    } finally {
      setBusy(false);
    }
  };
  useEffect(() => {
    void getVersion().then(setVersion, () => setVersion(''));
    void check(true);
    const off = api.onUpdateProgress(setProgress);
    return () => void off.then((f) => f());
  }, []);

  const install = async () => {
    setBusy(true);
    setError(null);
    try {
      // On success the installer replaces this process.
      await api.installUpdate();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const pct = progress ? updatePercent(progress) : null;
  const working =
    progress && progress.phase !== 'failed'
      ? progress.phase === 'downloading'
        ? fill(t.downloading, { p: pct === null ? '' : `${pct}%` })
        : progress.phase === 'verified'
          ? t.verified
          : progress.phase === 'pausing'
            ? t.pausing
            : t.installing
      : null;

  return (
    <div className="space-y-1.5">
      <div className="flex items-center justify-between">
        <span>{t.version}</span>
        <span className="flex items-center gap-1.5">
          <span className="font-mono text-[var(--c-e5e7eb)] tabular-nums">
            {version ? `v${version}` : '—'}
          </span>
          {!info && (
            <button
              type="button"
              title={info === null ? `${t.latest} · ${t.check}` : t.check}
              aria-label={t.check}
              disabled={busy}
              onClick={() => void check(false)}
              className="rounded p-0.5 text-[var(--c-94a3b8)] hover:bg-[var(--c-162032)] hover:text-[var(--c-e5e7eb)] disabled:opacity-50"
            >
              <RefreshCw size={12} className={busy ? 'animate-spin' : ''} />
            </button>
          )}
        </span>
      </div>
      {info === null && !busy && <p className="text-[10.5px] text-[var(--c-86efac)]">{t.latest}</p>}
      {info && (
        <button
          type="button"
          disabled={busy || !!working}
          onClick={() => void install()}
          className="flex w-full items-center justify-center gap-1.5 rounded-md bg-[var(--c-3b82f6)] px-2 py-1.5 text-[11.5px] font-medium text-white hover:bg-[var(--c-2563eb)] disabled:opacity-60"
        >
          <Download size={13} />
          {working ?? (error ? t.retry : fill(t.updateTo, { v: `v${info.version}` }))}
        </button>
      )}
      {error && (
        <p role="alert" className="text-[10.5px] break-words text-[var(--c-fca5a5)]">
          {fill(t.failed, { m: error })}
        </p>
      )}
    </div>
  );
}
