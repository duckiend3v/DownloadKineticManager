export type ShortcutAction =
  | 'commandPalette'
  | 'newDownload'
  | 'settings'
  | 'search'
  | 'importList'
  | 'pauseAll'
  | 'resumeAll'
  | 'openFile'
  | 'revealFile'
  | 'toggleSelected'
  | 'removeSelected'
  | 'toggleTheme';

export interface KeyLike {
  key: string;
  ctrlKey: boolean;
  metaKey: boolean;
  shiftKey: boolean;
  altKey: boolean;
  /** True when typing in an input, textarea or select. */
  editing: boolean;
}

/** Shortcuts listed in the command palette, in display order. */
export const SHORTCUTS: Array<{ action: ShortcutAction; keys: string }> = [
  { action: 'commandPalette', keys: 'Ctrl+K' },
  { action: 'newDownload', keys: 'Ctrl+N' },
  { action: 'importList', keys: 'Ctrl+I' },
  { action: 'search', keys: 'Ctrl+F' },
  { action: 'settings', keys: 'Ctrl+,' },
  { action: 'pauseAll', keys: 'Ctrl+Shift+P' },
  { action: 'resumeAll', keys: 'Ctrl+Shift+R' },
  { action: 'openFile', keys: 'Enter' },
  { action: 'revealFile', keys: 'Ctrl+E' },
  { action: 'toggleSelected', keys: 'Space' },
  { action: 'removeSelected', keys: 'Delete' },
  { action: 'toggleTheme', keys: 'Ctrl+Shift+L' },
];

/** Map a key press to an action. Plain keys never fire while editing text. */
export function shortcutFor(e: KeyLike): ShortcutAction | null {
  const mod = e.ctrlKey || e.metaKey;
  const k = e.key.toLowerCase();
  if (e.altKey) return null;
  if (mod && e.shiftKey) {
    if (k === 'p') return 'pauseAll';
    if (k === 'r') return 'resumeAll';
    if (k === 'l') return 'toggleTheme';
    return null;
  }
  if (mod) {
    if (k === 'k') return 'commandPalette';
    if (k === 'n') return 'newDownload';
    if (k === 'i') return 'importList';
    if (k === 'f') return 'search';
    if (k === ',') return 'settings';
    if (k === 'e') return 'revealFile';
    return null;
  }
  if (e.editing || e.shiftKey) return null;
  if (e.key === 'Enter') return 'openFile';
  if (e.key === ' ') return 'toggleSelected';
  if (e.key === 'Delete') return 'removeSelected';
  return null;
}
