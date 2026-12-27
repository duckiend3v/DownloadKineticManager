import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
// @ts-expect-error plain ESM script without types
import { assetName, manifest, sha256sums } from '../scripts/release-assets.mjs';

test('asset names drop spaces', () => {
  assert.equal(
    assetName('C:/b/DKM - Download Kinetic Manager_0.1.0_x64-setup.exe'),
    'DKM.Download.Kinetic.Manager_0.1.0_x64-setup.exe',
  );
});

test('latest.json accepts only signed https windows installers', () => {
  const ok = { signature: 's', url: 'https://github.com/o/r/releases/download/v1.0.0/a.exe' };
  const m = manifest({
    version: '1.0.0',
    notes: 'n',
    pubDate: 'd',
    platforms: { 'windows-x86_64-nsis': ok },
  });
  assert.deepEqual(m, {
    version: '1.0.0',
    notes: 'n',
    pub_date: 'd',
    platforms: { 'windows-x86_64-nsis': ok },
  });
  const bad =
    (platforms: object, version = '1.0.0') =>
    () =>
      manifest({ version, notes: '', pubDate: '', platforms });
  assert.throws(bad({ 'windows-x86_64-nsis': { ...ok, url: 'http://x/a.exe' } }));
  assert.throws(bad({ 'windows-x86_64-nsis': { ...ok, signature: '' } }));
  assert.throws(bad({ 'windows-x86_64': ok }));
  assert.throws(bad({}, 'v1.0'));
});

test('SHA256SUMS lists every asset in order', () => {
  const dir = mkdtempSync(join(tmpdir(), 'dkm-sums-'));
  try {
    writeFileSync(join(dir, 'b.txt'), 'b');
    writeFileSync(join(dir, 'a.txt'), 'a');
    writeFileSync(join(dir, 'SHA256SUMS'), 'old');
    const h = (s: string) => createHash('sha256').update(s).digest('hex');
    assert.equal(sha256sums(dir), `${h('a')}  a.txt\n${h('b')}  b.txt\n`);
  } finally {
    rmSync(dir, { recursive: true });
  }
});
