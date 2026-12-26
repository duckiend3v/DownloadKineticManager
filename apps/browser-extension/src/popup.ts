import './popup.css';
import { safeLabel as label, links, settings, site, type Settings } from './policy.ts';
import type { Result } from './handoff.ts';
import { resolveLang, text, type Lang, type Text } from './i18n.ts';
const el = (id: string) => document.getElementById(id)!;
const input = (id: string) => el(id) as HTMLInputElement;
const button = (id: string) => el(id) as HTMLButtonElement;
const controls = el('controls') as HTMLFieldSetElement;
let lang: Lang = resolveLang(undefined, navigator.language);
let T: Text = text(lang);
const messages = (): Record<Result | 'idle' | 'review', string> => ({
  idle: T.idle,
  review: T.reviewReady,
  sent: T.sent,
  started: T.started,
  browser: T.browser,
  filtered: T.filtered,
  duplicate: T.duplicate,
  busy: T.busy,
  pending: T.pending,
});
/** Apply the chosen language to the static popup text. */
function localize() {
  document.documentElement.lang = lang;
  for (const node of Array.from(document.querySelectorAll<HTMLElement>('[data-i18n]')))
    node.textContent = T[node.dataset.i18n as keyof Text];
  for (const node of Array.from(document.querySelectorAll<HTMLElement>('[data-i18n-title]'))) {
    const value = T[node.dataset.i18nTitle as keyof Text];
    node.title = value;
    node.setAttribute('aria-label', value);
  }
  (el('lang') as HTMLSelectElement).value = lang;
  el('version').textContent = T.footer + ' · v' + chrome.runtime.getManifest().version;
}
function note(value: string) {
  el('result').textContent = value;
}
async function call<T>(op: string, fields: object = {}): Promise<T> {
  const response = await chrome.runtime.sendMessage({ op, ...fields });
  if (!response || response.error) throw Error('request');
  return response.value;
}
let config: Settings;
let online = false;
let origin = '';
let busy = false;
function action(id: string, fn: () => Promise<void>, event = 'click') {
  el(id).addEventListener(event, (e) => {
    e.preventDefault();
    void run(fn);
  });
}
async function run(fn: () => Promise<void>) {
  if (busy) return;
  busy = true;
  try {
    await fn();
  } catch {
    note(messages().busy);
  } finally {
    busy = false;
  }
}
function add(parent: string, text: string, fn: () => Promise<void>) {
  const item = document.createElement('button');
  item.textContent = text;
  item.onclick = () => void run(fn);
  el(parent).append(item);
}
async function grants() {
  const wildcard = ['http://*/*', 'https://*/*'];
  // Install-time access covers every site unless the user restricted it in
  // the browser; only extra per-site grants can be removed here.
  const all = (await chrome.permissions.getAll()).origins ?? [];
  // A site grant inside install-time access cannot be removed (the browser
  // refuses), so list only grants that are not already covered.
  const granted = all.filter(
    (p) =>
      !wildcard.includes(p) &&
      !wildcard.some((w) => all.includes(w) && p.startsWith(w.split('*')[0]!)),
  );
  const allowed = !!origin && (await chrome.permissions.contains({ origins: [origin] }));
  const review = !!location.hash;
  button('allow').disabled = review || !origin || allowed;
  button('allow').textContent =
    review || !origin
      ? T.openOnSite
      : allowed
        ? T.siteAllowed
        : T.allow + ' ' + new URL(origin).hostname;
  el('grants').replaceChildren();
  for (const pattern of granted)
    add('grants', T.remove + ' ' + pattern, async () => {
      await chrome.permissions.remove({ origins: [pattern] });
      await grants();
    });
}
type Status = {
  settings: Settings;
  connected: boolean;
  active: { id: number; name: string }[];
  pending: { id: string; time: number }[];
  result: keyof ReturnType<typeof messages>;
};
async function refresh() {
  const status = await call<Status>('status');
  config = status.settings;
  lang = resolveLang(config.lang, navigator.language);
  T = text(lang);
  localize();
  online = status.connected;
  const state = el('status');
  state.dataset.online = String(online);
  state.textContent = !config.enabled ? T.disabled : online ? T.connected : T.offline;
  note(
    !config.enabled
      ? T.integrationOff
      : status.pending.length
        ? messages().pending
        : messages()[status.result],
  );
  input('enabled').checked = config.enabled;
  input('enabled').disabled = false;
  controls.disabled = !config.enabled;
  input('auto').checked = config.auto;
  input('media').checked = config.media;
  input('extensions').value = config.extensions.join(', ');
  input('excluded').value = config.excluded.join(', ');
  input('minimum').value = String(config.minimum / 1024);
  button('send').disabled = !online;
  el('pending').replaceChildren();
  if (config.enabled)
    for (const t of status.pending) {
      add(
        'pending',
        T.retry + ' · ' + new Date(t.time).toLocaleString() + ' · ' + t.id.slice(0, 8),
        async () => {
          const result = await call<Result>('retry', { id: t.id });
          await refresh();
          note(messages()[result]);
        },
      );
    }
  el('active').replaceChildren();
  for (const row of status.active)
    add('active', T.transfer + ' ' + row.name, async () => {
      const result = await call<Result>('capture', { id: row.id });
      await refresh();
      note(messages()[result]);
    });
  await grants();
}
async function save(value: Settings) {
  await call('settings', { value });
  el('review').hidden = true;
  await refresh();
}
function show(values: string[]) {
  const urls = links(values, config);
  const list = el('items');
  list.replaceChildren();
  el('review').hidden = !urls.length;
  if (!urls.length) {
    note(messages().filtered);
    return;
  }
  el('count').textContent = urls.length + ' ' + T.eligible;
  for (const url of urls) {
    const row = document.createElement('label'),
      box = document.createElement('input');
    box.type = 'checkbox';
    box.checked = true;
    box.value = url;
    row.append(
      box,
      document.createTextNode(label(url) + (new URL(url).search ? ' · ' + T.browserOnly : '')),
    );
    list.append(row);
  }
  note(online ? T.reviewDest : messages().browser);
}
async function send(op: 'send' | 'browser') {
  const rows = Array.from(el('items').querySelectorAll<HTMLInputElement>('input:checked'));
  if (!rows.length) {
    note(T.selectFirst);
    return;
  }
  let done = 0;
  for (const row of rows) {
    const result = await call<Result>(op, { url: row.value });
    if (result !== 'sent' && result !== 'started') {
      note(done + ' / ' + rows.length + ' · ' + messages()[result]);
      if (result === 'pending') {
        await refresh();
        row.closest('label')?.remove();
      }
      return;
    }
    row.closest('label')?.remove();
    done++;
    note(done + ' / ' + rows.length + ' · ' + messages()[result]);
    el('count').textContent = el('items').childElementCount + ' ' + T.remaining;
  }
  el('review').hidden = !el('items').childElementCount;
}
action('refresh', refresh);
for (const field of ['enabled', 'auto'])
  input(field).onchange = () => void run(() => save({ ...config, [field]: input(field).checked }));
