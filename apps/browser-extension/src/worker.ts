import {
  allowed,
  candidate,
  evidence,
  http,
  limit,
  links,
  matches,
  referer,
  settings,
  site,
  type Proof,
} from './policy.ts';
import {
  connectedToDesktop,
  host,
  settle,
  transfer,
  type Auth,
  type Ticket,
  type Result,
} from './handoff.ts';
import { safeLabel } from './policy.ts';
import { panelKeys, resolveLang, text, type Text } from './i18n.ts';
const words = async () => text(resolveLang((await config()).lang, chrome.i18n.getUILanguage()));
const errorKeys: Record<string, keyof Text> = {
  protected: 'protected',
  live: 'live',
  unsupported: 'unsupported',
  ffmpegMissing: 'ffmpegMissing',
  timeout: 'timeout',
  busy: 'addBusy',
  status: 'status',
  notPlaying: 'notPlaying',
};
import {
  catalog,
  classify,
  mediaUrl,
  options,
  ordered,
  hlsLinks,
  peekLimit,
  rememberMedia,
  trackBatches,
  trackUrl,
  type Candidate,
} from './media.ts';

const { local, session } = chrome.storage;
const config = async () => settings((await local.get('settings')).settings);
// One bounded request per port. A timed-out host must not keep the worker alive.
const request = (msg: object, signal: AbortSignal): Promise<unknown> =>
  new Promise((resolve) => {
    const port = chrome.runtime.connectNative(host);
    port.onDisconnect.addListener(() => {
      void chrome.runtime.lastError;
      resolve(null);
    });
    port.onMessage.addListener((value) => resolve(value));
    signal.addEventListener('abort', () => port.disconnect(), { once: true });
    port.postMessage(msg);
  });
const lookup = async (id: number) => (await chrome.downloads.search({ id }))[0];
// Host access is granted at install, but the user can still restrict it per
// site in the browser, so check the exact origin.
const granted = async (url: string) => {
  const origin = site(url);
  return !!origin && chrome.permissions.contains({ origins: [origin] });
};
const digest = async (value: string) =>
  Array.from(
    new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(value))),
    (n) => n.toString(16).padStart(2, '0'),
  ).join('');
const setStatus = async (result: string) => {
  await session.set({ result });
  await chrome.action.setBadgeBackgroundColor({ color: '#2854dc' });
  await chrome.action.setBadgeText({
    text: result === 'pending' ? '!' : result === 'review' ? '1' : '',
  });
};
// Serialize mutations across event handlers. Busy downloads stay with Chromium.
let queue = Promise.resolve(),
  depth = 0;
function serial<T>(action: () => Promise<T>) {
  if (depth >= 32) return Promise.reject(Error('busy'));
  depth++;
  const next = queue.then(action);
  queue = next
    .then(
      () => {},
      () => {},
    )
    .finally(() => {
      depth--;
    });
  return next;
}
function event(action: () => Promise<unknown>) {
  return serial(action)
    .catch(() => setStatus('busy'))
    .catch(() => {});
}
type Seen = { id: number; key: string; proof: Proof };
type Header = { key: string; proof: Proof | null; time: number };
async function state() {
  const data = await session.get(['headers', 'seen', 'recent']);
  const now = Date.now();
  return {
    headers: ((data.headers ?? []) as Header[]).filter((p) => now - p.time < 20000),
    seen: ((data.seen ?? []) as Seen[]).filter((p) => now - p.proof.time < 20000),
    recent: ((data.recent ?? []) as Recent[]).filter((p) => now - p.time < 60000),
  };
}
// What was sent lately: a browser download by its id (one click), a link
// from the popup or menu by its URL (one minute).
type Recent = { key: string; time: number; browserId?: number };
type Review = { id: string; time: number; urls: string[]; failed?: boolean };
const tickets = async (): Promise<Ticket[]> =>
  ((await local.get('tickets')).tickets ?? []) as Ticket[];
