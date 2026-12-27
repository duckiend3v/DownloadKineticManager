import test from 'node:test';
import assert from 'node:assert/strict';
import { changedKeys } from '../apps/desktop/src/lib/autosave.ts';
import type { DesktopSettings } from '../apps/desktop/src/lib/ipc.ts';

const base = {
  language: 'en',
  progressHz: 6,
  network: { headers: [{ name: 'A', value: '1' }], proxyMode: 'system' },
  categories: [{ name: 'Video', extensions: ['mp4'] }],
} as unknown as DesktopSettings;

test('only edited keys form the patch', () => {
  assert.deepEqual(changedKeys(base, base), {});
  const edited = { ...base, progressHz: 8 };
  assert.deepEqual(changedKeys(edited, base), { progressHz: 8 });
});

test('nested values are compared by content, not identity', () => {
  const copy = structuredClone(base);
  assert.deepEqual(changedKeys(copy, base), {});
  const headers = { ...copy, network: { ...copy.network, headers: [] } };
  assert.deepEqual(Object.keys(changedKeys(headers, base)), ['network']);
});

test("two drafts merge without overwriting each other's edits", () => {
  // Main section changed the language, advanced section the categories;
  // each applies only its patch on top of the latest saved settings.
  const main = { ...base, language: 'vi' } as DesktopSettings;
  const advanced = { ...base, categories: [] } as DesktopSettings;
  const afterMain = { ...base, ...changedKeys(main, base) };
  const afterBoth = { ...afterMain, ...changedKeys(advanced, base) };
  assert.equal(afterBoth.language, 'vi');
  assert.deepEqual(afterBoth.categories, []);
});
