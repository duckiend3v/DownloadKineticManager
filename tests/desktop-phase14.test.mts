import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { SHORTCUTS, shortcutFor, type KeyLike } from '../apps/desktop/src/lib/shortcuts.ts';
import {
  formatCategoryLines,
  formatHeaderLines,
  isExecutableName,
  normalizeChecksum,
  parseCategoryLines,
  parseHeaderLines,
} from '../apps/desktop/src/lib/lists.ts';
import { resolveTheme } from '../apps/desktop/src/lib/theme.ts';
import { MESSAGES14, fill } from '../apps/desktop/src/lib/i18n14.ts';
import {
  parseDiagnosticReport,
  parseImportPreview,
  parseSettings,
} from '../apps/desktop/src/lib/ipcParsers.ts';

const key = (k: string, mods: Partial<KeyLike> = {}): KeyLike => ({
  key: k,
  ctrlKey: false,
  metaKey: false,
  shiftKey: false,
  altKey: false,
  editing: false,
  ...mods,
});

test('shortcuts map keys to actions and never fire plain keys while typing', () => {
  assert.equal(shortcutFor(key('k', { ctrlKey: true })), 'commandPalette');
  assert.equal(shortcutFor(key('N', { ctrlKey: true })), 'newDownload');
  assert.equal(shortcutFor(key('i', { ctrlKey: true })), 'importList');
  assert.equal(shortcutFor(key(',', { metaKey: true })), 'settings');
  assert.equal(shortcutFor(key('P', { ctrlKey: true, shiftKey: true })), 'pauseAll');
  assert.equal(shortcutFor(key('r', { ctrlKey: true, shiftKey: true })), 'resumeAll');
  assert.equal(shortcutFor(key('l', { ctrlKey: true, shiftKey: true })), 'toggleTheme');
  assert.equal(shortcutFor(key('e', { ctrlKey: true })), 'revealFile');
  assert.equal(shortcutFor(key('Enter')), 'openFile');
  assert.equal(shortcutFor(key(' ')), 'toggleSelected');
  assert.equal(shortcutFor(key('Delete')), 'removeSelected');
  for (const k of ['Enter', ' ', 'Delete']) {
    assert.equal(shortcutFor(key(k, { editing: true })), null, k);
  }
  assert.equal(shortcutFor(key('k', { ctrlKey: true, altKey: true })), null);
  assert.equal(shortcutFor(key('x', { ctrlKey: true })), null);
  assert.equal(shortcutFor(key('a')), null);
  // Every listed shortcut has a label in both languages.
  for (const s of SHORTCUTS) {
    assert.ok(MESSAGES14.en.action[s.action] && MESSAGES14.vi.action[s.action], s.action);
  }
});

test('header and category lists round-trip and report bad lines', () => {
  const headers = parseHeaderLines('X-A: 1\n\nAuthorization: Bearer a:b');
  assert.deepEqual(headers, [
    { name: 'X-A', value: '1' },
    { name: 'Authorization', value: 'Bearer a:b' },
  ]);
  assert.deepEqual(parseHeaderLines('X-A 1'), { badLine: 1 });
  assert.equal(formatHeaderLines(headers as never), 'X-A: 1\nAuthorization: Bearer a:b');
  const cats = parseCategoryLines('Video | Video | .MP4 mkv,webm\n\nBad line');
  assert.deepEqual(cats, { badLine: 3 });
  const ok = parseCategoryLines('Video | Video | .MP4 mkv,webm');
  assert.deepEqual(ok, [{ name: 'Video', folder: 'Video', extensions: ['mp4', 'mkv', 'webm'] }]);
  assert.equal(formatCategoryLines(ok as never), 'Video | Video | mp4 mkv webm');
});

test('checksums are normalized and validated like the backend', () => {
  assert.equal(normalizeChecksum(''), '');
  assert.equal(normalizeChecksum(' MD5: ' + 'A'.repeat(32)), 'md5:' + 'a'.repeat(32));
  assert.equal(normalizeChecksum('sha-256:' + 'b'.repeat(64)), 'sha256:' + 'b'.repeat(64));
  assert.equal(normalizeChecksum('c'.repeat(40)), 'c'.repeat(40));
  assert.equal(normalizeChecksum('c'.repeat(128)), 'c'.repeat(128));
  for (const bad of ['zz', 'md5:abc', 'crc32:00000000', 'c'.repeat(30), 'sha1:' + 'a'.repeat(32)]) {
    assert.equal(normalizeChecksum(bad), null, bad);
  }
});

test('executables are recognized before opening', () => {
  for (const n of ['setup.EXE', 'a.msi', 'run.bat', 'x.ps1', 'l.lnk', 'y.js']) {
    assert.equal(isExecutableName(n), true, n);
  }
  for (const n of ['movie.mp4', 'doc.pdf', 'exe', '.exe']) {
    assert.equal(isExecutableName(n), false, n);
  }
});

