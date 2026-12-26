export type Settings = {
  enabled: boolean;
  auto: boolean;
  extensions: string[];
  excluded: string[];
  minimum: number;
  /** Detect page media and show the floating button. On by default (ADR-021). */
  media: boolean;
  /** UI language; absent follows the browser. */
  lang?: 'en' | 'vi';
};
export const defaults: Settings = {
  enabled: true,
  auto: false,
  extensions: [],
  excluded: [],
  minimum: 0,
  media: true,
};
export const limit = 100;
export function http(value: unknown): URL | null {
  if (
    typeof value !== 'string' ||
    value.length > 4096 ||
    [...value].some((c) => c.charCodeAt(0) <= 32 || c === '\\') ||
    !/^https?:\/\//i.test(value)
  )
    return null;
  try {
    const u = new URL(value);
    if (u.username || u.password || u.href.length > 4096) return null;
    u.hash = '';
    return u;
  } catch {
    return null;
  }
}
function entries(values: unknown, domain: boolean) {
  if (!Array.isArray(values) || values.length > 100) throw Error('list');
  return [
    ...new Set(
      values.map((v: unknown) => {
        if (typeof v !== 'string') throw Error('list');
        const key = v.trim().toLowerCase().replace(/^\./, '');
        if (!domain) {
          if (!/^[a-z0-9][a-z0-9_+-]{0,23}(\.[a-z0-9_+-]{1,24})*$/.test(key) || key.length > 64)
            throw Error('extension');
          return key;
        }
        if (!key || key.length > 253 || /[/\\?#@:%,\s]/.test(key)) throw Error('domain');
        const host = http('https://' + key)?.hostname.replace(/\.$/, '');
        if (
          !host ||
          !host.split('.').every((x) => /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/.test(x))
        )
          throw Error('domain');
        return host;
      }),
    ),
  ];
}
export function settings(value: unknown): Settings {
  if (value === undefined) return { ...defaults };
  const s = value as Settings;
  if (
    !s ||
    typeof s.enabled !== 'boolean' ||
    typeof s.auto !== 'boolean' ||
    !Number.isSafeInteger(s.minimum) ||
    s.minimum < 0 ||
    (s.media !== undefined && typeof s.media !== 'boolean') ||
    (s.lang !== undefined && s.lang !== 'en' && s.lang !== 'vi')
  )
    throw Error('settings');
  return {
    enabled: s.enabled,
    auto: s.auto,
    minimum: s.minimum,
    media: s.media !== false,
    ...(s.lang ? { lang: s.lang } : {}),
    extensions: entries(s.extensions, false),
    excluded: entries(s.excluded, true),
  };
}
export function allowed(u: URL, s: Settings) {
  const h = u.hostname.replace(/\.$/, '');
  return s.enabled && !s.excluded.some((d) => h === d || h.endsWith('.' + d));
}
export function eligible(value: unknown, s: Settings, size = -1, name = '') {
  const u = http(value);
  if (!u || !allowed(u, s) || (size >= 0 && size < s.minimum)) return null;
  try {
    const file = (name || decodeURIComponent(u.pathname.split('/').pop()!)).toLowerCase();
    if (s.extensions.length && !s.extensions.some((ext) => file.endsWith('.' + ext))) return null;
    return u.href;
  } catch {
    return null;
  }
}
export function links(values: unknown, s: Settings) {
  if (!Array.isArray(values) || values.length > limit) throw Error('batch');
  return [...new Set(values.map((v) => eligible(v, s)).filter((v): v is string => !!v))];
}
export function site(value: unknown) {
  const u = http(value);
  return u ? u.protocol + '//' + u.hostname + '/*' : '';
}
export function safeLabel(url: string) {
  try {
    const { host, pathname } = new URL(url);
    return (host + '/' + (pathname.split('/').pop() || 'download').slice(0, 80)).replace(
      /[&<>"']/g,
      '_',
    );
  } catch {
    return 'download';
  }
}
export type Item = {
  id: number;
  url: string;
  finalUrl: string;
  filename: string;
  totalBytes: number;
  startTime: string;
  paused: boolean;
  danger: string;
  state: string;
  incognito: boolean;
  byExtensionId?: string;
  referrer: string;
  error?: string;
};
export function candidate(item: Item, s: Settings) {
  const u = http(item.url);
  if (
    !u ||
    u.search ||
    item.url !== item.finalUrl ||
    item.paused ||
    item.incognito ||
    item.byExtensionId ||
    item.danger !== 'safe' ||
    item.state !== 'in_progress' ||
    !Number.isSafeInteger(item.totalBytes) ||
    item.totalBytes <= 0
  )
    return null;
  if (item.referrer) {
    const ref = http(item.referrer);
    if (!ref || !allowed(ref, s) || ref.origin !== u.origin) return null;
  }
  const name = item.filename.split(/[\\/]/).pop();
  return eligible(item.url, s, item.totalBytes, name?.includes('.') ? name : '');
}
export type Proof = { time: number; size: number; tag: string };
export function evidence(
  method: string,
  status: number,
  headers: { name: string; value?: string }[],
  time: number,
): Proof | null {
  if (method !== 'GET' || status !== 200) return null;
  function one(name: string) {
    const list = headers.filter((h) => h.name.toLowerCase() === name);
    return list.length === 1 ? list[0]?.value : '';
  }
  const tag = one('etag'),
    size = Number(one('content-length'));
  if (
    !tag ||
    !/^"[\x21\x23-\x7e]{1,160}"$/.test(tag) ||
    !Number.isSafeInteger(size) ||
    size <= 0 ||
    !/^attachment(?:;|$)/i.test(one('content-disposition') ?? '') ||
    /^(?:text\/html|application\/xhtml\+xml)(?:;|$)/i.test(one('content-type') ?? '') ||
    headers.some((h) =>
      ['content-encoding', 'vary', 'www-authenticate', 'content-range'].includes(
        h.name.toLowerCase(),
      ),
    )
  )
    return null;
  return { tag, size, time };
}
export function matches(item: Item, p: Proof, now: number) {
  return (
    p.size === item.totalBytes &&
    Math.abs(Date.parse(item.startTime) - p.time) < 2500 &&
    now >= p.time &&
    now - p.time < 20000
  );
}
