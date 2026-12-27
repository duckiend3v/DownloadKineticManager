import { getMessages } from '../lib/i18n';
import type { AutosaveState } from '../lib/autosave';
import { useAppStore } from '../store/useAppStore';

/** Quiet save state under a settings section: saving, saved or the error. */
export function AutosaveStatus({ state, error }: { state: AutosaveState; error: string | null }) {
  const t = getMessages(useAppStore((s) => s.locale));
  if (state === 'error' && error)
    return (
      <p
        role="alert"
        className="rounded-md border border-[var(--c-5b222c)] bg-[var(--c-2a1419)] px-3 py-2 text-[12px] text-[var(--c-fca5a5)]"
      >
        {t.settingsNotSaved} {error}
      </p>
    );
  if (state === 'idle') return null;
  return (
    <p role="status" className="text-right text-[11.5px] text-[var(--c-94a3b8)]">
      {state === 'saving' ? t.saving : t.settingsSaved}
    </p>
  );
}
