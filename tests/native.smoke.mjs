/* global process, Buffer, chrome, URL, console */
import { DatabaseSync } from 'node:sqlite';
import { chromium } from 'playwright-core';
import { execFileSync } from 'node:child_process';
import { createServer } from 'node:http';
import { createHash, randomUUID } from 'node:crypto';
import { gzipSync } from 'node:zlib';
import { mkdtemp, readFile, readdir, writeFile, cp, rm, mkdir } from 'node:fs/promises';

import { existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { once } from 'node:events';
import assert from 'node:assert/strict';
import { setTimeout as sleep } from 'node:timers/promises';

const dir = await mkdtemp(join(tmpdir(), 'dkm-live-'));
const bin = join(dir, 'bin'),
  ext = join(dir, 'ext'),
  downloads = join(dir, 'downloads');
const register = (...args) =>
  execFileSync('pwsh', ['-NoProfile', '-File', 'scripts/native-host.ps1', ...args], { env });
await mkdir(bin);
// DKM_TEST_BIN: a build with its own identifier, for machines where an
// installed DKM is running (single instance is per identifier).
for (const file of ['dkm.exe', 'dkm-native.exe'])
  await cp(resolve(process.env.DKM_TEST_BIN ?? 'target/debug', file), join(bin, file));
await cp('apps/browser-extension/dist', ext, { recursive: true });
const workerPath = join(ext, 'worker.js');
const source = await readFile(workerPath, 'utf8');
assert.ok(source.includes('app.dkm.desktop'));
await writeFile(workerPath, source.replaceAll('app.dkm.desktop', 'app.dkm.desktop.isolated'));
const mf = join(ext, 'manifest.json');
await writeFile(
  mf,
  JSON.stringify({
    ...JSON.parse(await readFile(mf, 'utf8')),
    host_permissions: ['http://127.0.0.1/*'],
  }),
);
const bytes = Buffer.alloc(524288, 37);
const hash = (b) => createHash('sha256').update(b).digest('hex');
let stripTag = false;
// Requests for the Drive-like file, to check what DKM sent (ADR-027).
const driveSeen = [];
const server = createServer(async (req, res) => {
  if (req.url === '/timeout.zip') return;
  // A Google Drive-like site: the page sets a session cookie, the link
  // redirects to a signed URL that serves the file only with that cookie
  // (an HTML page otherwise), with no ETag and no attachment header.
  if (req.url === '/drive') {
    res.setHeader('Set-Cookie', 'SID=signed-in; Path=/; HttpOnly');
    res.setHeader('Content-Type', 'text/html');
    res.end('<a id="drive" href="/uc?id=1&export=download">Drive file</a>');
    return;
  }
  if (req.url.startsWith('/uc?')) {
    res.writeHead(302, { Location: '/drive-file.bin?id=1&confirm=t&token=SECRET' }).end();
    return;
  }
  if (req.url.startsWith('/drive-file.bin?')) {
    driveSeen.push({ cookie: req.headers.cookie, referer: req.headers.referer });
    if (req.headers.cookie !== 'SID=signed-in') {
      res.writeHead(200, { 'Content-Type': 'text/html' }).end('<p>Sign in</p>');
      return;
    }
    res.writeHead(200, {
      'Content-Type': 'application/octet-stream',
      // The real name, as Drive sends it; the URL ends in drive-file.bin.
      'Content-Disposition': 'attachment; filename="Drive Report.bin"',
      'Content-Length': bytes.length,
    });
    if (req.method === 'HEAD') return res.end();
    res.write(bytes.subarray(0, 1024));
    await sleep(1400);
    res.end(bytes.subarray(1024));
    return;
  }
  if (req.url === '/') {
    res.setHeader('Content-Type', 'text/html');
    res.end(
      '<a href="/capture.zip">Download</a><form method="post" action="/post.zip"><button>POST</button></form>',
    );
    return;
  }
  // Like Overwolf's CDN: the installer is always sent gzip-coded, whatever
  // the request accepts; the browser saves it expanded and so must DKM.
  if (req.url === '/coded') {
    res.setHeader('Content-Type', 'text/html');
    res.end('<a id="coded" href="/OverwolfInstaller.exe">Download the App</a>');
    return;
  }
  if (req.url === '/OverwolfInstaller.exe') {
    const coded = gzipSync(bytes);
    res.writeHead(200, {
      'Content-Type': 'application/octet-stream',
      'Content-Encoding': 'gzip',
      'Content-Length': coded.length,
      ETag: '"coded"',
    });
    if (req.method === 'HEAD') return res.end();
    // Most of it at once, as a fast CDN. Under Playwright the browser names
    // the file itself, so the last bytes wait until DKM has taken it over;
    // the expanded-size mismatch is covered by tests/extension.test.mts.
    res.write(coded.subarray(0, coded.length - 8));
    await sleep(1400);
    return res.end(coded.subarray(coded.length - 8));
  }
  if (req.url === '/missing.zip') {
    res.writeHead(404).end();
    return;
  }
  res.writeHead(200, {
    'Content-Length': bytes.length,
    'Content-Type': req.url.endsWith('.mp4') ? 'video/mp4' : 'application/zip',
    // The name the browser would save, which DKM now uses too.
    'Content-Disposition': `attachment; filename="${new URL(req.url, 'http://x').pathname.slice(1)}"`,
    ...(stripTag && req.url === '/pinned.zip' && req.method === 'GET' ? {} : { ETag: '"stable"' }),
  });
  if (req.method !== 'HEAD') {
    res.write(bytes.subarray(0, 1024));
    await sleep(1400);
    res.end(bytes.subarray(1024));
  } else res.end();
});
server.listen(0, '127.0.0.1');
await once(server, 'listening');
const url = 'http://127.0.0.1:' + server.address().port;
const env = {
  ...process.env,
  DKM_DATA_DIR: join(dir, 'data'),
  DKM_DOWNLOAD_DIR: downloads,
  WEBVIEW2_USER_DATA_FOLDER: join(dir, 'webview'),
  // Lets the test press buttons in DKM's own window (the save dialog).
  WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS:
    '--remote-debugging-port=0 --remote-debugging-address=127.0.0.1',
};
// DKM's window, reached over the WebView's debugging port.
let app;
async function desktop() {
  if (app) return app;
  let port = 0;
  for (let i = 0; i < 150 && !port; i++) {
    const file = await readFile(
      join(env.WEBVIEW2_USER_DATA_FOLDER, 'EBWebView', 'DevToolsActivePort'),
      'utf8',
    ).catch(() => '');
    port = Number(file.split('\n')[0]);
    if (!port) await sleep(100);
  }
  assert.ok(port, 'DKM window debugging port');
  const b = await chromium.connectOverCDP('http://127.0.0.1:' + port, { timeout: 10000 });
  cdp = b.contexts()[0];
  const main = (p) => !p.url().includes('window=');
  app = cdp.pages().find(main) ?? (await cdp.waitForEvent('page', { predicate: main }));
  app.setDefaultTimeout(15000);
  return app;
}
let cdp;
// The asking window (ADR-030): its own small window, not the main one.
async function confirmWindow(name = 'confirm') {
  await desktop();
  const ask = (p) => p.url().includes('window=' + name);
  for (let i = 0; i < 150; i++) {
    const found = cdp.pages().find(ask);
    if (found) return found;
    await sleep(100);
  }
  throw Error('no download dialog window');
}
// Titles of DKM's visible top-level windows, as Windows sees them (a
// hidden WebView still reports itself visible to the page).
const visibleWindows = () =>
  execFileSync(
    'pwsh',
    [
      '-NoProfile',
      '-Command',
      `
Add-Type -Namespace Test -Name Win -MemberDefinition @'
public delegate bool Cb(System.IntPtr h, System.IntPtr l);
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool EnumWindows(Cb cb, System.IntPtr l);
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool IsWindowVisible(System.IntPtr h);
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(System.IntPtr h, out uint pid);
[System.Runtime.InteropServices.DllImport("user32.dll", CharSet = System.Runtime.InteropServices.CharSet.Unicode)] public static extern int GetWindowText(System.IntPtr h, System.Text.StringBuilder s, int n);
'@
$ids = @(Get-Process dkm | Where-Object { $_.Path -eq $env:DKM_TEST_EXE } | ForEach-Object Id)
$out = [System.Collections.Generic.List[string]]::new()
$cb = [Test.Win+Cb]{ param($h, $l)
  $p = 0; [void][Test.Win]::GetWindowThreadProcessId($h, [ref]$p)
  if ($ids -contains $p -and [Test.Win]::IsWindowVisible($h)) {
    $b = New-Object System.Text.StringBuilder 256; [void][Test.Win]::GetWindowText($h, $b, 256)
    if ($b.Length) { $out.Add($b.ToString()) }
  }
  $true }
[void][Test.Win]::EnumWindows($cb, [System.IntPtr]::Zero)
$out
`,
    ],
    { env: { ...env, DKM_TEST_EXE: join(bin, 'dkm.exe') } },
  )
    .toString()
    .split(/\r?\n/)
    .filter(Boolean);
const mainHidden = async () => {
  const shown = visibleWindows();
  console.log('visible DKM windows', shown);
  return !shown.includes('DKM - Download Kinetic Manager');
};
// Answers DKM's "Download file" dialog (ADR-030): checks the suggested
// name, optionally renames, and starts the download.
async function confirmSave(suggested, rename) {
  const w = await confirmWindow();
  w.setDefaultTimeout(15000);
  const dialog = w.getByRole('dialog', { name: 'Download file' });
  await dialog.waitFor();
  const name = dialog.locator('input').first();
  assert.equal(await name.inputValue(), suggested);
  if (rename) await name.fill(rename);
  await dialog.getByRole('button', { name: 'Start download' }).click();
  await dialog.waitFor({ state: 'detached' });
}
const exe = process.env.DKM_BROWSER;
const google = exe.includes('Google');
let ctx,
  registered = false;
const stop = () =>
  execFileSync(
    'pwsh',
    [
      '-NoProfile',
      '-Command',
      'Get-Process dkm -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $env:DKM_TEST_EXE } | Stop-Process -Force\nexit 0',
    ],
    { env: { ...env, DKM_TEST_EXE: join(bin, 'dkm.exe') } },
  );
async function verify(name) {
  for (let i = 0; ; i++) {
    try {
      assert.equal(hash(await readFile(join(downloads, name))), hash(bytes));
      break;
    } catch (e) {
      if (i >= 160 || !['ENOENT', 'EBUSY'].includes(e.code)) throw e;
      await sleep(100);
    }
  }
  console.log('SHA256 OK', name, hash(bytes));
}
try {
  ctx = await chromium.launchPersistentContext(join(dir, 'profile'), {
    env,
    executablePath: exe,
    headless: true,
    acceptDownloads: true,
    ignoreDefaultArgs: ['--disable-extensions'],
    args: google
      ? ['--enable-unsafe-extension-debugging', '--no-first-run']
      : ['--disable-extensions-except=' + ext, '--load-extension=' + ext, '--no-first-run'],
  });
  ctx.setDefaultTimeout(10000);
  if (google) {
    const c = await ctx.browser().newBrowserCDPSession();
    await c.send('Extensions.loadUnpacked', { path: ext });
    await c.detach();
  }
  const worker =
    ctx.serviceWorkers().find((w) => w.url().endsWith('/worker.js')) ??
    (await ctx.waitForEvent('serviceworker', { predicate: (w) => w.url().endsWith('/worker.js') }));
  const id = new URL(worker.url()).host;
  console.log(ctx.browser().version(), id);
  register('-ExtensionId', id, '-BinDir', bin);
  registered = true;
  const bad = execFileSync(
    join(bin, 'dkm-native.exe'),
    ['chrome-extension://' + 'a'.repeat(32) + '/'],
    { env, input: Buffer.from([2, 0, 0, 0, 123, 125]) },
  );
  assert.equal(bad.readUInt32LE(), bad.length - 4);
  assert.equal(JSON.parse(bad.subarray(4)).code, 'origin');
  const popup = await ctx.newPage();
  await popup.goto('chrome-extension://' + id + '/index.html');
  const send = (op, args = {}, id = randomUUID()) =>
    popup.evaluate(
      async (msg) => chrome.runtime.sendNativeMessage('app.dkm.desktop.isolated', msg),
      {
        v: 1,
        id,
        op,
        ...args,
      },
    );
  await popup.getByText('Desktop connected', { exact: true }).waitFor();
  await sleep(400);
  assert.equal((await send('handshake')).status, 'accepted');
  await popup.locator('#url').fill(url + '/manual.zip');
  await popup.locator('#manual button').click();
  await popup.locator('#send').click();
  await popup.getByText(/Accepted by DKM/).waitFor();
  // Nothing is written before the user answers the dialog.
  await sleep(1500);
  assert.equal(existsSync(join(downloads, 'manual.zip')), false);
  await desktop();
  const opened = [];
  const seen = (pg) => opened.push(pg);
  const urls = () => opened.map((pg) => pg.url());
  cdp.on('page', seen);
  await confirmSave('manual.zip');
  await verify('manual.zip');
  for (let i = 0; i < 50 && !urls().some((u) => u.includes('window=details')); i++)
    await sleep(100);
  cdp.off('page', seen);
  // Start opens the download's own progress window.
  assert.ok(
    urls().some((u) => u.includes('window=details')),
    'progress window after Start: ' + urls(),
  );
  console.log('PASS save dialog before a browser download starts');
  // Started by the browser, DKM stays in the tray: only the dialog showed.
  assert.ok(await mainHidden(), 'a browser launch keeps the main window hidden');
  const tray = execFileSync(
    'pwsh',
    [
      '-NoProfile',
      '-Command',
      `
$exe = $env:DKM_TEST_EXE
# Opening DKM again shows the window kept in the tray.
$open = Start-Process -FilePath $exe -PassThru -WindowStyle Hidden
if (!$open.WaitForExit(4000)) { throw 'Open from tray' }
Start-Sleep -Milliseconds 600
$first = Get-Process dkm | Where-Object { $_.Path -eq $exe }
Add-Type -Name Visibility -Namespace Test -MemberDefinition '[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool IsWindowVisible(System.IntPtr hwnd);'
$handle = $first.MainWindowHandle
if (!$first.CloseMainWindow()) { throw 'Window not found' }
Start-Sleep -Milliseconds 550
$first.Refresh()
if ($first.HasExited -or [Test.Visibility]::IsWindowVisible($handle)) { throw "Tray failed $($first.HasExited) $($first.MainWindowHandle) $($first.MainWindowTitle)" }
$second = Start-Process -FilePath $exe -PassThru -WindowStyle Hidden
if (!$second.WaitForExit(4000) -or $second.ExitCode -ne 0) { throw 'Second instance' }
'PASS tray and single instance'
`,
    ],
    { env: { ...env, DKM_TEST_EXE: join(bin, 'dkm.exe') } },
  );
  console.log(tray.toString());
  // Automatic capture is on by default (ADR-027).
  await popup.locator('summary').click();
  assert.equal(await popup.locator('#auto').isChecked(), true);
  const page = await ctx.newPage();
  await page.goto(url);
  async function download(selector) {
    const [d] = await Promise.all([
      page.waitForEvent('download'),
      page.locator(selector).click({ noWaitAfter: true }),
    ]);
    return d;
  }
  // Back to the tray (the second launch above showed the window).
  execFileSync(
    'pwsh',
    [
      '-NoProfile',
      '-Command',
      'Get-Process dkm | Where-Object { $_.Path -eq $env:DKM_TEST_EXE } | ForEach-Object { [void]$_.CloseMainWindow() }; Start-Sleep -Milliseconds 500',
    ],
    { env: { ...env, DKM_TEST_EXE: join(bin, 'dkm.exe') } },
  );
  assert.ok(await mainHidden(), 'closed to the tray');
  const d = await download('a');
  console.log('capture', await d.failure());
  assert.ok(await d.failure());
  await confirmSave('capture.zip');
  await verify('capture.zip');
  // The main window was closed to the tray: answering the dialog must not
  // bring it back (only the small window shows).
  assert.ok(await mainHidden(), 'the main window stays hidden');
  // Clicking the same link again is a new download, captured again.
  await rm(join(downloads, 'capture.zip'));
  const again = await download('a');
  assert.ok(await again.failure(), 'the repeated click was handed over too');
  await confirmSave('capture.zip');
  // DKM's list still holds the first capture.zip, so the new one is numbered.
  await verify('capture (1).zip');
  console.log('PASS dialog window only, repeated click captured');
  // Every finished download shows "Download complete" (newest first), in
  // its own window too; Close goes through them, then the window hides.
  const done = await confirmWindow('complete');
  done.setDefaultTimeout(15000);
  const box = done.getByRole('dialog', { name: 'Download complete' });
  await box.getByText('capture (1).zip', { exact: true }).waitFor();
  assert.ok(await mainHidden(), 'the complete window leaves DKM in the tray');
  if (process.env.DKM_SHOT) await done.screenshot({ path: process.env.DKM_SHOT });
  // Each Close shows the next one; the list re-renders between clicks.
  for (let i = 0; i < 12 && (await box.count()); i++) {
    await box
      .getByRole('button', { name: 'Close', exact: true })
      .last()
      .click({ timeout: 3000 })
      .catch(() => {});
    await sleep(300);
  }
  await box.waitFor({ state: 'detached' });
  console.log('PASS download complete window');
  // Optional: the main window with the downloads above, for the README.
  if (process.env.DKM_SHOT_MAIN) {
    const w = await desktop();
    await w.evaluate(() =>
      globalThis.__TAURI_INTERNALS__.invoke('plugin:window|show', { label: 'main' }),
    );
    await sleep(1500);
    await w.screenshot({ path: process.env.DKM_SHOT_MAIN });
    await w.evaluate(() =>
      globalThis.__TAURI_INTERNALS__.invoke('plugin:window|hide', { label: 'main' }),
    );
  }
  // A gzip-coded installer is captured and saved expanded (ADR-031).
  await page.goto(url + '/coded');
  const coded = await download('#coded');
  assert.ok(await coded.failure(), 'the coded download was handed over');
  await confirmSave('OverwolfInstaller.exe');
  await verify('OverwolfInstaller.exe');
  console.log('PASS gzip-coded download captured and saved decoded');
  // Drive-like: redirect, signed query, cookie-only file, no ETag.
  await page.goto(url + '/drive');
  const drive = await download('#drive');
  console.log('drive capture', await drive.failure());
  assert.ok(await drive.failure(), 'the browser download was handed over');
  // The server's name is suggested; the user's choice wins.
  await confirmSave('Drive Report.bin', 'Renamed Report.bin');
  await verify('Renamed Report.bin');
  const fromDkm = driveSeen.filter((r) => r.cookie === 'SID=signed-in');
  assert.ok(fromDkm.length >= 2, 'browser plus DKM requests carried the cookie');
  assert.ok(
    driveSeen.every((r) => !r.referer || !r.referer.includes('?')),
    'no referrer carries a query',
  );
  // The cookie lives only in Credential Manager: no file of the profile
  // (SQLite stores, WAL, settings) contains it.
  for (const file of await readdir(env.DKM_DATA_DIR, { recursive: true })) {
    const path = join(env.DKM_DATA_DIR, file);
    const data = await readFile(path).catch(() => Buffer.alloc(0));
    assert.equal(data.includes('signed-in'), false, file);
  }
  console.log('PASS Drive-like signed, redirected, cookie-only download captured');
  // Alt+click leaves the download to the browser.
  await rm(join(downloads, 'Renamed Report.bin'));
  const [kept] = await Promise.all([
    page.waitForEvent('download'),
    page.locator('#drive').click({ modifiers: ['Alt'], noWaitAfter: true }),
  ]);
  assert.equal(await kept.failure(), null);
  assert.equal(hash(await readFile(await kept.path())), hash(bytes));
  await sleep(1500);
  assert.equal(existsSync(join(downloads, 'Drive Report.bin')), false);
  console.log('PASS Alt+click keeps the download in the browser');
  // The remaining cases check the handoff itself: turn the dialog off in
  // Settings (saved at once, ADR-030 keeps it a user choice).
  const w = await desktop();
  await w.getByRole('button', { name: 'Settings' }).first().click();
  await w.getByRole('switch', { name: 'Ask for the name and folder of browser downloads' }).click();
  await w.getByText('Settings saved.').first().waitFor();
  await page.goto(url);
  const post = await download('button');
  assert.equal(await post.failure(), null);
  assert.equal(hash(await readFile(await post.path())), hash(bytes));
  const transaction = randomUUID();
  const args = { url: url + '/once.zip' };
  const [first, duplicate] = await Promise.all([
    send('addDownload', args, transaction),
    send('addDownload', args, transaction),
  ]);
  assert.deepEqual(duplicate, first);
  assert.equal(first.status, 'accepted');
  assert.deepEqual(await send('addDownload', args, transaction), first);
  await verify('once.zip');
  assert.equal(
    (await send('addDownload', { url: url + '/other.zip' }, transaction)).code,
    'conflict',
  );
  assert.equal((await send('prepare', { url: url + '/timeout.zip' })).code, 'timeout');
  assert.equal((await send('ping')).status, 'online');
  const pin = randomUUID();
  const pinned = { url: url + '/pinned.zip', expectedBytes: bytes.length, etag: '"stable"' };
  const ready = await send('prepare', pinned, pin);
  assert.equal(ready.status, 'ready');
  stripTag = true;
  assert.equal((await send('prepare', pinned, pin)).code, 'changed');
  assert.equal((await send('commit', { reservation: ready.reservation }, pin)).status, 'accepted');
  for (let i = 0; i < 50; i++) {
    if ((await send('getDownloadStatus', {}, pin)).download.state === 'Failed') break;
    await sleep(100);
  }
  assert.equal((await send('getDownloadStatus', {}, pin)).download.state, 'Failed');
  assert.equal(existsSync(join(downloads, 'pinned.zip')), false);
  const released = randomUUID();
  const token = await send('prepare', { url: url + '/discard.zip' }, released);
  assert.equal(
    (await send('release', { reservation: token.reservation }, released)).status,
    'accepted',
  );
  assert.equal(
    (await send('commit', { reservation: token.reservation }, released)).code,
    'missing',
  );
  const mixed = await send('addBatchDownloads', {
    urls: [url + '/mixed.zip', url + '/missing.zip'],
  });
  assert.equal(mixed.status, 'partial');
  assert.equal(mixed.results[1].error, 'representation');
  await verify('mixed.zip');
  console.log('PASS stale prepare, missing GET validator, release, partial batch');
  const pending = randomUUID();
  const prepared = await send('prepare', { url: url + '/retry.zip' }, pending);
  assert.equal(prepared.status, 'ready');
  assert.equal((await send('commit', { reservation: randomUUID() }, pending)).code, 'token');
  assert.equal((await send('getDownloadStatus', {}, pending)).download.state, 'Reserved');
  assert.equal(
    (
      await send('prepare', {
        url: url + '/changed.zip',
        expectedBytes: bytes.length,
        etag: '"changed"',
      })
    ).code,
    'changed',
  );
  assert.equal((await send('prepare', { url: url + '/login#fragment' })).code, 'url');
  assert.equal((await send('getDownloadStatus', {}, transaction)).download.state, 'Completed');
  assert.equal((await send('addDownload', { ...args, headers: {} })).code, 'schema');
  assert.equal((await send('captureMedia', { url: url + '/video.mp4' })).status, 'accepted');
  assert.equal(
    (await send('addBatchDownloads', { urls: [url + '/a.zip', url + '/b.zip'] })).results.length,
    2,
  );
  for (const name of ['video.mp4', 'a.zip', 'b.zip']) await verify(name);
  stop();
  await sleep(500);
  assert.deepEqual(await send('addDownload', args, transaction), first);
  const retry = () => send('commit', { reservation: prepared.reservation }, pending);
  assert.equal((await retry()).status, 'accepted');
  assert.equal((await retry()).status, 'accepted');
  await verify('retry.zip');
  const db = new DatabaseSync(join(env.DKM_DATA_DIR, 'dkm.sqlite'), { readOnly: true });
  try {
    // capture.zip was clicked twice on purpose: two downloads, no more.
    for (const [name, n] of [
      ['once.zip', 1],
      ['retry.zip', 1],
      ['capture.zip', 2],
    ]) {
      const record = db
        .prepare('SELECT count(*) AS n FROM tasks WHERE source=?')
        .get(url + '/' + name);
      assert.equal(record.n, n, name);
    }
    assert.equal(
      db.prepare('SELECT count(*) AS n FROM tasks WHERE source=?').get(url + '/discard.zip').n,
      0,
    );
  } finally {
    db.close();
  }
  console.log(
    'PASS cold launch, browser capture, POST fallback, manual, batch, media, durable replay',
  );
} finally {
  stop();
  if (registered) register('-Unregister');
  await ctx?.close();
  server.closeAllConnections();
  server.close();
  await rm(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
}
