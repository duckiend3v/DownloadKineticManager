import test from 'node:test';
import assert from 'node:assert/strict';
import {
  formatBytes,
  formatElapsed,
  formatEta,
  formatPercent,
  formatSpeed,
  isValidHttpUrl,
  parseOptionalSha256,
  redactUrlClient,
  suggestFilename,
} from '../apps/desktop/src/lib/format.ts';
import { computeVirtualRange } from '../apps/desktop/src/lib/virtual.ts';
import { filterAndSortDownloads, type FilterableItem } from '../apps/desktop/src/lib/filter.ts';
import { MESSAGES, formatStateLabel, isLocale } from '../apps/desktop/src/lib/i18n.ts';
import {
  parseDownloadNotification,
  parseDownloadSnapshot,
  parseProgressBatch,
  parseSettings,
  parseSpeedPoints,
} from '../apps/desktop/src/lib/ipcParsers.ts';

test('formatters handle zero, unknown, decimal units, and URL redaction', () => {
  assert.equal(formatBytes(0), '0 B');
  assert.equal(formatBytes(1500), '1.50 KB');
  assert.equal(formatBytes(2_500_000_000), '2.50 GB');
  assert.equal(formatBytes(null), '—');
  assert.equal(formatSpeed(0), '—');
  assert.equal(formatSpeed(10_000_000), '10.0 MB/s');
  assert.equal(formatEta(0), '0s');
  assert.equal(formatEta(65), '1m 05s');
  assert.equal(formatEta(3661), '1h 01m');
  assert.equal(formatEta(null), '—');
  assert.equal(formatElapsed(5000), '00:05');
  assert.equal(formatElapsed(3665000), '1:01:05');
  assert.equal(formatPercent(50, 200), 25);
  assert.equal(formatPercent(50, null), null);
  assert.equal(
    redactUrlClient('https://user:pass@example.test/archive.tar.gz?token=secret&sig=123#top'),
    'https://example.test/archive.tar.gz?token=***&sig=***',
  );
  assert.equal(redactUrlClient('not a url'), '[invalid URL]');
  assert.equal(suggestFilename('https://example.test/releases/v1.0.zip?sig=1'), 'v1.0.zip');
  assert.equal(suggestFilename('https://example.test/'), 'download.bin');
  assert.equal(isValidHttpUrl('https://example.test/a.bin'), true);
  assert.equal(isValidHttpUrl('ftp://example.test/a.bin'), false);
  assert.equal(isValidHttpUrl('https://user:pass@example.test/a.bin'), false);
  assert.equal(parseOptionalSha256(''), '');
  assert.equal(parseOptionalSha256('A'.repeat(64)), 'a'.repeat(64));
  assert.equal(parseOptionalSha256('invalid'), null);
});

test('computeVirtualRange bounds large lists accurately', () => {
  assert.deepEqual(
    computeVirtualRange({ itemCount: 0, itemHeight: 48, scrollTop: 0, viewportHeight: 400 }),
    { startIndex: 0, endIndex: 0, offsetTop: 0, totalHeight: 0 },
  );
  const large = computeVirtualRange({
    itemCount: 10_000,
    itemHeight: 48,
    scrollTop: 4800,
    viewportHeight: 480,
    overscan: 4,
  });
  assert.equal(large.totalHeight, 480_000);
  assert.equal(large.startIndex, 96);
  assert.equal(large.endIndex, 114);
  assert.equal(large.offsetTop, 96 * 48);
  assert.ok(large.endIndex - large.startIndex < 30);
});

test('filterAndSortDownloads filters sections, search queries, and sorts correctly', () => {
  const sample: FilterableItem[] = [
    {
      id: 1,
      fileName: 'ubuntu.iso',
      sourceRedacted: 'https://mirror.test/ubuntu.iso',
      state: 'Completed',
      written: 1000,
      total: 1000,
      currentBps: null,
      queuePosition: null,
    },
    {
      id: 2,
      fileName: 'archive.tar.gz',
      sourceRedacted: 'https://cdn.test/archive.tar.gz?token=***',
      state: 'Downloading',
      written: 400,
      total: 1000,
      currentBps: 5000,
      queuePosition: null,
    },
    {
      id: 3,
      fileName: 'broken.bin',
      sourceRedacted: 'https://cdn.test/broken.bin',
      state: 'Failed',
      written: 0,
      total: 500,
      currentBps: null,
      queuePosition: null,
    },
    {
      id: 4,
      fileName: 'queued.zip',
      sourceRedacted: 'https://cdn.test/queued.zip',
      state: 'Queued',
      written: 0,
      total: 2000,
      currentBps: null,
      queuePosition: 1,
    },
  ];
  assert.deepEqual(
    filterAndSortDownloads(sample, {
      nav: 'completed',
      query: '',
      statusFilter: 'all',
      sortBy: 'id',
      sortDir: 'desc',
    }).map((i) => i.id),
    [1],
  );
  assert.deepEqual(
    filterAndSortDownloads(sample, {
      nav: 'failed',
      query: '',
      statusFilter: 'all',
      sortBy: 'id',
      sortDir: 'desc',
    }).map((i) => i.id),
    [3],
  );
  assert.deepEqual(
    filterAndSortDownloads(sample, {
      nav: 'queue',
      query: '',
      statusFilter: 'all',
      sortBy: 'id',
      sortDir: 'desc',
    }).map((i) => i.id),
    [2, 4],
  );
  assert.deepEqual(
    filterAndSortDownloads(sample, {
      nav: 'all',
      query: 'archive',
      statusFilter: 'all',
      sortBy: 'name',
      sortDir: 'asc',
    }).map((i) => i.id),
    [2],
  );
  assert.deepEqual(
    filterAndSortDownloads(sample, {
      nav: 'all',
      query: '',
      statusFilter: 'all',
      sortBy: 'size',
      sortDir: 'desc',
    }).map((i) => i.id),
    [4, 1, 2, 3],
  );
});