async function save(t: Ticket) {
  const rest = (await tickets()).filter((x) => x.id !== t.id);
  if (rest.length >= 32) throw Error('pending limit');
  await local.set({ tickets: [...rest, t] });
}
async function remember(key: string, browserId?: number) {
  const { recent } = await state();
  await session.set({ recent: [...recent, { key, time: Date.now(), browserId }].slice(-256) });
}
async function finish(t: Ticket, sent: boolean) {
  if (sent) await remember(t.key, t.browserId);
  await local.set({ tickets: (await tickets()).filter((x) => x.id !== t.id) });
}
const io = { request, save, finish, lookup, cancel: (id: number) => chrome.downloads.cancel(id) };
async function duplicate(key: string, browserId?: number) {
  // Clicking the same link again starts a new browser download, which the
  // user means: only the same download, or a link still in flight, repeats.
  const same = (x: { key: string; browserId?: number }) =>
    x.key === key && (browserId === undefined || x.browserId === browserId);
  return (await tickets()).some(same) || (await state()).recent.some(same);
}
// Cookies the browser holds for this URL, as one Cookie header. Too long a
// jar cannot be sent, so the browser keeps that download.
const maxCookie = 8192;
async function identity(url: string, from?: string): Promise<Auth | null> {
  const jar = await chrome.cookies.getAll({ url }).catch(() => []);
  const cookie = jar.map((c) => c.name + '=' + c.value).join('; ');
  if (
    cookie.length > maxCookie ||
    [...cookie].some((c) => c.charCodeAt(0) < 32 || c.charCodeAt(0) === 127)
  )
    return null;
  const ref = from ? referer(from) : undefined;
  return {
    ...(cookie ? { cookie } : {}),
    ...(ref ? { referer: ref } : {}),
    userAgent: navigator.userAgent,
  };
}
async function submit(url: string, seen?: Seen, browser = false): Promise<Result> {
  const key = await digest(url);
  if (await duplicate(key, seen?.id)) return 'duplicate';
  const current = async () => {
    const s = await config();
    if (!seen)
      return (
        links([url], s)[0] === url &&
        !(await chrome.downloads.search({ url, state: 'in_progress', limit: 1 })).length
      );
    const item = await lookup(seen.id);
    return (
      !!item &&
      candidate(item, s) === url &&
      seen.key === key &&
      matches(item, seen.proof, Date.now()) &&
      (await granted(url))
    );
  };
  if (!(await current())) return 'filtered';
  if (browser) {
    await chrome.downloads.download({ url, conflictAction: 'uniquify' });
    await remember(key);
    return 'started';
  }
  const from = seen ? (await lookup(seen.id))?.referrer : undefined;
  const auth = await identity(url, from);
  if (!auth) return 'browser';
  return transfer({ url, proof: seen?.proof, browserId: seen?.id, auth }, key, {
    ...io,
    current,
  });
}
async function capture(id: number, manual = false): Promise<Result | 'review'> {
  const s = await config();
  if (!s.enabled) return 'filtered';
  const item = await lookup(id);
  const url = item && candidate(item, s);
  if (!item || !url || !(await granted(url))) return 'browser';
  const key = await digest(url);
  const { headers, seen } = await state();
  let record = seen.find((x) => x.id === id && x.key === key);
  if (!record && !manual) {
    const hits = headers.filter((x) => x.key === key);
    const proof = hits.length === 1 && hits[0]?.proof;
    if (!proof || !matches(item, proof, Date.now())) return 'browser';
    record = { id, key, proof };
    await session.set({
      seen: [...seen, record].slice(-32),
      headers: headers.filter((x) => x.key !== key),
    });
  }
  if (!record || !matches(item, record.proof, Date.now())) return 'browser';
  if (!manual && !s.auto) return 'review';
  return submit(url, record);
}
// Record GET responses that are files, so a download that follows can be
// matched to what the browser actually received (method, size, ETag).
chrome.webRequest.onHeadersReceived.addListener(
  (d): undefined => {
    if (d.tabId < 0) return;
    const u = http(d.url);
    if (!u) return;
    const proof = evidence(d.method, d.statusCode, d.responseHeaders ?? [], d.timeStamp);
    if (!proof) return;
    event(async () => {
      if (!allowed(u, await config()) || !(await granted(u.href))) return;
      const { headers } = await state();
      await session.set({
        headers: [...headers, { key: await digest(u.href), time: d.timeStamp, proof }].slice(-64),
      });
    });
  },
  { urls: ['http://*/*', 'https://*/*'], types: ['main_frame', 'sub_frame', 'other'] },
  ['responseHeaders'],
);
// Alt+click leaves the next download to the browser, as in IDM.
const bypassFor = 5000;
async function bypassed() {
  const { bypass } = (await session.get('bypass')) as { bypass?: number };
  if (!bypass || Date.now() > bypass) return false;
  await session.remove('bypass');
  return true;
}
// Downloads the user kept in the browser (Alt+click): later size or name
// updates must not capture them after all.
async function kept(id: number) {
  return (((await session.get('kept')).kept ?? []) as number[]).includes(id);
}
async function keep(id: number) {
  const list = ((await session.get('kept')).kept ?? []) as number[];
  await session.set({ kept: [...list, id].slice(-32) });
}
// Capture decisions still running, by download id. The browser waits for
// onDeterminingFilename before it asks where to save, so a download DKM
// takes over is cancelled before any Save As dialog appears.
const deciding = new Map<number, Promise<unknown>>();
// Longer than the desktop's prepare deadline (6.5 s); past it the browser
// continues on its own, so a stuck decision never stalls a download.
const decideFor = 9000;
chrome.downloads.onCreated.addListener((item) => {
  if (item.incognito || item.byExtensionId) return;
  const done = event(async () => {
    if (!(await config()).enabled) return;
    if (await bypassed()) return keep(item.id);
    await setStatus(await capture(item.id));
  });
  deciding.set(item.id, done);
  void done.finally(() => setTimeout(() => deciding.delete(item.id), decideFor));
});
chrome.downloads.onDeterminingFilename.addListener((item, suggest) => {
  const done = deciding.get(item.id);
  if (!done) return;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<void>((ok) => (timer = setTimeout(ok, decideFor)));
  void Promise.race([done, late]).finally(() => {
    clearTimeout(timer);
    deciding.delete(item.id);
    // Throws when the download was cancelled meanwhile; nothing to name.
    try {
      suggest();
    } catch {
      /* cancelled */
    }
  });
  return true;
});
chrome.downloads.onChanged.addListener((change) => {
  // Some Chromium builds supply the size or the target name after onCreated.
  if (!change.state && (change.totalBytes || change.filename))
    event(async () => {
      const { headers, seen } = await state();
      if (
        !headers.length ||
        seen.some((x) => x.id === change.id) ||
        !(await config()).enabled ||
        (await kept(change.id))
      )
        return;
      const result = await capture(change.id);
      if (result !== 'browser') await setStatus(result);
    });
  if (change.state?.current && change.state.current !== 'in_progress')
    event(async () => {
      const { seen } = await state();
      if (seen.some((p) => p.id === change.id)) {
        const left = seen.filter((p) => p.id !== change.id);
        await session.set({ seen: left });
        if (!left.length && (await session.get('result')).result === 'review')
          await setStatus('browser');
      }
    });
});
const menu = [
  ['link', 'menuLink', ['link']],
  ['selection', 'menuSelection', ['selection']],
  ['page', 'menuPage', ['page', 'link', 'selection']],
] as const;
async function menus() {
  await chrome.contextMenus.removeAll();
  if (!(await config()).enabled) return;
  const t = await words();
  for (const [id, key, contexts] of menu)
    await new Promise<void>((ok, fail) => {
      chrome.contextMenus.create(
        {
          id,
          title: t[key],
          contexts: [...contexts],
          documentUrlPatterns: ['https://*/*', 'http://*/*'],
        },
        () => (chrome.runtime.lastError ? fail(Error('menu')) : ok()),
      );
    });
}
// Injected in the isolated world only for a user gesture. Never return page text.
function scan(selected: boolean, cap: number) {
  const selection = window.getSelection(),
    urls = new Set<string>();
  for (let i = 0; i < document.links.length; i++) {
    if (i >= 20000) throw Error('document limit');
    const link = document.links[i]!;
    if (selected && !selection?.containsNode(link, true)) continue;
    if (/^https?:/i.test(link.href) && link.href.length <= 4096) urls.add(link.href);
    if (urls.size > cap) break;
  }
  return [...urls];
}
async function collect(
  mode: string,
  tab: chrome.tabs.Tab | undefined,
  linkUrl?: string,
  frameId = 0,
) {
  const s = await config(),
    page = http(tab?.url);
  if (!page || !allowed(page, s) || tab?.incognito || tab?.id === undefined) return [];
  const raw =
    mode === 'link'
      ? [linkUrl]
      : ((
          await chrome.scripting.executeScript({
            target: { tabId: tab.id, frameIds: [frameId] },
            func: scan,
            args: [mode === 'selection', 1000],
          })
        )[0]?.result ?? []);
  if (raw.length > 1000) throw Error('limit');
  const found = new Set<string>();
  for (const url of raw) {
    const valid = links([url], s)[0];
    if (valid) found.add(valid);
    if (found.size > limit) throw Error('limit');
  }
  return [...found];
}
chrome.contextMenus.onClicked.addListener((info, tab) =>
  event(async () => {
    if (!(await config()).enabled || !menu.some(([id]) => id === info.menuItemId)) return;
    const id = crypto.randomUUID();
    try {
      const frame = http(info.frameUrl);
      const urls =
        frame && !allowed(frame, await config())
          ? []
          : await collect(String(info.menuItemId), tab, info.linkUrl, info.frameId);
      await session.set({ review: { id, urls, time: Date.now() } });
    } catch {
      await session.set({ review: { id, urls: [], time: Date.now(), failed: true } });
    }
    await chrome.windows.create({
      url: chrome.runtime.getURL('index.html#' + id),
      type: 'popup',
      width: 420,
      height: 620,
    });
  }),
);
async function initialize() {
  await local.setAccessLevel({ accessLevel: 'TRUSTED_CONTEXTS' });
  await chrome.alarms.create('cleanup', { periodInMinutes: 1 });
  await menus();
  await mediaScripts();
  await keyScripts();
}
// The Alt+click watcher runs on every page while DKM integration is on.
async function keyScripts() {
  const on = (await config()).enabled;
  const present = (await chrome.scripting.getRegisteredContentScripts({ ids: ['dkm-keys'] }))
    .length;
  if (on && !present)
    await chrome.scripting.registerContentScripts([
      {
        id: 'dkm-keys',
        js: ['keys.js'],
        matches: ['http://*/*', 'https://*/*'],
        allFrames: true,
        runAt: 'document_start',
        persistAcrossSessions: true,
      },
    ]);
  if (!on && present) await chrome.scripting.unregisterContentScripts({ ids: ['dkm-keys'] });
}
chrome.runtime.onInstalled.addListener(() => event(initialize));
chrome.runtime.onStartup.addListener(() => event(initialize));
chrome.alarms.onAlarm.addListener((a) => {
  if (a.name === 'cleanup')
    event(async () => {
      const { review, result } = (await session.get(['review', 'result'])) as {
        review?: Review;
        result?: string;
      };
      if (review && Date.now() - review.time > 60000) await session.remove('review');
      const data = await state();
      await session.set(data);
      if (result === 'review' && !data.seen.length) await setStatus('browser');
    });
});
async function dispatch(m: Record<string, unknown>) {
  const s = await config();
  switch (m.op) {
    case 'settings': {
      const next = settings(m.value);
      await local.set({ settings: next });
      // Filter changes must not unlock already submitted URLs.
      await session.remove(['headers', 'seen', 'review']);
      await setStatus('idle');
      await menus();
      await mediaScripts();
      await keyScripts();
      return true;
    }
    case 'status': {
      const { seen } = await state();
      const active = [];
      if (s.enabled)
        for (const r of seen) {
          const item = await lookup(r.id);
          if (
            item &&
            candidate(item, s) &&
            matches(item, r.proof, Date.now()) &&
            (await granted(item.url))
          )
            active.push({ id: r.id, name: safeLabel(item.url) });
        }
      const connected = s.enabled && (await connectedToDesktop(request));
      return {
        settings: s,
        connected,
        active,
        pending: (await tickets()).map(({ id, time }) => ({ id, time })),
        result: (await session.get('result')).result ?? 'idle',
      };
    }
    case 'review': {
      const { review } = (await session.get('review')) as { review?: Review };
      if (!review || review.id !== m.id || Date.now() - review.time > 60000) throw Error('expired');
      await session.remove('review');
      if (review.failed) throw Error('scan');
      return links(review.urls, s);
    }
    case 'page':
    case 'selection':
      return collect(m.op, (await chrome.tabs.query({ active: true, currentWindow: true }))[0]);
    case 'capture':
      if (
        s.enabled &&
        Number.isSafeInteger(m.id) &&
        (await state()).seen.some((r) => r.id === m.id)
      )
        return capture(Number(m.id), true);
      break;
    case 'send':
    case 'browser': {
      const url = links([m.url], s)[0];
      if (!url) return 'filtered';
      return submit(url, undefined, m.op === 'browser');
    }
    case 'media': {
      // Called from the popup only after chrome.permissions.request succeeded.
      await local.set({ settings: { ...s, media: m.value === true } });
      await mediaScripts();
      return true;
    }
    case 'retry': {
      const t = (await tickets()).find((row) => row.id === m.id);
      if (!s.enabled || !t) return 'filtered';
      return settle(t, io);
    }
  }
  throw Error('invalid command');
}
chrome.runtime.onMessage.addListener((message, sender, reply) => {
  const tab = sender.tab?.id;
  if (
    sender.id === chrome.runtime.id &&
    tab !== undefined &&
    !sender.tab?.incognito &&
    message?.op === 'bypass'
  ) {
    void session.set({ bypass: Date.now() + bypassFor });
    return false;
  }
  if (
    sender.id === chrome.runtime.id &&
    tab !== undefined &&
    sender.frameId === 0 &&
    !sender.tab?.incognito &&
    message &&
    typeof message.op === 'string' &&
    message.op.startsWith('media')
  ) {
    // Native calls can take seconds; they must not hold the queue that
    // records candidates.
    void page(tab, message).then(
      (value) => reply({ value }),
      async (e: Error) => {
        const t = await words().catch(() => text('en'));
        const k = errorKeys[e.message];
        reply({ error: k ? t[k] : t.failed });
      },
    );
    return true;
  }
  if (
    sender.id !== chrome.runtime.id ||
    sender.url?.split('#')[0] !== chrome.runtime.getURL('index.html') ||
    !message ||
    typeof message.op !== 'string'
  )
    return false;
  void serial(() => dispatch(message)).then(
    (value) => reply({ value }),
    () => reply({ error: true }),
  );
  return true;
});

