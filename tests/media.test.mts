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
  hlsLinks,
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
  // Files a player fetches by script are tracks for the desktop to identify;
  // segments of a stream are not.
  assert.equal(classify(u + 'v/AQNFCc', 'video/mp4', 200, 'xmlhttprequest'), 'track');
  assert.equal(classify(u + 'clip.mp4', 'audio/mp4', 206, 'other'), 'track');
  assert.equal(classify(u + 'seg-1.m4s', 'video/mp4', 200, 'xmlhttprequest'), null);
  assert.equal(classify(u + 'x.bin', 'application/octet-stream', 200, 'xmlhttprequest'), null);
  // Manifests are found whichever way the player loads them.
  assert.equal(classify(u + 'a.m3u8', '', 200, 'xmlhttprequest'), 'hls');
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

test('an HLS master hides the playlists it references and counts its qualities', () => {
  const base = 'https://cdn.example/v/master.m3u8?sig=1';
  const master = [
    '#EXTM3U',
    '#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="a",NAME="en",URI="audio/en.m3u8"',
    '#EXT-X-STREAM-INF:BANDWIDTH=800000,AUDIO="a"',
    'lo/index.m3u8',
    '#EXT-X-STREAM-INF:BANDWIDTH=2500000,AUDIO="a"',
    '',
    'https://other.example/hi.m3u8',
    '#EXT-X-I-FRAME-STREAM-INF:BANDWIDTH=90000,URI="iframe.m3u8"',
  ].join('\r\n');
  const info = hlsLinks(master, base)!;
  assert.equal(info.variants, 2);
  assert.deepEqual(info.children.sort(), [
    'https://cdn.example/v/audio/en.m3u8',
    'https://cdn.example/v/iframe.m3u8',
    'https://cdn.example/v/lo/index.m3u8',
    'https://other.example/hi.m3u8',
  ]);
  // Media playlists and non-playlists are not masters.
  assert.equal(hlsLinks('#EXTM3U\n#EXTINF:4,\nseg0.ts\n#EXT-X-ENDLIST', base), null);
  assert.equal(hlsLinks('<html>', base), null);

  let list: Candidate[] = [];
  for (const [url, t] of [
    ['https://cdn.example/v/lo/index.m3u8', 2],
    [base, 1],
    ['https://cdn.example/standalone.m3u8', 3],
  ] as const)
    list = rememberMedia(list, { url, kind: 'hls', time: t }, t);
  Object.assign(
    list.find((c) => c.url === base)!,
    info,
  );
  assert.deepEqual(
    ordered(list).map((c) => c.url),
    ['https://cdn.example/standalone.m3u8', base],
    'the referenced variant is hidden, an unrelated playlist stays',
  );
  // Seeing the master again keeps what was learned.
  list = rememberMedia(list, { url: base, kind: 'hls', time: 9 }, 9);
  assert.equal(list.find((c) => c.url === base)!.variants, 2);
});

test('ranged chunks of one file collapse, and tracks hide behind a manifest', async () => {
  const { trackUrl, ordered } = await import('../apps/browser-extension/src/media.ts');
  assert.equal(
    trackUrl('https://cdn.example/v/a.mp4?oh=1&bytestart=0&byteend=999&efg=x'),
    'https://cdn.example/v/a.mp4?oh=1&efg=x',
  );
  assert.equal(trackUrl('https://cdn.example/v/a.mp4?sig=1'), 'https://cdn.example/v/a.mp4?sig=1');
  const t = (url: string, kind: 'hls' | 'track' | 'direct', time = 1) => ({ url, kind, time });
  assert.deepEqual(
    ordered([t('https://h/a.mp4', 'track'), t('https://h/m.m3u8', 'hls')]).map((c) => c.kind),
    ['hls'],
  );
  assert.deepEqual(
    ordered([t('https://h/a.mp4', 'track'), t('https://h/f.mp4', 'direct')]).map((c) => c.kind),
    ['direct', 'track'],
  );
});

