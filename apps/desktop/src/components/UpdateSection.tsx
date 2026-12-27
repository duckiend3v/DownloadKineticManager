import { useEffect, useState } from 'react';
import { getVersion } from '@tauri-apps/api/app';
import { RefreshCw, Download } from 'lucide-react';
import { api } from '../lib/ipc';
import { fill } from '../lib/i18n14';
import { formatBytes } from '../lib/format';
import {
  UPDATE_MESSAGES,
  updatePercent,
  type UpdateInfo,
  type UpdateProgress,
} from '../lib/update';
import { useAppStore } from '../store/useAppStore';
import { Button } from './ui/primitives';

export function UpdateSection() {
  const t = UPDATE_MESSAGES[useAppStore((s) => s.locale)];
  const [version, setVersion] = useState('');
  const [info, setInfo] = useState<UpdateInfo | null | undefined>(undefined);
  const [progress, setProgress] = useState<UpdateProgress | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    void getVersion().then(setVersion, () => setVersion(''));
    const off = api.onUpdateProgress(setProgress);
    return () => void off.then((f) => f());
  }, []);

  const check = async () => {
    setBusy(true);
    setError(null);
    setProgress(null);
    try {
      setInfo(await api.checkUpdate());
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };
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

  const status = (() => {
    if (!progress) return null;
    switch (progress.phase) {
      case 'downloading': {
        const pct = updatePercent(progress);
        return fill(t.downloading, {
          p: pct === null ? formatBytes(progress.downloaded) : `${pct}%`,
        });
      }
      case 'verified':
        return t.verified;
      case 'pausing':
        return t.pausing;
      case 'installing':
        return t.installing;
      case 'failed':
        return null;
    }
  })();

  return (
    <div className="space-y-2 text-[12px] text-[var(--c-cbd5e1)]">
      <p className="text-[11.5px] text-[var(--c-94a3b8)]">{t.desc}</p>
      {version && <p>{fill(t.current, { v: version })}</p>}
      <div className="flex flex-wrap items-center gap-2">
        <Button size="sm" disabled={busy} onClick={() => void check()}>
          <RefreshCw size={13} />
          {busy && !info ? t.checking : t.check}
        </Button>
        {info && (
          <Button size="sm" disabled={busy} onClick={() => void install()}>
            <Download size={13} />
            {error ? t.retry : t.install}
          </Button>
        )}
      </div>
      {info === null && <p>{t.upToDate}</p>}
      {info && <p>{fill(t.available, { v: info.version })}</p>}
      {info?.notes && (
        <p className="whitespace-pre-wrap text-[11.5px] text-[var(--c-94a3b8)]">{info.notes}</p>
      )}
      {status && <p role="status">{status}</p>}
      {error && (
        <p role="alert" className="text-[var(--c-fca5a5)]">
          {fill(t.failed, { m: error })}
        </p>
      )}
    </div>
  );
}
