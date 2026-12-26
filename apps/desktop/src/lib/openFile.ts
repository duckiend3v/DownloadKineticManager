import { ask } from '@tauri-apps/plugin-dialog';
import { api } from './ipc.ts';
import { fill, m14 } from './i18n14.ts';
import type { Locale } from './i18n.ts';

/**
 * Open a completed download. The backend refuses programs and scripts until
 * the user confirms here; nothing is ever opened automatically.
 */
export async function openDownloadFile(
  id: number,
  fileName: string,
  locale: Locale,
): Promise<void> {
  try {
    await api.openDownload(id, false);
  } catch (err) {
    if (String(err) !== 'confirm-executable') throw err;
    const t = m14(locale);
    const yes = await ask(fill(t.confirmExecutable, { name: fileName }), {
      title: t.confirmExecutableTitle,
      kind: 'warning',
    });
    if (yes) await api.openDownload(id, true);
  }
}
