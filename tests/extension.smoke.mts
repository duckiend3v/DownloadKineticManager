import { chromium } from 'playwright-core';
import { createServer } from 'node:http';
import { mkdtemp, rm, writeFile, readFile, cp } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { resolve, join } from 'node:path';
import { once } from 'node:events';
import assert from 'node:assert/strict';
import { setTimeout as delay } from 'node:timers/promises';
const root = await mkdtemp(join(tmpdir(), 'dkm-extension-'));
const dist = resolve('apps/browser-extension/dist');
const server = createServer(async (req, res) => {
  if (req.url === '/') {
    res.setHeader('Content-Type', 'text/html');
    res.end(
      '<p id="select"><a href="/one.zip">One</a><a href="/one.zip#duplicate">Again</a><a href="/x.txt">Text</a></p><a href="/two.zip">Two</a><a href="blob:https://example.invalid/abc">Blob</a><form method="post" action="/post.zip"><button>Post</button></form>',
    );
    return;
  }
  if (req.url === '/favicon.ico') {
    res.writeHead(404).end();
    return;
  }
  res.writeHead(200, {
    'Content-Disposition': 'attachment; filename="item.zip"',
    'Content-Length': 65536,
    'Content-Type': 'application/zip',
    ETag: '"stable"',
  });
  res.write(Buffer.alloc(1024, 42));
  await delay(1500);
  res.end(Buffer.alloc(64512, 42));
});
server.listen(0, '127.0.0.1');
await once(server, 'listening');
const addr = server.address();
assert.ok(addr && typeof addr === 'object');
const url = 'http://127.0.0.1:' + addr.port;
async function exercise(dir: string, grant: boolean) {
  const executablePath = process.env.DKM_BROWSER;
  const devtools = !!executablePath && /[/\\]Google[/\\]Chrome[/\\]/i.test(executablePath);
  const context = await chromium.launchPersistentContext(join(root, grant ? 'grant' : 'plain'), {
    ...(executablePath ? { executablePath } : { channel: 'chromium' }),
    headless: true,
    acceptDownloads: true,
    ignoreDefaultArgs: ['--disable-extensions'],
    args: devtools
      ? ['--enable-unsafe-extension-debugging', '--no-first-run']
      : ['--disable-extensions-except=' + dir, '--load-extension=' + dir, '--no-first-run'],
  });
  try {
    context.setDefaultTimeout(8000);
    if (devtools) {
      const connection = await context.browser()!.newBrowserCDPSession();
      await connection.send('Extensions.loadUnpacked', { path: dir });
      await connection.detach();
    }
    const worker =
      context.serviceWorkers().find((w) => w.url().endsWith('/worker.js')) ??
      (await context.waitForEvent('serviceworker', {
        predicate: (w) => w.url().endsWith('/worker.js'),
      }));
    const extension = new URL(worker.url()).host;
    const popup = await context.newPage();
    popup.on('pageerror', (e) => console.error(e.message));
    await popup.goto('chrome-extension://' + extension + '/index.html');
    await popup.getByText('Desktop offline', { exact: true }).waitFor();
    assert.ok(await popup.locator('#enabled').isChecked());
    await popup.locator('#enabled').click();
    await popup.getByText('Disabled', { exact: true }).waitFor();
    await popup.locator('#enabled').click();
    await popup.getByText('Desktop offline', { exact: true }).waitFor();
    await popup.locator('summary').click();
    await popup.locator('#extensions').fill('zip');
    await popup.locator('#excluded').fill('example.org');
    await popup.locator('#filters button').click();
    await popup.getByText('Filters saved.').waitFor();
    const cdp = await context.newCDPSession(popup);
    await cdp.send('ServiceWorker.enable');
    await cdp.send('ServiceWorker.stopAllWorkers');
    await cdp.detach();
    await popup.reload();
    await popup.getByText('Desktop offline', { exact: true }).waitFor();
    assert.equal(await popup.locator('#extensions').inputValue(), 'zip');
    await popup.locator('#url').fill('https://cdn.example.org/private.zip');
    await popup.locator('#manual button').click();
    await popup.getByText(/No eligible direct links/).waitFor();
    await popup.locator('#url').fill(url + '/one.zip?secret=123');
    await popup.locator('#manual button').click();
    await popup.locator('#items label').waitFor();
    assert.ok(!(await popup.locator('body').innerText()).includes('secret'));
    assert.ok(await popup.locator('#send').isDisabled());
    assert.equal(await popup.locator('#url').inputValue(), '');
    if (!grant && process.env.DKM_POPUP)
      await popup.locator('body').screenshot({ path: process.env.DKM_POPUP });
    await popup.locator('#browser').click();
    await popup.getByText(/Started in the browser/).waitFor();
    await delay(1700);
    await popup.locator('#url').fill(url + '/one.zip?secret=123');
    await popup.locator('#manual button').click();
    await popup.locator('#browser').click();
    await popup.getByText(/Already submitted/).waitFor();
    console.log('PASS worker restart, manual browser fallback and duplicate suppression');
    const page = await context.newPage();
    await page.goto(url);
    const message = (op: string) =>
      popup.evaluate(async (op) => {
        const api = (
          globalThis as unknown as {
            chrome: { runtime: { sendMessage: (msg: object) => Promise<{ value: unknown }> } };
          }
        ).chrome;
        return (await api.runtime.sendMessage({ op })).value;
      }, op);
    if (grant) {
      await page.locator('#select').evaluate((p) => window.getSelection()!.selectAllChildren(p));
      assert.deepEqual(await message('selection'), [url + '/one.zip']);
      assert.deepEqual(await message('page'), [url + '/one.zip', url + '/two.zip']);
      console.log('PASS selected and all links, exclusions, deduplication');
    }
    async function download(selector: string, expectReview: boolean) {
      const [d] = await Promise.all([
        page.waitForEvent('download'),
        page.locator(selector).click({ noWaitAfter: true }),
      ]);
      await delay(280);
      const status = (await message('status')) as { result: string; active: unknown[] };
      console.log('download', selector, status.result, status.active.length);
      assert.equal(status.active.length, expectReview ? 1 : 0);
      assert.equal(status.result, expectReview && selector.startsWith('#') ? 'review' : 'browser');
      if (expectReview && selector.startsWith('#')) {
        await popup.locator('#refresh').click();
        await popup.locator('#active button').click();
        await popup.getByText(/Browser fallback/).waitFor();
      }
      assert.equal(await d.failure(), null);
      const path = await d.path();
      assert.ok(path);
      assert.deepEqual(await readFile(path), Buffer.alloc(65536, 42));
    }
    await download('#select a:first-child', grant);
    await download('button', false);
    if (grant) {
      await popup.bringToFront();
      await popup.locator('summary').click();
      await popup.locator('#auto').click();
      await popup.waitForFunction(
        () => (document.querySelector('#auto') as HTMLInputElement).checked,
      );
      await delay(300);
      await page.bringToFront();
      await download('body > a:first-of-type', true);
    }
    console.log(
      'PASS',
      context.browser()?.version(),
      grant ? 'isolated loopback grant' : 'unmodified dist',
      'offline status, settings, download integrity, POST fallback',
    );
  } finally {
    await context.close();
  }
}
try {
  // A disposable path gives this unpacked extension a fresh, unauthorized ID.
  const offline = join(root, 'offline');
  await cp(dist, offline, { recursive: true });
  await exercise(offline, false);
  const dir = join(root, 'local');
  await cp(dist, dir, { recursive: true });
  const manifest = JSON.parse(await readFile(join(dir, 'manifest.json'), 'utf8'));
  manifest.host_permissions = ['http://127.0.0.1/*'];
  await writeFile(join(dir, 'manifest.json'), JSON.stringify(manifest));
  await exercise(dir, true);
} finally {
  server.closeAllConnections();
  server.close();
  await rm(root, { force: true, recursive: true, maxRetries: 6, retryDelay: 200 });
}
