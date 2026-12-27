import test from 'node:test';
import assert from 'node:assert/strict';
import { fileKind } from '../apps/desktop/src/lib/fileKind.ts';
import { linksFromText, listFile, MAX_DROPPED_FILE } from '../apps/desktop/src/lib/drop.ts';
import { filterAndSortDownloads, type FilterableItem } from '../apps/desktop/src/lib/filter.ts';

test('file kinds come from the extension, case-insensitively', () => {
  assert.equal(fileKind('www.facebook.com.mp4'), 'video');
  assert.equal(fileKind('Song.FLAC'), 'audio');
  assert.equal(fileKind('DKM_0.3.1_browser-extension.zip'), 'archive');
  assert.equal(fileKind('report.pdf'), 'document');
  assert.equal(fileKind('setup.exe'), 'program');
  assert.equal(fileKind('photo.webp'), 'image');
  for (const n of ['README', '.bashrc', 'trailing.', 'x.unknown'])
    assert.equal(fileKind(n), 'other');
});

test('dropped text yields valid http(s) links once each', () => {
  const text = `see https://a.example/x.zip, and http://b.example/y?q=1).
https://a.example/x.zip
ftp://nope/z javascript:alert(1) https://`;
  assert.deepEqual(linksFromText(text), ['https://a.example/x.zip', 'http://b.example/y?q=1']);
  assert.deepEqual(linksFromText('https://c.example/a\r\nhttps://c.example/b'), [
    'https://c.example/a',
    'https://c.example/b',
  ]);
  assert.equal(linksFromText('https://d.example/' + ' https://d.example/n'.repeat(1)).length, 2);
});

test('only TXT and CSV files within the limit are read as lists', () => {
  assert.deepEqual(listFile('links.TXT', 10), { name: 'links.TXT', csv: false });
  assert.deepEqual(listFile('list.csv', 10), { name: 'list.csv', csv: true });
  assert.equal(listFile('movie.mp4', 10), null);
  assert.equal(listFile('big.txt', MAX_DROPPED_FILE + 1), null);
});

test('sort menu orders by date (id), name and size', () => {
  const item = (id: number, fileName: string, total: number) =>
    ({ id, fileName, total, written: 0, state: 'Completed', currentBps: 0 }) as FilterableItem;
  const items = [item(1, 'b.zip', 50), item(2, 'a.zip', 900), item(3, 'c.zip', 10)];
  const run = (sortBy: 'id' | 'name' | 'size', sortDir: 'asc' | 'desc') =>
    filterAndSortDownloads(items, {
      nav: 'all',
      query: '',
      statusFilter: 'all',
      sortBy,
      sortDir,
    }).map((x) => x.id);
  assert.deepEqual(run('id', 'desc'), [3, 2, 1]);
  assert.deepEqual(run('id', 'asc'), [1, 2, 3]);
  assert.deepEqual(run('name', 'asc'), [2, 1, 3]);
  assert.deepEqual(run('size', 'desc'), [2, 1, 3]);
  assert.deepEqual(run('size', 'asc'), [3, 1, 2]);
});