// ---- Media detection (opt-in, needs access to all sites) ----
const allSites = ['http://*/*', 'https://*/*'];
// The browser only runs the content script and webRequest events on sites
// the extension may access, so a user's per-site restriction still applies.
async function mediaOn() {
  const s = await config();
  return s.enabled && s.media;
}
async function mediaScripts() {
  const on = await mediaOn();
  const present = (await chrome.scripting.getRegisteredContentScripts({ ids: ['dkm-media'] }))
    .length;
  if (on && !present)
    await chrome.scripting.registerContentScripts([
      {
        id: 'dkm-media',
        js: ['content.js'],
        matches: allSites,
        runAt: 'document_idle',
        persistAcrossSessions: true,
      },
    ]);
  if (!on) {
    if (present) await chrome.scripting.unregisterContentScripts({ ids: ['dkm-media'] });
    await session.remove(['media', 'inspected']);
  }
}
chrome.permissions.onRemoved.addListener(() => event(mediaScripts));
type MediaTabs = Record<string, Candidate[]>;
const tabsMedia = async () => ((await session.get('media')).media ?? {}) as MediaTabs;
// Media updates use their own queue so a slow inspect never blocks capture.
let mediaQueue = Promise.resolve(),
  mediaDepth = 0;
function serialMedia<T>(action: () => Promise<T>) {
  if (mediaDepth >= 16) return Promise.reject(Error('busy'));
  mediaDepth++;
  const next = mediaQueue.then(action);
  mediaQueue = next
    .then(
      () => {},
      () => {},
    )
    .finally(() => {
      mediaDepth--;
    });
  return next;
}
chrome.webRequest.onHeadersReceived.addListener(
  (d): undefined => {
    if (d.tabId < 0 || d.method !== 'GET') return;
    const seen = mediaUrl(d.url);
    const type = (d.responseHeaders ?? []).find((h) => h.name.toLowerCase() === 'content-type');
    const kind = seen && classify(seen, type?.value ?? '', d.statusCode, d.type);
    if (!seen || !kind) return;
    const url = kind === 'track' ? trackUrl(seen) : seen;
    // Only the URL, its kind and the time are kept, per tab, in session storage.
    void serialMedia(async () => {
      if (!(await mediaOn()) || !allowed(new URL(url), await config())) return;
      const all = await tabsMedia();
      all[d.tabId] = rememberMedia(all[d.tabId] ?? [], { url, kind, time: Date.now() }, Date.now());
      await session.set({ media: all });
    })
      .then(async () => {
        if (kind !== 'hls') return;
        const info = await peek(url);
        if (!info) return;
        await serialMedia(async () => {
          const all = await tabsMedia();
          const c = all[d.tabId]?.find((x) => x.url === url);
          if (!c) return;
          Object.assign(c, info);
          await session.set({ media: all });
        });
      })
      .catch(() => {});
  },
  { urls: allSites, types: ['media', 'xmlhttprequest', 'other'] },
  ['responseHeaders'],
);
const forget = (tabId: number) =>
  void serialMedia(async () => {
    const all = await tabsMedia();
    if (all[tabId]) {
      delete all[tabId];
      await session.set({ media: all });
    }
    const { inspected } = (await session.get('inspected')) as {
      inspected?: Record<string, Inspected>;
    };
    if (inspected?.[tabId]) {
      delete inspected[tabId];
      await session.set({ inspected });
    }
  }).catch(() => {});
