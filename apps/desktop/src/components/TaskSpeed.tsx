import { useEffect, useState } from 'react';
import { Gauge } from 'lucide-react';
import { api } from '../lib/ipc';
import { m14 } from '../lib/i18n14';
import { useAppStore } from '../store/useAppStore';
import { Button, Input } from './ui/primitives';

/** Per-download speed limit, applied live to a running transfer. */
export function TaskSpeed({ id }: { id: number }) {
  const locale = useAppStore((s) => s.locale);
  const pushToast = useAppStore((s) => s.pushToast);
  const t = m14(locale);
  const [value, setValue] = useState('0');
  useEffect(() => {
    let live = true;
    void api.getTaskSpeed(id).then(
      (v) => live && setValue(String(v)),
      () => {},
    );
    return () => {
      live = false;
    };
  }, [id]);
  const apply = () => {
    const kib = Number(value || '0');
    void api
      .setTaskSpeed(id, Number.isInteger(kib) && kib >= 0 ? kib : 0)
      .then(() => pushToast({ id, kind: 'completed', fileName: t.applied, message: '' }))
      .catch((err) =>
        pushToast({ id, kind: 'error', fileName: t.taskSpeed, message: String(err) }),
      );
  };
  return (
    <div className="flex items-end gap-2 px-3.5 py-2">
      <label className="flex-1 text-[11.5px] text-[var(--c-94a3b8)]">
        {t.taskSpeed}
        <Input type="number" min={0} value={value} onChange={(e) => setValue(e.target.value)} />
      </label>
      <Button size="sm" onClick={apply}>
        <Gauge size={13} />
        {t.apply}
      </Button>
    </div>
  );
}
