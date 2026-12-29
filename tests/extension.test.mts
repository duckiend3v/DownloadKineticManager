import test from 'node:test';
import assert from 'node:assert/strict';
import {
  settings,
  defaults,
  http,
  eligible,
  candidate,
  links,
  evidence,
  matches,
  referer,
  site,
  safeLabel,
  type Item,
} from '../apps/browser-extension/src/policy.ts';
import {
  ask,
  connectedToDesktop,
  reply,
  transfer,
  settle,
  type Ticket,
} from '../apps/browser-extension/src/handoff.ts';

const token = crypto.randomUUID();
const url = 'https://files.example.org/doc.zip';
const item: Item = {
  url,
  finalUrl: url,
  id: 9,
  filename: 'C:\\Downloads\\doc.zip',
  paused: false,
  startTime: new Date(1000).toISOString(),
  danger: 'safe',
  state: 'in_progress',
  incognito: false,
  totalBytes: 2048,
  referrer: 'https://files.example.org/home',
};
const headers = [
  { name: 'Content-Length', value: '2048' },
  { name: 'Content-Disposition', value: 'attachment; filename="doc.zip"' },
  { name: 'ETag', value: '"etag"' },
];
const proof = evidence('GET', 200, headers, 1000)!;
const offer = { url, proof, browserId: item.id };
test('capture is on by default, old settings migrate once, filters normalize', () => {
  assert.equal(settings(undefined).auto, true);
  // Settings saved before ADR-027 (no v) had capture off by default.
  assert.equal(settings({ ...defaults, v: undefined, auto: false }).auto, true);
  // A choice saved since then is kept.
  assert.equal(settings({ ...defaults, auto: false }).auto, false);
  const s = settings({
    ...defaults,
    extensions: ['.ZIP', 'tar.gz', 'zip'],
    minimum: 1024,
    excluded: ['Example.org.', 'münich.de'],
  });
  assert.deepEqual(s.extensions, ['zip', 'tar.gz']);
  for (const host of ['example.org', 'a.example.org', 'a.example.org.', 'xn--mnich-kva.de'])
    assert.equal(eligible('https://' + host + '/a.zip', s), null);
  const valid = 'https://notexample.org/a.TAR.GZ';
  assert.equal(eligible(valid, s, -1), valid);
  assert.equal(eligible(valid, s, 1023), null);
  assert.equal(eligible(valid, s, 1024), valid);
  assert.equal(eligible(valid + '.exe', s), null);
  assert.equal(eligible(valid, { ...s, enabled: false }), null);
  for (const bad of [
    { minimum: NaN },
    { minimum: -1 },
    { extensions: ['*'] },
    { excluded: ['http://x.com'] },
    { excluded: ['com/path'] },
    { enabled: 'true' },
  ])
    assert.throws(() => settings({ ...defaults, ...bad }));
});
test('URLs strip fragments and reject credentials, local schemes, malformed links and excess batches', () => {
  for (const bad of [
    'file:///x',
    'blob:' + url,
    'data:,zip',
    'javascript:void(0)',
    'https://u:pass@a.org/x',
    'https://a.org\\b',
    url + '\n',
    url + 'x'.repeat(4097),
    false,
  ])
    assert.equal(http(bad), null);
  assert.deepEqual(links([url, url + '#frag', 'file:///a', url + '?signature=SECRET'], defaults), [
    url,
    url + '?signature=SECRET',
  ]);
  assert.equal(safeLabel(url + '?token=SECRET').includes('SECRET'), false);
  assert.equal(site(url), 'https://files.example.org/*');
  assert.throws(() => links(Array(101).fill(url), defaults));
});
test('browser downloads hand over the final signed URL, unknown sizes and other referrers', () => {
  const s = { ...defaults, extensions: ['zip'] };
  assert.equal(candidate(item, s), url);
  // Google Drive: a link on drive.google.com redirects to a signed URL on
  // another host, with no size and a .zip name from the server.
  const drive = 'https://drive.usercontent.google.com/download?id=abc&export=download&confirm=t';
  assert.equal(
    candidate(
      {
        ...item,
        url: 'https://drive.google.com/uc?id=abc&export=download',
        finalUrl: drive,
        totalBytes: -1,
        referrer: 'https://drive.google.com/file/d/abc/view?usp=sharing',
      },
      s,
    ),
    drive,
  );
  for (const change of [
    { paused: true },
    { danger: 'uncommon' },
    { state: 'complete' },
    { incognito: true },
    { filename: 'doc.exe' },
    { byExtensionId: 'self' },
    { referrer: 'file:///x' },
    { finalUrl: 'blob:' + url },
    { url: 'data:,x', finalUrl: 'data:,x' },
  ])
    assert.equal(candidate({ ...item, ...change }, s), null);
  assert.equal(
    referer('https://drive.google.com/file/d/abc/view?usp=sharing&token=SECRET#x'),
    'https://drive.google.com/file/d/abc/view',
  );
});
test('GET evidence accepts files without ETag or attachment and refuses pages and partial bodies', () => {
  assert.deepEqual(proof, { time: 1000, size: 2048, tag: '"etag"' });
  assert.ok(matches(item, proof, 1001));
  assert.ok(!matches(item, proof, 25000));
  assert.ok(!matches({ ...item, totalBytes: 2049 }, proof, 1001));
  // No ETag, no attachment, no length: still a file, sizes not compared.
  const bare = evidence('GET', 200, [{ name: 'content-type', value: 'application/zip' }], 1000)!;
  assert.deepEqual(bare, { time: 1000, size: -1, tag: '' });
  assert.ok(matches({ ...item, totalBytes: -1 }, bare, 1001));
  assert.equal(evidence('GET', 200, [{ name: 'ETag', value: 'W/"x"' }], 1000)?.tag, '');
  // A gzip-coded file is the engine's to expand (ADR-031); one coding only.
  const coded = [...headers, { name: 'Content-Encoding', value: 'gzip' }];
  // Its sizes are not comparable: the browser reports expanded bytes.
  const codedProof = evidence('GET', 200, coded, 1000)!;
  assert.deepEqual(codedProof, { time: 1000, size: -1, tag: '' });
  assert.ok(matches({ ...item, totalBytes: 3166424 }, codedProof, 1001));
  assert.equal(
    evidence('GET', 200, [...coded, { name: 'content-encoding', value: 'gzip' }], 1000),
    null,
  );
  assert.equal(evidence('POST', 200, headers, 1000), null);
  assert.equal(evidence('GET', 206, headers, 1000), null);
  for (const extra of [
    { name: 'content-encoding', value: 'br' },
    { name: 'content-type', value: 'text/html; charset=utf-8' },
    { name: 'content-range', value: 'bytes 0-1/2' },
    { name: 'content-length', value: '2048' },
  ])
    assert.equal(evidence('GET', 200, [...headers, extra], 1000), null, extra.name);
  const zero = [{ name: 'content-length', value: '0' }];
  assert.equal(evidence('GET', 200, zero, 1000), null);
});
function harness() {
  const events: string[] = [];
  const messages: object[] = [];
  let ticket: Ticket | undefined;
  const io = {
    request: async (msg: object): Promise<unknown> => {
      messages.push(msg);
      const { id, op } = msg as { id: string; op: string };
      events.push(op);
      return op === 'prepare'
        ? { v: 1, id, status: 'ready', reservation: token }
        : { v: 1, id, status: 'accepted' };
    },
    current: async () => true,
    cancel: async (id: number) => {
      assert.equal(id, item.id);
      events.push('cancel');
    },
    lookup: async (): Promise<Item | undefined> => ({
      ...item,
      state: 'interrupted',
      error: 'USER_CANCELED',
    }),
    save: async (t: Ticket) => {
      ticket = t;
      events.push(t.stage);
    },
    finish: async (_: Ticket, accepted: boolean) => {
      events.push(accepted ? 'sent' : 'released');
      ticket = undefined;
    },
  };
  return { events, messages, io, pending: () => ticket };
}
test('offline, wrong transaction, malformed or late replies cannot authorize cancellation', async () => {
  for (const bad of [
    null,
    false,
    {},
    { v: 1, id: 'wrong', status: 'ready' },
    { v: 1, id: 'ok', status: 'ready', extra: true },
  ]) {
    assert.equal(reply(bad, 'ok', 'ready'), false);
    const h = harness();
    h.io.request = async () => bad;
    assert.equal(await transfer(offer, 'key', h.io), 'browser');
    assert.deepEqual(h.events, []);
  }
  let closed = false;
  assert.equal(
    await ask(
      (_, signal) =>
        new Promise(() =>
          signal.addEventListener('abort', () => {
            closed = true;
          }),
        ),
      'id',
      'prepare',
      'ready',
      {},
      10,
    ),
    false,
  );
  assert.equal(closed, true);
  const h = harness();
  h.io.request = async () => {
    throw Error('offline');
  };
  assert.equal(await transfer(offer, 'key', h.io), 'browser');
  assert.deepEqual(h.events, []);
});
test('cancel only after a durable ready and journal, with no cookies, path or referrer in messages', async () => {
  const h = harness();
  assert.equal(await transfer(offer, 'hash', h.io), 'sent');
  assert.deepEqual(h.events, ['prepare', 'intent', 'cancel', 'commit', 'commit', 'sent']);
  const id = (h.messages[0] as { id: string }).id;
  assert.deepEqual(h.messages, [
    { id, v: 1, op: 'prepare', url, expectedBytes: 2048, etag: '"etag"' },
    { v: 1, id, op: 'commit', reservation: token },
  ]);
  const manual = harness();
  assert.equal(await transfer({ url }, 'key', manual.io), 'sent');
  assert.ok(!manual.events.includes('cancel'));
});
test('browser races, storage failures and rejected cancellation never start the desktop job', async () => {
  const expired = harness();
  let checks = 0;
  expired.io.current = async () => ++checks === 1;
  assert.equal(await transfer(offer, 'hash', expired.io), 'browser');
  assert.ok(!expired.events.includes('cancel'));
  const full = harness();
  full.io.save = async () => {
    throw Error('quota');
  };
  assert.equal(await transfer(offer, 'key', full.io), 'browser');
  assert.deepEqual(full.events, ['prepare', 'release']);
  const race = harness();
  race.io.lookup = async () => ({ ...item, state: 'complete' });
  assert.equal(await transfer(offer, 'hash', race.io), 'browser');
  assert.deepEqual(race.events, ['prepare', 'intent', 'cancel', 'release', 'released']);
  const refused = harness();
  refused.io.cancel = async () => {
    throw Error('already finished');
  };
  refused.io.lookup = async () => ({ ...item, state: 'complete' });
  assert.equal(await transfer(offer, 'key', refused.io), 'browser');
  assert.equal(refused.messages.length, 2);
  const post = harness();
  assert.equal(await transfer({ url, browserId: 9 }, 'key', post.io), 'browser');
  assert.equal(post.messages.length, 0);
});
test('commit loss retains only opaque recovery data and reuses the same ID after worker restart', async () => {
  const h = harness(),
    send = h.io.request;
  h.io.request = async (m) => {
    const r = await send(m);
    return h.messages.length === 1 ? r : null;
  };
  assert.equal(await transfer(offer, 'hash', h.io), 'pending');
  const pending = structuredClone(h.pending()!);
  assert.equal(pending.stage, 'commit');
  assert.ok(!JSON.stringify(pending).includes(url));
  const restarted = harness();
  assert.equal(await settle(pending, restarted.io), 'sent');
  assert.deepEqual(restarted.messages, [
    { id: pending.id, v: 1, op: 'commit', reservation: token },
  ]);
  const missing = harness();
  missing.io.lookup = async () => undefined;
  assert.equal(await transfer(offer, 'hash', missing.io), 'pending');
  assert.equal(missing.messages.length, 1);
});
test('prepare requires a well-formed durable reservation before a browser cancel or commit', async () => {
  for (const reservation of [
    undefined,
    '',
    'short',
    'x'.repeat(129),
    'bad/characters_____',
    'reservation_0123456789',
    '00000000-0000-0000-0000-000000000000',
  ]) {
    const h = harness();
    h.io.request = async (message) => {
      const { id, op } = message as { id: string; op: string };
      return op === 'prepare'
        ? { v: 1, id, status: 'ready', ...(reservation === undefined ? {} : { reservation }) }
        : { v: 1, id, status: 'accepted' };
    };
    assert.equal(await transfer(offer, 'key', h.io), 'browser');
    assert.deepEqual(h.events, []);
  }
});
test('uncertain cancellation preserves its journal, while a confirmed cancel commits the same reservation', async () => {
  const unknown = harness();
  unknown.io.cancel = async () => {
    throw Error('connection lost during cancel');
  };
  unknown.io.lookup = async () => {
    throw Error('downloads API unavailable');
  };
  assert.equal(await transfer(offer, 'key', unknown.io), 'pending');
  assert.equal(unknown.pending()?.stage, 'intent');
  assert.equal(unknown.pending()?.reservation, token);
  assert.equal(unknown.messages.length, 1);

  const confirmed = harness();
  confirmed.io.cancel = async () => {
    throw Error('cancel raced its completion');
  };
  assert.equal(await transfer(offer, 'key', confirmed.io), 'sent');
  assert.equal(confirmed.pending(), undefined);
  assert.deepEqual(confirmed.messages[1], {
    id: (confirmed.messages[0] as { id: string }).id,
    v: 1,
    op: 'commit',
    reservation: token,
  });
});
test('lookup only authorizes commit for the exact interrupted USER_CANCELED record', async () => {
  for (const after of [
    undefined,
    { ...item, state: 'complete' },
    { ...item, state: 'interrupted', error: 'NETWORK_FAILED' },
    { ...item, state: 'in_progress' },
  ]) {
    const h = harness();
    h.io.lookup = async () => after;
    const result = await transfer(offer, 'key', h.io);
    assert.equal(result, after?.state === 'in_progress' || !after ? 'pending' : 'browser');
    assert.equal(h.messages.length, result === 'pending' ? 1 : 2);
    assert.equal(h.pending() !== undefined, result === 'pending');
  }
});
test('signed links carry their identity to prepare; fragments and failed checks stay in the browser', async () => {
  const signed = await (async () => {
    const h = harness();
    const auth = { cookie: 'SID=1', referer: 'https://drive.google.com/view', userAgent: 'UA' };
    const drive = 'https://drive.usercontent.google.com/download?id=abc&confirm=t';
    const noSize = { time: 1000, size: -1, tag: '' };
    assert.equal(
      await transfer({ url: drive, proof: noSize, browserId: item.id, auth }, 'key', h.io),
      'sent',
    );
    return h.messages[0] as Record<string, unknown>;
  })();
  assert.equal(signed.op, 'prepare');
  assert.equal(signed.cookie, 'SID=1');
  assert.equal(signed.userAgent, 'UA');
  // Unknown size: no size or ETag is claimed.
  assert.equal('expectedBytes' in signed, false);
  assert.equal('etag' in signed, false);
  const h = harness();
  assert.equal(await transfer({ url: url + '#frag' }, 'key', h.io), 'browser');
  assert.equal(h.messages.length, 0);
  let checks = 0;
  h.io.current = async () => {
    if (++checks === 2) throw Error('lost permission');
    return true;
  };
  assert.equal(await transfer({ url }, 'key', h.io), 'browser');
  assert.deepEqual(h.events, ['prepare', 'release']);
  assert.equal(h.pending(), undefined);
});
test('only health checks reconnect once with a fresh transaction', async () => {
  const ids = new Set<string>();
  const online = await connectedToDesktop(async (m) => {
    const { op, id } = m as { op: string; id: string };
    assert.equal(op, 'ping');
    ids.add(id);
    return ids.size === 1 ? null : { v: 1, id, status: 'online' };
  });
  assert.ok(online);
  assert.equal(ids.size, 2);
  let attempts = 0;
  assert.equal(
    await connectedToDesktop(async () => {
      attempts++;
      throw Error('offline');
    }),
    false,
  );
  assert.equal(attempts, 2);
});
test('safe labels do not expose query secrets or render markup characters', () => {
  const value = safeLabel('https://files.example.org/%3Cimg%3E.zip?token=secret');
  assert.ok(!value.includes('secret'));
  assert.ok(!/[<>&"']/.test(value));
});
