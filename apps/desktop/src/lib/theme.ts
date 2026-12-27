import { getCurrentWindow } from '@tauri-apps/api/window';
import type { Theme } from './ipcParsers.ts';
import { resolveTheme } from './themeResolve.ts';

export { resolveTheme };

/** Last theme shown, so the next start paints it before settings load. */
const KEY = 'dkm.theme';

function show(resolved: string) {
  document.documentElement.dataset.theme = resolved;
  try {
    localStorage.setItem(KEY, resolved);
  } catch {
    // Storage may be unavailable; the theme still applies.
  }
}

/** Paint the last shown theme at once, before React renders anything. */
export function bootTheme() {
  try {
    const last = localStorage.getItem(KEY);
    if (last) document.documentElement.dataset.theme = last;
  } catch {
    // No stored theme: the stylesheet default (dark) shows.
  }
}

/**
 * Apply a theme and, on 'system', follow the OS. The window's own theme
 * from Windows is used when available: WebView2 can report the wrong
 * colour scheme for a moment at startup, which showed a light flash.
 */
export function applyTheme(theme: Theme): () => void {
  if (theme !== 'system') {
    show(theme);
    return () => {};
  }
  const media = window.matchMedia('(prefers-color-scheme: dark)');
  const fromMedia = () => show(resolveTheme('system', media.matches));
  let stop = false;
  let unlisten: (() => void) | undefined;
  let native = false;
  try {
    const win = getCurrentWindow();
    void win
      .theme()
      .then((t) => {
        if (stop || !t) return;
        native = true;
        show(t);
        return win.onThemeChanged(({ payload }) => show(payload));
      })
      .then((off) => {
        if (stop) off?.();
        else unlisten = off;
      })
      .catch(() => {});
  } catch {
    // Not inside Tauri (tests): the media query decides.
  }
  const onMedia = () => {
    if (!native) fromMedia();
  };
  // Until Windows answers, keep the last shown theme rather than guess.
  if (!document.documentElement.dataset.theme) fromMedia();
  media.addEventListener('change', onMedia);
  return () => {
    stop = true;
    unlisten?.();
    media.removeEventListener('change', onMedia);
  };
}
