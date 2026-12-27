import { chromium } from 'playwright-core';
import { execFileSync, spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { resolve, join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import assert from 'node:assert/strict';
import { duration } from '../apps/desktop/src/status.ts';
import { createBenchmarkServer } from '../benchmarks/bench-server.mjs';

const profile = await mkdtemp(join(tmpdir(), 'dkm-webview-'));
const dataDir = await mkdtemp(join(tmpdir(), 'dkm-data-'));
const downloadDir = await mkdtemp(join(tmpdir(), 'dkm-dl-'));
const bench = await createBenchmarkServer({}, { enableHttps: false });

const benchInfo = bench.configure({
  sizeBytes: 4_000_000,
  protocol: 'http1',
  filename: 'phase10-test.bin',
  perRequestBps: 1_500_000,
});
const secretUrl = `${benchInfo.url}?token=supersecretvalue`;
const missingUrl = `http://127.0.0.1:${bench.httpPort}/missing-file.bin`;

const app = spawn(resolve(process.env.CARGO_TARGET_DIR ?? 'target', 'debug', 'dkm.exe'), [], {
  env: {
    ...process.env,
    DKM_DATA_DIR: dataDir,
    DKM_DOWNLOAD_DIR: downloadDir,
    WEBVIEW2_USER_DATA_FOLDER: profile,
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS:
      '--remote-debugging-port=0 --remote-debugging-address=127.0.0.1',
  },
  stdio: ['ignore', 'pipe', 'inherit'],
});

let output = '';
app.stdout.on('data', (data) => {
  output += data.toString();
});
const events = () =>
  output
    .split('\n')
    .filter((line) => line.includes('engine status requested'))
    .map((line) => JSON.parse(line).fields);

try {
  let port = 0;
  for (let i = 0; i < 150 && !port; i++) {
    if (app.exitCode !== null) throw Error('App exited before WebView startup');
    const file = await readFile(join(profile, 'EBWebView', 'DevToolsActivePort'), 'utf8').catch(
      () => '',
    );
    port = Number(file.split('\n')[0]);
    await delay(100);
  }
  assert.ok(port, 'No test WebView debugging port');

  const browser = await chromium.connectOverCDP('http://127.0.0.1:' + port, { timeout: 10000 });
  try {
    const context = browser.contexts()[0]!;
    const page = context.pages()[0] ?? (await context.waitForEvent('page', { timeout: 10000 }));
    page.setDefaultTimeout(15000);
    await page.setViewportSize({ width: 1200, height: 760 });

    // 1. Verify DKM branding, dark-navy theme, and Overview screen
    await page.getByRole('heading', { name: 'Overview' }).waitFor();
    assert.equal(await page.title(), 'DKM - Download Kinetic Manager');
    const mark = page.locator('header img[src="/mark.svg"]');
    await mark.waitFor();
    await mark.evaluate((img: HTMLImageElement) => img.decode());
    assert.equal((await mark.boundingBox())?.width, 20);
    const bg = await page.evaluate(() => getComputedStyle(document.body).backgroundColor);
    assert.equal(bg, 'rgb(11, 15, 25)');

    // 2. Verify Settings + Engine Diagnostics (two real Rust responses)
    await page.getByRole('button', { name: 'Settings' }).click();
    await page.getByText('Engine connected', { exact: true }).waitFor();
    const values = page.locator('dl dd');
    assert.equal(await values.nth(1).innerText(), 'windows / x86_64');
    const firstUptime = await values.last().innerText();
    await delay(1200);
    await page.getByRole('button', { name: 'Check again' }).click();
    await page.waitForFunction(
      (previous) => document.querySelectorAll('dl dd')[2]?.textContent !== previous,
      firstUptime,
    );
    const log = events();
    assert.ok(log.length >= 2);
    const last = log.at(-1);
    assert.ok(last.uptime_ms > log[0].uptime_ms);
    assert.equal(await values.last().innerText(), duration(last.uptime_ms));
    assert.equal(await values.first().innerText(), 'v' + last.version);

    // Colour themes apply at once and are saved.
    await page.getByRole('radio', { name: 'Ocean' }).click();
    await page.waitForFunction(() => document.documentElement.dataset.theme === 'ocean');
    assert.equal(
      await page.evaluate(() => getComputedStyle(document.body).backgroundColor),
      'rgb(8, 20, 25)',
    );
    if (process.env.DKM_THEME_SCREENSHOT)
      await page.screenshot({ path: process.env.DKM_THEME_SCREENSHOT });
    await page.getByRole('radio', { name: 'Dark' }).click();
    await page.waitForFunction(() => document.documentElement.dataset.theme === 'dark');
    // The sidebar shows the version and its update control.
    await page.getByText('Version', { exact: true }).waitFor();
    // Settings save themselves: no Save button.
    assert.equal(await page.getByRole('button', { name: 'Save settings' }).count(), 0);
    await page.locator('#set-hz').fill('8');
    await page.getByText('Settings saved.').first().waitFor();
    // A toggle is saved even when the page is left at once (the user's
    // report: an option was lost because Save was never pressed).
    await page.getByRole('switch', { name: 'Sort new downloads into category folders' }).click();
    await page.getByRole('button', { name: 'New download' }).first().waitFor();
    await page.getByRole('button', { name: 'All downloads' }).first().click();
    await delay(1000);
    const toggled = JSON.parse(await readFile(join(dataDir, 'settings.json'), 'utf8'));
    assert.equal(toggled.organizeByCategory, true);

    // 3. Submit a real paced download with a secret query token
    await page.getByRole('button', { name: 'New download' }).first().click();
    await page.locator('#dl-url').fill(secretUrl);
    await page.locator('#dl-workers').fill('4');
    await page.getByRole('button', { name: 'Start download' }).click();

    await page.getByText('phase10-test.bin').first().waitFor();
    // Ensure secret token is redacted everywhere in DOM and stdout
    const bodyText = await page.locator('body').innerText();
    assert.equal(bodyText.includes('supersecretvalue'), false, 'secret leaked to DOM');
    assert.ok(bodyText.includes('token=***'), 'expected redacted query token in details');
    assert.equal(output.includes('supersecretvalue'), false, 'secret leaked to stdout');

    if (process.env.DKM_DETAILS_SCREENSHOT) {
      await delay(600);
      await page.screenshot({ path: process.env.DKM_DETAILS_SCREENSHOT });
    }

    // 4. Wait for completion and verify real SHA-256 on disk
    await page
      .locator('[aria-label="Details for phase10-test.bin"]')
      .getByText('Completed')
      .waitFor({ timeout: 25000 });
    const filePath = join(downloadDir, 'phase10-test.bin');
    const actualSha = createHash('sha256')
      .update(await readFile(filePath))
      .digest('hex');
    assert.equal(actualSha, benchInfo.sha256);

    // 5. Failed download flow (404 URL)
    await page.getByRole('button', { name: 'New download' }).first().click();
    await page.locator('#dl-url').fill(missingUrl);
    await page.getByRole('button', { name: 'Start download' }).click();
    await page.getByRole('button', { name: 'Failed' }).click();
    await page.getByText('missing-file.bin').first().waitFor({ timeout: 10000 });

    // 6. Command Palette (Ctrl+K) open and close (Escape)
    await page.keyboard.press('Control+k');
    const palette = page.getByRole('dialog', { name: 'Command palette' });
    await palette.waitFor();
    await page.keyboard.press('Escape');
    await palette.waitFor({ state: 'hidden' });

    // 7. Capture English Overview screenshot
    await page.getByRole('button', { name: 'Overview' }).click();
    await delay(200);
    if (process.env.DKM_SCREENSHOT) {
      await page.screenshot({ path: process.env.DKM_SCREENSHOT });
    }

    // 7b. List upgrades: file-type icon, sort menu, dropped link.
    await page.getByRole('button', { name: 'All downloads' }).first().click();
    assert.ok((await page.locator('svg[data-kind]').count()) > 0, 'file-type icons');
    const sort = page.getByRole('combobox', { name: 'Sort downloads' });
    await sort.selectOption('size:desc');
    assert.equal(await sort.inputValue(), 'size:desc');
    await sort.selectOption('id:desc');
    await page.evaluate(() => {
      const dt = new DataTransfer();
      dt.setData('text/uri-list', 'https://example.com/dropped.iso');
      for (const type of ['dragover', 'drop'])
        document.body.dispatchEvent(
          new DragEvent(type, { dataTransfer: dt, bubbles: true, cancelable: true }),
        );
    });
    const dropped = page.getByPlaceholder('https://example.com/file.iso');
    await dropped.waitFor();
    assert.equal(await dropped.inputValue(), 'https://example.com/dropped.iso');
    await page.keyboard.press('Escape');
    await dropped.waitFor({ state: 'detached' });
    await page.getByRole('button', { name: 'Overview' }).first().click();

    // 8. Switch language to Vietnamese and verify persistence & layout
    await page.getByRole('button', { name: 'Switch language to Vietnamese' }).click();
    await page.getByRole('heading', { name: 'Tổng quan' }).waitFor();
    await page.getByRole('button', { name: 'Tất cả tải xuống' }).waitFor();
    await page.getByRole('button', { name: 'Cài đặt' }).waitFor();
    assert.equal(await page.evaluate(() => document.documentElement.lang), 'vi');

    const savedSettings = JSON.parse(await readFile(join(dataDir, 'settings.json'), 'utf8'));
    assert.equal(savedSettings.language, 'vi');
    assert.equal(savedSettings.progressHz, 8);

    await delay(200);
    if (process.env.DKM_VI_SCREENSHOT) {
      await page.screenshot({ path: process.env.DKM_VI_SCREENSHOT });
    }

    // Switch back to English via Settings radio button
    await page.getByRole('button', { name: 'Cài đặt' }).click();
    await page.getByRole('heading', { name: 'Cài đặt' }).waitFor();
    await page.getByRole('radio', { name: 'English' }).click();
    await page.getByRole('heading', { name: 'Settings' }).waitFor();

    console.log(
      'PASS: WebView2 verified DKM branding, dark UI, EN/VI switch & persistence, engine IPC, secret redaction, live download SHA-256, failure flow, settings, and command palette',
    );
  } finally {
    await browser.close();
  }
} finally {
  app.kill();
  // The app registers the isolated native host for its data folder at
  // startup; remove it so later runs see no foreign registration.
  execFileSync('pwsh', ['-NoProfile', '-File', 'scripts/native-host.ps1', '-Unregister'], {
    env: { ...process.env, DKM_DATA_DIR: dataDir },
  });
  await bench.close();
  await rm(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
  await rm(dataDir, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
  await rm(downloadDir, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
}
