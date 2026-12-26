import './popup.css';
import { safeLabel as label, links, settings, site, type Settings } from './policy.ts';
import type { Result } from './handoff.ts';
const el = (id: string) => document.getElementById(id)!;
const input = (id: string) => el(id) as HTMLInputElement;
const button = (id: string) => el(id) as HTMLButtonElement;
const controls = el('controls') as HTMLFieldSetElement;
const messages: Record<Result | 'idle' | 'review', string> = {
  idle: 'The browser keeps downloads until DKM accepts them.',
  review: 'An eligible browser download is available below.',
  sent: 'Accepted by DKM.',
  started: 'Started in the browser.',
  browser: 'Browser fallback. Existing downloads continue. For new links, choose Use browser.',
  filtered: 'No eligible direct links. Check your filters and page permissions.',
  duplicate: 'Already submitted or awaiting confirmation.',
  busy: 'Could not complete the request. Check DKM before trying again.',
  pending: 'Confirmation unresolved. Check the existing transfer before starting another.',
};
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
    note(messages.busy);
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
  const granted = ((await chrome.permissions.getAll()).origins ?? []).filter(
    (p) => !wildcard.includes(p),
  );
  const allowed = !!origin && (await chrome.permissions.contains({ origins: [origin] }));
  const review = !!location.hash;
  button('allow').disabled = review || !origin || allowed;
  button('allow').textContent =
    review || !origin
      ? 'Open the toolbar popup on a website'
      : allowed
        ? 'Site allowed'
        : 'Allow ' + new URL(origin).hostname;
  el('grants').replaceChildren();
  for (const pattern of granted)
    add('grants', 'Remove ' + pattern, async () => {
      await chrome.permissions.remove({ origins: [pattern] });
      await grants();
    });
}
type Status = {
  settings: Settings;
  connected: boolean;
  active: { id: number; name: string }[];
  pending: { id: string; time: number }[];
  result: keyof typeof messages;
};
async function refresh() {
  const status = await call<Status>('status');
  config = status.settings;
  online = status.connected;
  const state = el('status');
  state.dataset.online = String(online);
  state.textContent = !config.enabled
    ? 'Disabled'
    : online
      ? 'Desktop connected'
      : 'Desktop offline';
  note(
    !config.enabled
      ? 'Integration is disabled.'
      : status.pending.length
        ? messages.pending
        : messages[status.result],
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
        'Retry handoff · ' + new Date(t.time).toLocaleString() + ' · ' + t.id.slice(0, 8),
        async () => {
          const result = await call<Result>('retry', { id: t.id });
          await refresh();
          note(messages[result]);
        },
      );
    }
  el('active').replaceChildren();
  for (const row of status.active)
    add('active', 'Transfer ' + row.name, async () => {
      const result = await call<Result>('capture', { id: row.id });
      await refresh();
      note(messages[result]);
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
    note(messages.filtered);
    return;
  }
  el('count').textContent = urls.length + ' eligible';
  for (const url of urls) {
    const row = document.createElement('label'),
      box = document.createElement('input');
    box.type = 'checkbox';
    box.checked = true;
    box.value = url;
    row.append(
      box,
      document.createTextNode(label(url) + (new URL(url).search ? ' · browser only' : '')),
    );
    list.append(row);
  }
  note(online ? 'Review the destinations before sending.' : messages.browser);
}
async function send(op: 'send' | 'browser') {
  const rows = Array.from(el('items').querySelectorAll<HTMLInputElement>('input:checked'));
  if (!rows.length) {
    note('Select a link first.');
    return;
  }
  let done = 0;
  for (const row of rows) {
    const result = await call<Result>(op, { url: row.value });
    if (result !== 'sent' && result !== 'started') {
      note(done + ' / ' + rows.length + ' · ' + messages[result]);
      if (result === 'pending') {
        await refresh();
        row.closest('label')?.remove();
      }
      return;
    }
    row.closest('label')?.remove();
    done++;
    note(done + ' / ' + rows.length + ' · ' + messages[result]);
    el('count').textContent = el('items').childElementCount + ' remaining';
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
      note('Site access is restricted in the browser. Media detection stays off.');
      return;
    }
    await call('media', { value: on });
    config = { ...config, media: on };
    note(on ? 'Media detection on. Reload pages to show the button.' : 'Media detection off.');
  });
action('allow', async () => {
  if (await chrome.permissions.request({ origins: [origin] })) {
    await grants();
    note('Site permission granted.');
  } else note('Site permission denied. Downloads stay in the browser.');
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
      note('Enter valid extensions, host names without paths, and a whole size.');
      return;
    }
    await save(next);
    note('Filters saved.');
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
      note('Cannot scan this page. Select up to 100 links on a regular website.');
    }
  });
action('send', () => send('send'));
action('browser', () => send('browser'));
action('clear', async () => {
  el('items').replaceChildren();
  el('review').hidden = true;
  input('url').value = '';
  note(messages.idle);
});
el('version').textContent = 'DKM Browser Integration · v' + chrome.runtime.getManifest().version;
void run(async () => {
  origin = site((await chrome.tabs.query({ currentWindow: true, active: true }))[0]?.url);
  await refresh();
  if (location.hash && config.enabled) {
    try {
      show(await call<string[]>('review', { id: location.hash.slice(1) }));
    } catch {
      note('Review expired or page unavailable. Select up to 100 links again.');
    }
  }
});
