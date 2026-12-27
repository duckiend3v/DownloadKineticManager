import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import {
  parseUpdateInfo,
  parseUpdateProgress,
  updatePercent,
  UPDATE_MESSAGES,
} from '../apps/desktop/src/lib/update.ts';

const read = (p: string) => readFileSync(new URL(`../${p}`, import.meta.url), 'utf8');
interface TauriConf {
  version: string;
  bundle: {
    active: boolean;
    targets: string[];
    externalBin: string[];
    windows: {
      nsis: { installMode: string; displayLanguageSelector?: boolean };
      webviewInstallMode: { type: string };
      wix?: unknown;
    };
  };
  plugins: {
    updater: { endpoints: string[]; pubkey: string; dangerousInsecureTransportProtocol?: boolean };
  };
}
interface ExtManifest {
  version: string;
  key: string;
}
const conf = (): TauriConf =>
  JSON.parse(read('apps/desktop/src-tauri/tauri.conf.json')) as TauriConf;
const ext = (): ExtManifest =>
  JSON.parse(read('apps/browser-extension/public/manifest.json')) as ExtManifest;

test('one version across the desktop, the extension and the packages', () => {
  const c = conf();
  const cargo = /^version\s*=\s*"([^"]+)"/m.exec(read('Cargo.toml'))?.[1];
  assert.match(c.version, /^\d+\.\d+\.\d+$/);
  assert.equal(cargo, c.version);
  assert.equal(ext().version, c.version);
});

test('the extension key pins the ID the native host allows', () => {
  const key = ext().key;
  const der = Buffer.from(key, 'base64');
  const id = [...createHash('sha256').update(der).digest('hex').slice(0, 32)]
    .map((c) => String.fromCharCode(97 + parseInt(c, 16)))
    .join('');
  const pinned = /EXTENSION_ID: &str = "([a-p]{32})"/.exec(
    read('apps/desktop/src-tauri/src/install.rs'),
  )?.[1];
  assert.equal(id, pinned);
  assert.ok(!/PRIVATE/.test(key), 'only a public key belongs in the manifest');
});

test('installer and updater configuration', () => {
  const c = conf();
  const b = c.bundle;
  assert.equal(b.active, true);
  // NSIS only (ADR-029).
  assert.deepEqual(b.targets, ['nsis']);
  assert.equal(b.windows.wix, undefined);
  assert.equal(b.windows.nsis.installMode, 'currentUser');
  // A language dialog would stop the passive installer an update runs.
  assert.equal(b.windows.nsis.displayLanguageSelector, undefined);
  assert.equal(b.windows.webviewInstallMode.type, 'embedBootstrapper');
  assert.deepEqual(b.externalBin, ['binaries/dkm-native']);
  const u = c.plugins.updater;
  assert.ok(u.endpoints.length > 0);
  for (const e of u.endpoints) assert.ok(e.startsWith('https://'), e);
  const pub = Buffer.from(u.pubkey, 'base64').toString('utf8');
  assert.match(pub, /minisign public key/);
  assert.ok(!/secret key/i.test(pub));
  assert.equal(u.dangerousInsecureTransportProtocol, undefined);
});

test('update info parsing', () => {
  assert.equal(parseUpdateInfo(null), null);
  assert.deepEqual(
    parseUpdateInfo({ currentVersion: '0.1.0', version: '0.2.0', notes: 'n', date: null }),
    {
      currentVersion: '0.1.0',
      version: '0.2.0',
      notes: 'n',
      date: null,
    },
  );
  assert.throws(() => parseUpdateInfo({ version: '1' }));
  assert.throws(() => parseUpdateInfo('x'));
});

test('update progress parsing and percent', () => {
  const p = parseUpdateProgress({ phase: 'downloading', downloaded: 50, total: 200 });
  assert.deepEqual(p, { phase: 'downloading', downloaded: 50, total: 200 });
  assert.equal(updatePercent(p!), 25);
  const unknown = parseUpdateProgress({ phase: 'downloading', downloaded: 5, total: null })!;
  assert.equal(updatePercent(unknown), null);
  assert.equal(updatePercent({ phase: 'downloading', downloaded: 300, total: 200 }), 100);
  assert.deepEqual(parseUpdateProgress({ phase: 'failed', message: 'x' }), {
    phase: 'failed',
    message: 'x',
  });
  assert.equal(parseUpdateProgress({ phase: 'downloading', downloaded: -1 }), null);
  assert.equal(parseUpdateProgress({ phase: 'failed' }), null);
  assert.equal(parseUpdateProgress({ phase: 'other' }), null);
  assert.equal(parseUpdateProgress(null), null);
});

test('update messages exist in every locale', () => {
  const keys = Object.keys(UPDATE_MESSAGES.en).sort();
  assert.deepEqual(Object.keys(UPDATE_MESSAGES.vi).sort(), keys);
});
