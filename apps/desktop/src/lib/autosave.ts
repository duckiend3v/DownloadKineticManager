import { useEffect, useRef, useState } from 'react';
import type { DesktopSettings } from './ipc';

/** Top-level settings keys whose values differ between draft and base. */
export function changedKeys(
  draft: DesktopSettings,
  base: DesktopSettings,
): Partial<DesktopSettings> {
  const out: Record<string, unknown> = {};
  for (const key of Object.keys(draft) as (keyof DesktopSettings)[]) {
    if (JSON.stringify(draft[key]) !== JSON.stringify(base[key])) out[key] = draft[key];
  }
  return out as Partial<DesktopSettings>;
}

/** Wait after the last edit before saving, so typing saves once. */
export const AUTOSAVE_MS = 500;

export type AutosaveState = 'idle' | 'saving' | 'saved' | 'error';

/**
 * A settings draft that saves itself: every edit is written shortly after
 * the user stops changing it, and a pending edit is written at once when
 * the view closes. Only the keys this draft changed are sent; the caller
 * applies them on top of the latest saved settings, one save at a time,
 * so two drafts (the main and advanced sections) never overwrite each
 * other's edits.
 */
export function useSettingsDraft(
  settings: DesktopSettings,
  onSave: (patch: Partial<DesktopSettings>) => Promise<void>,
) {
  const [form, setForm] = useState(settings);
  const [state, setState] = useState<AutosaveState>('idle');
  const [error, setError] = useState<string | null>(null);
  const base = useRef(settings);
  const save = useRef(onSave);
  const pending = useRef<(() => void) | null>(null);
  save.current = onSave;

  // New saved settings: keep edits not saved yet on top of them.
  useEffect(() => {
    setForm((draft) => ({ ...settings, ...changedKeys(draft, base.current) }));
    base.current = settings;
  }, [settings]);

  useEffect(() => {
    const patch = changedKeys(form, base.current);
    if (!Object.keys(patch).length) return;
    const run = () => {
      pending.current = null;
      setState('saving');
      save
        .current(patch)
        .then(() => {
          setError(null);
          setState('saved');
        })
        .catch((err: unknown) => {
          setError(err instanceof Error ? err.message : String(err));
          setState('error');
        });
    };
    pending.current = run;
    const timer = setTimeout(run, AUTOSAVE_MS);
    return () => clearTimeout(timer);
  }, [form]);

  // Leaving the settings page must not drop the last edit.
  useEffect(() => () => pending.current?.(), []);

  return { form, setForm, state, error };
}
