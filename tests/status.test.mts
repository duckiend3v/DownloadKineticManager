import test from 'node:test';
import assert from 'node:assert/strict';
import { parseStatus, duration } from '../apps/desktop/src/status.ts';

const sample = { version: '0.1.0', platform: 'windows', architecture: 'x86_64', uptimeMs: 0 };
test('accepts startup and strips unknown fields', () =>
  assert.deepEqual(parseStatus({ ...sample, extra: true }), sample));
test('invalid responses never show a connected engine', () => {
  for (const bad of [
    null,
    {},
    'ready',
    { ...sample, version: '' },
    { ...sample, platform: 1 },
    { ...sample, architecture: null },
    ...[Infinity, NaN, 0.3, -1, '0'].map((uptimeMs) => ({ ...sample, uptimeMs })),
  ])
    assert.throws(() => parseStatus(bad));
});
test('duration never wraps after a day', () => assert.equal(duration(90061000), '25:01:01'));
