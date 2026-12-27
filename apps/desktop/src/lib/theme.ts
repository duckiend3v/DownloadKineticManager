import type { Theme } from './ipcParsers.ts';

/** The theme actually shown: 'system' follows the OS preference. */
export function resolveTheme(theme: Theme, prefersDark: boolean): Exclude<Theme, 'system'> {
  if (theme === 'system') return prefersDark ? 'dark' : 'light';
  return theme;
}

/** Apply a theme to the document and follow OS changes while on 'system'. */
export function applyTheme(theme: Theme): () => void {
  const media = window.matchMedia('(prefers-color-scheme: dark)');
  const set = () => {
    document.documentElement.dataset.theme = resolveTheme(theme, media.matches);
  };
  set();
  media.addEventListener('change', set);
  return () => media.removeEventListener('change', set);
}