input('media').onchange = () =>
  void run(async () => {
    const on = input('media').checked;
    // Normally already granted at install; this asks again only if the user
    // restricted site access in the browser. It must stay inside the click.
    if (on && !(await chrome.permissions.request({ origins: ['http://*/*', 'https://*/*'] }))) {
      input('media').checked = false;
      note(T.restricted);
      return;
    }
    await call('media', { value: on });
    config = { ...config, media: on };
    note(on ? T.mediaOn : T.mediaOff);
  });
action('allow', async () => {
  if (await chrome.permissions.request({ origins: [origin] })) {
    await grants();
    note(T.granted);
  } else note(T.denied);
});
action(
  'filters',
  async () => {
    const split = (id: string) =>
      input(id)
        .value.split(/[,\s]+/)
        .filter(Boolean);
    let next: Settings;
    try {
      next = settings({
        ...config,
        extensions: split('extensions'),
        excluded: split('excluded'),
        minimum: Number(input('minimum').value) * 1024,
      });
    } catch {
      note(T.badFilters);
      return;
    }
    await save(next);
    note(T.filtersSaved);
  },
  'submit',
);
action(
  'manual',
  async () => {
    show([input('url').value]);
    input('url').value = '';
  },
  'submit',
);
for (const mode of ['selection', 'page'])
  action(mode, async () => {
    try {
      show(await call<string[]>(mode));
    } catch {
      note(T.cannotScan);
    }
  });
action('send', () => send('send'));
action('browser', () => send('browser'));
action('clear', async () => {
  el('items').replaceChildren();
  el('review').hidden = true;
  input('url').value = '';
  note(messages().idle);
});
localize();
(el('lang') as HTMLSelectElement).onchange = () =>
  void run(async () => {
    const value = (el('lang') as HTMLSelectElement).value === 'vi' ? 'vi' : 'en';
    await save({ ...config, lang: value });
  });
void run(async () => {
  origin = site((await chrome.tabs.query({ currentWindow: true, active: true }))[0]?.url);
  await refresh();
  if (location.hash && config.enabled) {
    try {
      show(await call<string[]>('review', { id: location.hash.slice(1) }));
    } catch {
      note(T.reviewExpired);
    }
  }
});