test('page tracks: video-only choices leave pairing to the desktop', async () => {
  const { catalog, options } = await import('../apps/browser-extension/src/media.ts');
  const c = catalog({
    protocol: 'tracks',
    choices: [
      { id: 't0', kind: 'video', height: 720 },
      { id: 't1', kind: 'audio' },
      { id: 't2', kind: 'muxed', height: 540, codecs: 'h264,aac' },
    ],
  });
  assert.ok(c);
  assert.deepEqual(options(c), [
    { label: '720p', video: 't0', audio: undefined },
    { label: '540p', video: 't2', audio: undefined },
    { label: 'Audio only', audio: 't1' },
  ]);
  assert.equal(catalog({ protocol: 'blob', choices: [] }), null);
});

test('page tracks of the playing video come first and show their length', async () => {
  const { catalog, options } = await import('../apps/browser-extension/src/media.ts');
  const c = catalog({
    protocol: 'tracks',
    choices: [
      { id: 't0', kind: 'muxed', height: 1024, duration: 31.2 },
      { id: 't1', kind: 'muxed', height: 576, duration: 11.04 },
      { id: 't2', kind: 'muxed', height: 1024, duration: 64 },
    ],
  });
  assert.ok(c);
  assert.deepEqual(
    options(c, undefined, 11).map((o) => o.label),
    ['▶ 576p · 0:11'],
  );
  // A feed preloaded other videos only: nothing is offered, never another one.
  assert.deepEqual(options(c, undefined, 48), []);
  // Unknown length: everything, highest first.
  assert.deepEqual(
    options(c).map((o) => o.label),
    ['1024p · 0:31', '1024p · 1:04', '576p · 0:11'],
  );
  assert.equal(
    catalog({ protocol: 'tracks', choices: [{ id: 't0', kind: 'muxed', duration: -1 }] }),
    null,
  );
});

test('file names come from the caption, then the page title without the site', async () => {
  const { caption, choose, pageTitle } = await import('../apps/browser-extension/src/title.ts');
  const block = [
    '@FB:Trang Ey',
    'Follow',
    'Mẹ em thấy bả lắc đầu 🤣 #xuhuong',
    '10.8K',
    '277',
    '00:08 / 00:11',
    'Dân tổ ... xích lô phố cổ Hà Nội... Xem thêm',
  ].join('\n');
  assert.equal(caption(block), 'Mẹ em thấy bả lắc đầu 🤣 #xuhuong');
  assert.equal(
    caption('Dân tổ ... xích lô phố cổ Hà Nội... Xem thêm'),
    'Dân tổ ... xích lô phố cổ Hà Nội',
  );
  assert.equal(caption('1.2K\n0:13\nShare'), '');
  // A group name longer than the truncated caption must not win.
  assert.equal(
    caption(
      'Nghiện AI (một phiên bản mới của cộng đồng Nghiện AI)\nHoang Tran · 24 Tháng 12\nDân tổ ... xích lô phố cổ Hà Nội... Xem thêm',
    ),
    'Dân tổ ... xích lô phố cổ Hà Nội',
  );
  assert.equal(pageTitle('(3) Big Buck Bunny | Facebook', 'web.facebook.com'), 'Big Buck Bunny');
  assert.equal(pageTitle('Facebook', 'web.facebook.com'), '');
  // A Media Session title that is only the site's name is no name either.
  assert.equal(pageTitle('Facebook', 'www.facebook.com'), '');
  assert.equal(pageTitle('Facebook - Facebook', 'www.facebook.com'), '');
  assert.equal(pageTitle('Clip name - TikTok', 'www.tiktok.com'), 'Clip name');
  assert.equal(choose(['', '  ', 'Caption a\nb', 'fallback']), 'Caption a b');
});

test('with no caption the name is the site and the time, not the host', async () => {
  const { fallbackName } = await import('../apps/browser-extension/src/title.ts');
  assert.equal(
    fallbackName('www.facebook.com', new Date(2026, 11, 28, 1, 35, 7)),
    'facebook 2026-12-28 01-35-07',
  );
  assert.equal(
    fallbackName('m.youtube.com', new Date(2026, 0, 2, 3, 4, 5)),
    'youtube 2026-01-02 03-04-05',
  );
});
