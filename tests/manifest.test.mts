import assert from 'node:assert/strict';
import test from 'node:test';
import { readFile } from 'node:fs/promises';
test('MV3 uses a local worker and no permanent host access', async () => {
  const manifest = JSON.parse(
    await readFile(
      new URL('../apps/browser-extension/public/manifest.json', import.meta.url),
      'utf8',
    ),
  );
  assert.equal(manifest.manifest_version, 3);
  assert.equal(manifest.action.default_popup, 'index.html');
  for (const size of [16, 32, 48, 128]) {
    const icon = manifest.icons[size];
    assert.equal(icon, `dkm-${size}.png`);
    const png = await readFile(
      new URL(`../apps/browser-extension/public/${icon}`, import.meta.url),
    );
    assert.equal(png.readUInt32BE(16), size);
    assert.equal(png.readUInt32BE(20), size);
  }
  assert.deepEqual(manifest.background, { service_worker: 'worker.js', type: 'module' });
  assert.deepEqual(
    manifest.permissions.sort(),
    [
      'downloads',
      'activeTab',
      'scripting',
      'storage',
      'nativeMessaging',
      'contextMenus',
      'alarms',
      'webRequest',
    ].sort(),
  );
  assert.deepEqual(manifest.optional_host_permissions, ['https://*/*', 'http://*/*']);
  for (const key of ['host_permissions', 'content_scripts', 'externally_connectable'])
    assert.equal(key in manifest, false);
});
