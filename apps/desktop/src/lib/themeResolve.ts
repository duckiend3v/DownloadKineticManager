import type { Theme } from './ipcParsers.ts';

/** The theme actually shown: 'system' follows the OS preference. */
export function resolveTheme(theme: Theme, prefersDark: boolean): Exclude<Theme, 'system'> {
  if (theme === 'system') return prefersDark ? 'dark' : 'light';
  return theme;
}
