import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { panelKeys, resolveLang, text } from '../apps/browser-extension/src/i18n.ts';
import { settings } from '../apps/browser-extension/src/policy.ts';
import { options } from '../apps/browser-extension/src/media.ts';

test('both languages define every string, and Vietnamese is really translated', () => {
  const en = text('en'),
    vi = text('vi');
  assert.deepEqual(Object.keys(vi).sort(), Object.keys(en).sort());
  for (const [k, v] of Object.entries(vi)) assert.ok(v.trim(), k);
  const same = Object.keys(en).filter((k) => en[k as keyof typeof en] === vi[k as keyof typeof vi]);
  // Only words that are the same in both languages may match.
  assert.deepEqual(same.sort(), ['video']);
  for (const k of panelKeys) assert.ok(en[k] && vi[k], k);
});

test('every data-i18n key in the popup exists', async () => {
  const html = await readFile(
    new URL('../apps/browser-extension/index.html', import.meta.url),
    'utf8',
  );
  const keys = [...html.matchAll(/data-i18n(?:-title)?="([a-zA-Z]+)"/g)].map((m) => m[1]!);
  assert.ok(keys.length >= 20);
  for (const k of keys) assert.ok(k in text('en'), k);
});

test('language follows the browser until the user picks one', () => {
  assert.equal(resolveLang(undefined, 'vi-VN'), 'vi');
  assert.equal(resolveLang(undefined, 'en-US'), 'en');
  assert.equal(resolveLang('en', 'vi'), 'en');
  assert.equal(resolveLang('fr', 'vi'), 'vi');
  const base = { enabled: true, auto: false, extensions: [], excluded: [], minimum: 0 };
  assert.equal(settings({ ...base, lang: 'vi' }).lang, 'vi');
  assert.equal('lang' in settings(base), false);
  assert.throws(() => settings({ ...base, lang: 'fr' }));
});

test('quality labels use the chosen language', () => {
  const vi = text('vi');
  const labels = options(
    {
      protocol: 'dash',
      choices: [
        { id: 'd0', kind: 'video' },
        { id: 'd1', kind: 'audio' },
      ],
    },
    vi,
  ).map((o) => o.label);
  assert.deepEqual(labels, ['Chỉ hình', 'Chỉ âm thanh']);
});
