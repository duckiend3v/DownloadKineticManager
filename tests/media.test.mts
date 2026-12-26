import test from 'node:test';
import assert from 'node:assert/strict';
import {
  catalog,
  classify,
  mediaUrl,
  options,
  ordered,
  perTab,
  rememberMedia,
  type Candidate,
} from '../apps/browser-extension/src/media.ts';
import { settings } from '../apps/browser-extension/src/policy.ts';

test('media detection is on by default, older settings turn it on, and off is kept', () => {
  assert.equal(settings(undefined).media, true);
  const old = { enabled: true, auto: false, extensions: [], excluded: [], minimum: 0 };
  assert.equal(settings(old).media, true);
  assert.equal(settings({ ...old, media: false }).media, false);
  assert.throws(() => settings({ ...old, media: 'yes' }));
});

test('media URLs keep a signed query but drop fragments and refuse credentials or other schemes', () => {
  assert.equal(
    mediaUrl('https://cdn.example/v/a.m3u8?sig=1#t=4'),
    'https://cdn.example/v/a.m3u8?sig=1',
  );
  for (const bad of [
    'blob:https://site.example/5d1',
    'data:video/mp4;base64,AAAA',
    'https://u:p@cdn.example/a.mp4',
    'file:///C:/a.mp4',
    'https://cdn.example/a b.mp4',
    'https://cdn.example/' + 'a'.repeat(8200),
    42,
  ])
    assert.equal(mediaUrl(bad), null, String(bad).slice(0, 40));
});

test('only manifests and whole media files are candidates', () => {
  const u = 'https://cdn.example/';
  assert.equal(classify(u + 'master.m3u8', 'application/vnd.apple.mpegurl', 200), 'hls');
  assert.equal(classify(u + 'x', 'application/x-mpegURL; charset=utf-8', 200), 'hls');
  assert.equal(classify(u + 'a.m3u8', '', 200), 'hls');
  assert.equal(classify(u + 'a.mpd', 'application/dash+xml', 200), 'dash');
  assert.equal(classify(u + 'a.mpd', 'text/xml', 200), 'dash');
  assert.equal(classify(u + 'clip.mp4', 'video/mp4', 206), 'direct');
  assert.equal(classify(u + 'song.mp3', 'audio/mpeg', 200), 'direct');
  // Segments, pages, scripts and failed responses are not.
  assert.equal(classify(u + 'seg-1.ts', 'video/mp2t', 200), null);
  assert.equal(classify(u + 'seg-1.m4s', 'video/mp4', 200), null);
  assert.equal(classify(u + 'page.m3u8', 'text/html', 200), null);
  assert.equal(classify(u + 'clip.mp4', 'video/mp4', 404), null);
  assert.equal(classify(u + 'app.js', 'application/javascript', 200), null);
});

test('per-tab candidates are bounded, deduplicated, expire and list manifests first', () => {
  let list: Candidate[] = [];
  for (let i = 0; i < perTab + 5; i++)
    list = rememberMedia(list, { url: 'https://c/' + i + '.mp4', kind: 'direct', time: i }, i);
  assert.equal(list.length, perTab);
  assert.equal(list[0]!.url, 'https://c/5.mp4');
  list = rememberMedia(list, { url: 'https://c/24.mp4', kind: 'direct', time: 30 }, 30);
  assert.equal(list.filter((c) => c.url === 'https://c/24.mp4').length, 1);
  const later = rememberMedia(
    list,
    { url: 'https://c/m.m3u8', kind: 'hls', time: 31 * 60 * 1000 },
    31 * 60 * 1000,
  );
  assert.deepEqual(
    later.map((c) => c.url),
    ['https://c/m.m3u8'],
  );
  const mixed = ordered([
    { url: 'a', kind: 'direct', time: 3 },
    { url: 'b', kind: 'dash', time: 1 },
    { url: 'c', kind: 'hls', time: 2 },
  ]);
  assert.deepEqual(
    mixed.map((c) => c.url),
    ['c', 'b', 'a'],
  );
});

test('inspect replies are validated and become real quality options', () => {
  assert.equal(catalog(null), null);
  assert.equal(catalog({ protocol: 'rtmp', choices: [] }), null);
  assert.equal(catalog({ protocol: 'hls', choices: [{ id: '../x', kind: 'video' }] }), null);
  assert.equal(
    catalog({ protocol: 'hls', choices: [{ id: 'v0', kind: 'video', height: -1 }] }),
    null,
  );
  assert.equal(
    catalog({
      protocol: 'hls',
      choices: Array.from({ length: 49 }, (_, i) => ({ id: 'v' + i, kind: 'muxed' })),
    }),
    null,
  );
  const dash = catalog({
    protocol: 'dash',
    choices: [
      { id: 'd0', kind: 'video', height: 360, bandwidth: 400000 },
      { id: 'd1', kind: 'video', height: 720, bandwidth: 1500000 },
      { id: 'd2', kind: 'audio', bandwidth: 64000 },
      { id: 'd3', kind: 'audio', bandwidth: 128000 },
    ],
  })!;
  assert.deepEqual(options(dash), [
    { label: '720p · 1500 kbps', video: 'd1', audio: 'd3' },
    { label: '360p · 400 kbps', video: 'd0', audio: 'd3' },
    { label: 'Audio only · 128 kbps', audio: 'd3' },
  ]);
  const hls = catalog({
    protocol: 'hls',
    choices: [{ id: 'v0', kind: 'muxed', height: 480, codecs: 'avc1.4d401f,mp4a.40.2' }],
  })!;
  assert.deepEqual(options(hls), [
    { label: '480p', video: 'v0', audio: undefined },
    { label: 'Audio only', video: 'v0', audioOnly: true },
  ]);
  // No streams: nothing to offer.
  assert.deepEqual(options({ protocol: 'hls', choices: [] }), []);
});