test('i18n dictionaries cover identical keys and DKM branding', () => {
  assert.equal(isLocale('en'), true);
  assert.equal(isLocale('vi'), true);
  assert.equal(isLocale('fr'), false);

  const enKeys = Object.keys(MESSAGES.en).sort();
  const viKeys = Object.keys(MESSAGES.vi).sort();
  assert.deepEqual(viKeys, enKeys);
  for (const key of enKeys) {
    assert.ok(MESSAGES.en[key as keyof typeof MESSAGES.en].trim().length > 0, `empty en.${key}`);
    assert.ok(MESSAGES.vi[key as keyof typeof MESSAGES.vi].trim().length > 0, `empty vi.${key}`);
  }
  assert.equal(MESSAGES.en.appFull, 'DKM - Download Kinetic Manager');
  assert.equal(MESSAGES.vi.appFull, 'DKM - Download Kinetic Manager');
  assert.equal(formatStateLabel('Downloading', 'vi'), 'Đang tải');
  assert.equal(formatStateLabel('UrlRequired', 'en'), 'URL required');
  assert.equal(formatStateLabel('CustomState', 'vi'), 'CustomState');
});

test('ipcParsers validate snapshots, settings, batches, speed points, and notifications', () => {
  const validSettings = {
    downloadDir: 'D:\\Downloads',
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
  assert.equal(parseSettings(validSettings).language, 'vi');
  assert.equal(parseSettings(validSettings).ffmpegDir, null);
  assert.equal(
    parseSettings({ ...validSettings, ffmpegDir: 'C:\\ffmpeg\\bin' }).ffmpegDir,
    'C:\\ffmpeg\\bin',
  );
  assert.throws(() => parseSettings({ ...validSettings, ffmpegDir: 5 }));
  assert.throws(() => parseSettings({ ...validSettings, language: 'jp' }));
  assert.throws(() => parseSettings({ ...validSettings, progressHz: 20 }));
  assert.throws(() => parseSettings(null));

  const validSnap = {
    id: 1,
    fileName: 'test.bin',
    destination: 'D:\\Downloads\\test.bin',
    state: 'Downloading',
    written: 1024,
    total: 4096,
    segments: [
      { start: 0, end: 4096, written: 1024 },
      { start: -1, end: 10, written: 0 },
    ],
    speedHistory: [
      { tsMs: 100, bps: 2000 },
      { tsMs: 200, bps: Number.NaN },
    ],
  };
  const parsed = parseDownloadSnapshot(validSnap);
  assert.equal(parsed.segments.length, 1);
  assert.equal(parsed.speedHistory.length, 1);
  assert.throws(() => parseDownloadSnapshot({ ...validSnap, id: 0 }));
  assert.throws(() => parseDownloadSnapshot({ ...validSnap, written: -5 }));

  const batch = parseProgressBatch({
    tsMs: 500,
    aggregateBps: 1500,
    items: [validSnap],
  });
  assert.deepEqual(batch.aggregatePoint, { tsMs: 500, bps: 1500 });
  assert.equal(batch.items.length, 1);
  assert.throws(() => parseProgressBatch({ tsMs: 500, aggregateBps: -1, items: [] }));

  assert.deepEqual(
    parseSpeedPoints([{ tsMs: 1, bps: 100 }, { tsMs: 2, bps: -5 }, { tsMs: 'bad', bps: 5 }, null]),
    [{ tsMs: 1, bps: 100 }],
  );
  assert.deepEqual(parseSpeedPoints('not-array'), []);

  assert.deepEqual(
    parseDownloadNotification({ id: 1, fileName: 'a.bin', kind: 'completed', message: 'ok' }),
    { id: 1, fileName: 'a.bin', kind: 'completed', message: 'ok' },
  );
  assert.throws(() =>
    parseDownloadNotification({ id: 1, fileName: 'a.bin', kind: 'debug', message: 'no' }),
  );
  assert.throws(() =>
    parseDownloadNotification({ id: -1, fileName: 'a.bin', kind: 'error', message: 'no' }),
  );
});