chrome.tabs.onRemoved.addListener(forget);
chrome.tabs.onUpdated.addListener((id, change) => {
  if (change.url) forget(id);
});
const label = (c: Candidate, t: Text) =>
  (c.variants
    ? 'HLS · ' + c.variants + ' ' + (c.variants === 1 ? t.quality : t.qualities)
    : { hls: t.hlsStream, dash: t.dashStream, direct: t.mediaFile, track: t.mediaFile }[c.kind]) +
  ' · ' +
  safeLabel(c.url);
// Read the start of an HLS playlist, without cookies, to learn whether it is
// a master. Failure just leaves the candidate as it is.
async function peek(url: string) {
  try {
    const r = await fetch(url, {
      credentials: 'omit',
      redirect: 'error',
      signal: AbortSignal.timeout(5000),
    });
    if (!r.ok || !r.body) return null;
    const reader = r.body.getReader();
    const parts: Uint8Array[] = [];
    let size = 0;
    while (size < peekLimit) {
      const { done, value } = await reader.read();
      if (done) break;
      parts.push(value);
      size += value.length;
    }
    await reader.cancel().catch(() => {});
    const bytes = new Uint8Array(Math.min(size, peekLimit));
    let at = 0;
    for (const p of parts) {
      const take = p.subarray(0, bytes.length - at);
      bytes.set(take, at);
      at += take.length;
      if (at >= bytes.length) break;
    }
    return hlsLinks(new TextDecoder().decode(bytes), url);
  } catch {
    return null;
  }
}
async function native(op: string, extra: object, ms: number) {
  const id = crypto.randomUUID();
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), ms);
  try {
    const r = (await request({ ...extra, v: 1, id, op }, controller.signal)) as Record<
      string,
      unknown
    > | null;
    if (!r || r.v !== 1 || r.id !== id) throw Error('timeout');
    if (r.status !== 'accepted') throw Error(typeof r.code === 'string' ? r.code : 'failed');
    return r;
  } finally {
    clearTimeout(timer);
    // Close the port: an open port keeps a dkm-native process alive.
    controller.abort();
  }
}
type Inspected = {
  key: string;
  options: ReturnType<typeof options>;
  time: number;
  /** Track URLs the options refer to, in the order the desktop numbered them. */
  tracks?: string[];
};
const tracksKey = 'tracks';
/** Native messages are limited to 64 KiB; leave room for the envelope. */
const frameBudget = 60000;
/** The cookie and referrer the browser itself would send for each file.
 * They go to the desktop only, which keeps them in memory. */