test('themes resolve against the OS preference', () => {
  assert.equal(resolveTheme('system', true), 'dark');
  assert.equal(resolveTheme('system', false), 'light');
  assert.equal(resolveTheme('light', true), 'light');
  assert.equal(resolveTheme('dark', false), 'dark');
  const css = readFileSync(new URL('../apps/desktop/src/style.css', import.meta.url), 'utf8');
  // Every palette variable used by components has a light value.
  const used = new Set<string>();
  for (const f of ['main.tsx', 'components/SettingsAdvanced.tsx', 'components/DownloadTable.tsx']) {
    const src = readFileSync(new URL(`../apps/desktop/src/${f}`, import.meta.url), 'utf8');
    for (const m of src.matchAll(/var\(--c-([0-9a-f]{6})\)/g)) used.add(m[1]!);
  }
  const light = css.slice(css.indexOf(":root[data-theme='light']"));
  for (const v of used) {
    assert.ok(css.includes(`--c-${v}: #${v};`), `dark ${v}`);
    if (!['3b82f6', '2563eb', '22c55e', 'ef4444', 'f59e0b'].includes(v)) {
      assert.ok(light.includes(`--c-${v}:`), `light ${v}`);
    }
  }
});

test('Phase 14 strings exist in English and Vietnamese', () => {
  const walk = (a: Record<string, unknown>, b: Record<string, unknown>, path: string) => {
    assert.deepEqual(Object.keys(a).sort(), Object.keys(b).sort(), path);
    for (const k of Object.keys(a)) {
      const x = a[k];
      const y = b[k];
      if (typeof x === 'object' && x && !Array.isArray(x)) {
        walk(x as Record<string, unknown>, y as Record<string, unknown>, `${path}.${k}`);
      } else if (Array.isArray(x)) {
        assert.equal((y as unknown[]).length, x.length, `${path}.${k}`);
      } else {
        assert.equal(typeof y, 'string', `${path}.${k}`);
        assert.ok((y as string).length > 0, `${path}.${k}`);
      }
    }
  };
  walk(MESSAGES14.en, MESSAGES14.vi, 'm14');
  assert.notEqual(MESSAGES14.en.openFile, MESSAGES14.vi.openFile);
  assert.equal(fill('Line {n} of {m}', { n: 3 }), 'Line 3 of {m}');
});

test('settings parser accepts Phase 13 payloads and fills Phase 14 defaults', () => {
  const old = {
    downloadDir: 'C:\\D',
    maxConcurrentDownloads: 3,
    defaultWorkers: 8,
    adaptiveConcurrency: true,
    dynamicSegmentation: false,
    blockKib: 256,
    memoryMib: 64,
    preallocate: false,
    progressHz: 6,
    closeToTray: true,
    notifyOnComplete: true,
    maxRetries: 2,
    language: 'vi',
  };
  const s = parseSettings(old);
  assert.equal(s.theme, 'system');
  assert.equal(s.network.proxyMode, 'system');
  assert.equal(s.duplicate, 'rename');
  assert.equal(s.clipboardWatch, false);
  assert.equal(s.launchAtStartup, false);
  assert.deepEqual(s.schedule.days, [true, true, true, true, true, true, true]);
  const full = parseSettings({
    ...old,
    theme: 'dark',
    duplicate: 'skip',
    network: {
      proxyMode: 'manual',
      proxyUrl: 'p:1',
      proxyPasswordSaved: true,
      headers: [{ name: 'X', value: 'y' }],
      speedLimitKib: 512,
    },
    categories: [{ name: 'V', folder: 'V', extensions: ['mp4', 3] }],
  });
  assert.equal(full.theme, 'dark');
  assert.equal(full.network.proxyPasswordSaved, true);
  assert.equal(full.network.speedLimitKib, 512);
  assert.deepEqual(full.categories[0]!.extensions, ['mp4']);
  assert.equal(parseSettings({ ...old, theme: 'neon' }).theme, 'system');
});

test('diagnostic and import payloads are parsed defensively', () => {
  const r = parseDiagnosticReport({
    firstHop: 'h:1',
    dnsMs: 3,
    status: 200,
    ranges: true,
    failure: null,
    addresses: ['1.1.1.1', 5],
  });
  assert.equal(r.status, 200);
  assert.deepEqual(r.addresses, ['1.1.1.1']);
  assert.equal(r.connectMs, null);
  assert.equal(parseDiagnosticReport(null).failure, null);
  const p = parseImportPreview({
    rows: [{ line: 2, url: 'https://h/x', fileName: '' }, 'bad'],
    issues: [{ line: 3, message: 'm' }],
  });
  assert.equal(p.rows.length, 1);
  assert.equal(p.rows[0]!.fileName, null);
  assert.deepEqual(p.issues, [{ line: 3, message: 'm' }]);
});