async function trackSpecs(tabId: number, urls: string[]) {
  const page = site((await chrome.tabs.get(tabId)).url);
  const referer = page ? page + '/' : undefined;
  const specs = await Promise.all(
    urls.map(async (url) => {
      const jar = await chrome.cookies.getAll({ url });
      const cookie = jar.map((c) => c.name + '=' + c.value).join('; ');
      return {
        url,
        ...(cookie && cookie.length <= 8192 ? { cookie } : {}),
        ...(referer ? { referer } : {}),
      };
    }),
  );
  // Drop the oldest files until the request fits in one message.
  while (specs.length > 1 && JSON.stringify(specs).length > frameBudget) specs.shift();
  return specs;
}
async function page(tabId: number, m: Record<string, unknown>) {
  if (!(await mediaOn())) throw Error('off');
  const list = ordered((await tabsMedia())[tabId] ?? []);
  const key = (c: Candidate) => digest(c.url).then((h) => h.slice(0, 16));
  const t = await words();
  // Script-fetched files are offered as one item: the desktop identifies
  // which are video, audio or both, and pairs them.
  const tracks = list
    .filter((c) => c.kind === 'track')
    .sort((a, b) => a.time - b.time)
    .map((c) => c.url);
  const files = list.filter((c) => c.kind !== 'track');
  if (m.op === 'mediaList')
    return {
      text: Object.fromEntries(panelKeys.map((k) => [k, t[k]])),
      items: [
        ...(await Promise.all(
          files.map(async (c) => ({ key: await key(c), kind: c.kind, label: label(c, t) })),
        )),
        ...(tracks.length
          ? [
              {
                key: tracksKey,
                kind: 'tracks',
                label: t.pageVideo + ' · ' + tracks.length + ' ' + t.files,
              },
            ]
          : []),
      ],
    };
  if (m.key === tracksKey) return pageTracks(tabId, m, tracks, t);
  // Content scripts name candidates by key; a page cannot supply its own URL.
  let found: Candidate | undefined;
  for (const c of files) if ((await key(c)) === m.key) found = c;
  if (!found) throw Error('unsupported');
  const { url } = found;
  if (m.op === 'mediaDirect') {
    await native('captureMedia', { url }, 8000);
    return t.sentTo + '.';
  }
  if (m.op === 'mediaInspect') {
    const r = await native('inspectMedia', { url }, 8000);
    const c = catalog(r.media);
    if (!c) throw Error('unsupported');
    const opts = options(c, t);
    await serialMedia(async () => {
      const { inspected } = (await session.get('inspected')) as {
        inspected?: Record<string, Inspected>;
      };
      await session.set({
        inspected: {
          ...inspected,
          [tabId]: { key: String(m.key), options: opts, time: Date.now() },
        },
      });
    });
    return opts.map((o, index) => ({ label: o.label, index }));
  }
  if (m.op === 'mediaAdd') {
    const inspected = (
      (await session.get('inspected')) as { inspected?: Record<string, Inspected> }
    ).inspected?.[tabId];
    if (!inspected || inspected.key !== m.key || Date.now() - inspected.time > 600000)
      throw Error('unsupported');
    const chosen = Number.isSafeInteger(m.index) ? inspected.options[m.index as number] : undefined;
    if (!chosen) throw Error('unsupported');
    const title =
      typeof m.title === 'string'
        ? m.title
            .replace(/\p{Cc}/gu, ' ')
            .trim()
            .slice(0, 200)
        : '';
    await native(
      'addMedia',
      {
        url,
        selection: {
          ...(chosen.video ? { video: chosen.video } : {}),
          ...(chosen.audio ? { audio: chosen.audio } : {}),
          audioOnly: !!chosen.audioOnly,
        },
        ...(title ? { title } : {}),
      },
      30000,
    );
    return t.sentTo + ': ' + chosen.label;
  }
  throw Error('unsupported');
}

const title = (v: unknown) =>
  typeof v === 'string'
    ? v
        .replace(/\p{Cc}/gu, ' ')
        .trim()
        .slice(0, 200)
    : '';
async function rememberInspected(tabId: number, entry: Inspected) {
  await serialMedia(async () => {
    const { inspected } = (await session.get('inspected')) as {
      inspected?: Record<string, Inspected>;
    };
    await session.set({ inspected: { ...inspected, [tabId]: entry } });
  });
}
async function pageTracks(tabId: number, m: Record<string, unknown>, urls: string[], t: Text) {
  if (!urls.length) throw Error('unsupported');
  if (m.op === 'mediaInspect') {
    const playing =
      typeof m.duration === 'number' && Number.isFinite(m.duration) && m.duration > 0
        ? m.duration
        : undefined;
    // Newest files first; older groups only while none matches the length
    // of the video being watched (a feed preloads others meanwhile).
    let specs: Awaited<ReturnType<typeof trackSpecs>> = [];
    let opts: ReturnType<typeof options> = [];
    for (const batch of trackBatches(urls).slice(0, 5)) {
      specs = await trackSpecs(tabId, batch);
      const r = await native('inspectMedia', { tracks: specs }, 15000);
      const c = catalog(r.media);
      if (!c || c.protocol !== 'tracks') continue;
      opts = options(c, t, playing);
      if (opts.length) break;
    }
    if (!opts.length) throw Error(playing === undefined ? 'unsupported' : 'notPlaying');
    // Only URLs are kept; cookies are read again when the user chooses.
    await rememberInspected(tabId, {
      key: tracksKey,
      options: opts,
      time: Date.now(),
      tracks: specs.map((s) => s.url),
    });
    return opts.map((o, index) => ({ label: o.label, index }));
  }
  if (m.op === 'mediaAdd') {
    const inspected = (
      (await session.get('inspected')) as { inspected?: Record<string, Inspected> }
    ).inspected?.[tabId];
    if (!inspected?.tracks || inspected.key !== tracksKey || Date.now() - inspected.time > 600000)
      throw Error('unsupported');
    const chosen = Number.isSafeInteger(m.index) ? inspected.options[m.index as number] : undefined;
    if (!chosen) throw Error('unsupported');
    const specs = await trackSpecs(tabId, inspected.tracks);
    // The desktop numbers tracks by position: the list must be unchanged.
    if (specs.length !== inspected.tracks.length) throw Error('unsupported');
    const name = title(m.title);
    await native(
      'addMedia',
      {
        tracks: specs,
        selection: {
          ...(chosen.video ? { video: chosen.video } : {}),
          ...(chosen.audio ? { audio: chosen.audio } : {}),
          audioOnly: !!chosen.audioOnly,
        },
        ...(name ? { title: name } : {}),
      },
      30000,
    );
    return t.sentTo + ': ' + chosen.label;
  }
  throw Error('unsupported');
}
