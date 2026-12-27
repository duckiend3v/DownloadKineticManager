// Media candidate rules shared by the worker and tests. Only response
// metadata of media-like requests is examined; nothing else is stored.
/** `track`: a whole video or audio file that a player fetched by script. */
export type MediaKind = 'hls' | 'dash' | 'direct' | 'track';
export type Candidate = {
  url: string;
  kind: MediaKind;
  time: number;
  /** For an HLS master: its number of video variants. */
  variants?: number;
  /** For an HLS master: the playlists it references, to hide them. */
  children?: string[];
};
/** Bytes of a playlist read to tell a master from a media playlist. */
export const peekLimit = 256 * 1024;
// Feeds preload many videos; enough room that the playing one stays.
export const perTab = 40;
export const maxAge = 30 * 60 * 1000;

/** Like `http` in policy.ts, but a query is kept: CDNs sign media URLs. */
export function mediaUrl(value: unknown): string | null {
  if (
    typeof value !== 'string' ||
    value.length > 8192 ||
    [...value].some((c) => c.charCodeAt(0) <= 32 || c === '\\') ||
    !/^https?:\/\//i.test(value)
  )
    return null;
  try {
    const u = new URL(value);
    if (u.username || u.password) return null;
    u.hash = '';
    return u.href.length <= 8192 ? u.href : null;
  } catch {
    return null;
  }
}

const hlsTypes = /^(?:application\/(?:vnd\.apple\.mpegurl|x-mpegurl)|audio\/(?:x-)?mpegurl)$/;
const dashTypes = /^application\/dash\+xml$/;
// Byte streams that DKM can save as a file. MP2T is excluded: those are
// segments of a playlist, not a complete recording.
const directTypes =
  /^(?:video\/(?:mp4|webm|ogg|quicktime|x-matroska)|audio\/(?:mp4|mpeg|ogg|webm|aac|flac|wav|x-m4a))$/;

/** `kind` is the webRequest resource type. A file a media element loads
 * itself is `direct`. MediaSource players fetch whole files by script, in
 * byte ranges, often one per video and audio track: those are `track`, which
 * the desktop identifies and pairs before offering them. */
export function classify(
  url: string,
  contentType: string,
  status: number,
  kind = 'media',
): MediaKind | null {
  if (status !== 200 && status !== 206) return null;
  const type = contentType.split(';')[0]!.trim().toLowerCase();
  const path = new URL(url).pathname.toLowerCase();
  if (
    hlsTypes.test(type) ||
    (path.endsWith('.m3u8') && /^(?:|text\/plain|application\/octet-stream)$/.test(type))
  )
    return 'hls';
  if (
    dashTypes.test(type) ||
    (path.endsWith('.mpd') &&
      /^(?:|text\/xml|application\/xml|application\/octet-stream)$/.test(type))
  )
    return 'dash';
  // Fragmented-MP4 segments of a stream are not whole files.
  // Fragmented-MP4 segments of a stream are not whole files.
  if (!directTypes.test(type) || /\.(?:m4s|ts|cmfv|cmfa)$/.test(path)) return null;
  return kind === 'media' ? 'direct' : 'track';
}

/** Query parameters some CDNs use to address a byte range of one file. */
const rangeParams = ['bytestart', 'byteend', 'range'];
/** The whole file behind a ranged request, so its chunks count once. */
export function trackUrl(url: string): string {
  const u = new URL(url);
  for (const p of rangeParams) u.searchParams.delete(p);
  return u.href;
}
export const maxTracks = 8;
/** Script-fetched files in groups the desktop can inspect at once,
 * newest first: the video being watched is usually fetched last. */
export function trackBatches(urls: string[], size = maxTracks): string[][] {
  const out: string[][] = [];
  for (let end = urls.length; end > 0; end -= size)
    out.push(urls.slice(Math.max(0, end - size), end));
  return out;
}

/** Add a candidate, newest last, dropping stale and duplicate entries. */
export function rememberMedia(list: Candidate[], next: Candidate, now: number): Candidate[] {
  const old = list.find((c) => c.url === next.url);
  const kept = list.filter((c) => c.url !== next.url && now - c.time < maxAge);
  // A re-fetched master keeps what was learned about it.
  return [...kept, { ...old, ...next }].slice(-perTab);
}

/** Read an HLS playlist: a master lists the playlists it references. */
export function hlsLinks(
  text: string,
  base: string,
): { variants: number; children: string[] } | null {
  if (!text.startsWith('#EXTM3U')) return null;
  const lines = text.split(/\r?\n/).map((l) => l.trim());
  const children = new Set<string>();
  let variants = 0;
  const add = (ref: string) => {
    const u = mediaUrl(new URL(ref, base).href);
    if (u) children.add(u);
  };
  try {
    lines.forEach((line, i) => {
      if (line.startsWith('#EXT-X-STREAM-INF')) {
        const next = lines.slice(i + 1).find((l) => l && !l.startsWith('#'));
        if (next) {
          variants++;
          add(next);
        }
      } else if (/^#EXT-X-(?:MEDIA|I-FRAME-STREAM-INF):/.test(line)) {
        const uri = /URI="([^"]+)"/.exec(line)?.[1];
        if (uri) add(uri);
      }
    });
  } catch {
    return null;
  }
  return variants ? { variants, children: [...children].slice(0, 256) } : null;
}

/** Hide playlists a known master references: inspect finds them again.
 * Show manifests first, then direct files. */
export function ordered(list: Candidate[]): Candidate[] {
  const hidden = new Set(list.flatMap((c) => c.children ?? []));
  // With a manifest, script-fetched files are its segments, not recordings.
  const manifest = list.some((c) => c.kind === 'hls' || c.kind === 'dash');
  const rank = { hls: 0, dash: 0, direct: 1, track: 2 };
  return list
    .filter((c) => !hidden.has(c.url) && !(manifest && c.kind === 'track'))
    .sort((a, b) => rank[a.kind] - rank[b.kind] || b.time - a.time);
}

export type Choice = {
  id: string;
  kind: 'muxed' | 'video' | 'audio';
  bandwidth?: number;
  width?: number;
  height?: number;
  codecs?: string;
  language?: string;
  name?: string;
  audioGroup?: string;
  group?: string;
  /** Seconds; page tracks only. */
  duration?: number;
};
export type Catalog = {
  protocol: 'hls' | 'dash' | 'tracks';
  duration?: number;
  choices: Choice[];
};
const str = (v: unknown, max = 200) => typeof v === 'string' && v.length <= max;
const num = (v: unknown) =>
  v === undefined || v === null || (Number.isSafeInteger(v) && (v as number) >= 0);
const opt = (v: unknown) => v === undefined || v === null || str(v);

/** Accept only a well-formed inspect reply. */
export function catalog(value: unknown): Catalog | null {
  const c = value as Catalog | null;
  if (
    !c ||
    typeof c !== 'object' ||
    !['hls', 'dash', 'tracks'].includes(c.protocol) ||
    !Array.isArray(c.choices) ||
    c.choices.length > 48
  )
    return null;
  for (const x of c.choices as unknown[]) {
    const o = x as Record<string, unknown>;
    if (
      !o ||
      !str(o.id, 8) ||
      !/^[a-z0-9]{1,8}$/.test(o.id as string) ||
      !['muxed', 'video', 'audio'].includes(o.kind as string) ||
      ![o.bandwidth, o.width, o.height].every(num) ||
      ![o.codecs, o.language, o.name, o.audioGroup, o.group].every(opt) ||
      !(
        o.duration === undefined ||
        (typeof o.duration === 'number' && o.duration >= 0 && o.duration < 1e7)
      )
    )
      return null;
  }
  return c;
}

export type Option = { label: string; video?: string; audio?: string; audioOnly?: boolean };

/** Offer each video quality with its default audio, plus audio-only. */
export type Words = { video: string; videoOnly: string; audioOnly: string };
const english: Words = { video: 'Video', videoOnly: 'Video only', audioOnly: 'Audio only' };
const clock = (s?: number) =>
  s === undefined
    ? ''
    : ' · ' + Math.floor(s / 60) + ':' + String(Math.round(s % 60) % 60).padStart(2, '0');
/** `playing`: duration of the video the button belongs to. A page may have
 * fetched files of several videos (a feed preloads the next ones): when
 * that length is known, only files of that length are offered, and none
 * when no file matches, so another video is never sent by mistake. */
export function options(c: Catalog, w: Words = english, playing?: number): Option[] {
  const near = (x: Choice) =>
    playing !== undefined && x.duration !== undefined && Math.abs(x.duration - playing) <= 1.5
      ? 0
      : 1;
  const timed = c.protocol === 'tracks' && playing !== undefined;
  const pool = timed ? c.choices.filter((x) => near(x) === 0) : c.choices;
  if (timed && !pool.some((x) => x.kind !== 'audio')) return [];
  c = { ...c, choices: pool };
  const audio = c.choices
    .filter((x) => x.kind === 'audio')
    .sort((a, b) => near(a) - near(b) || (b.bandwidth ?? 0) - (a.bandwidth ?? 0));
  const bestAudio = audio[0];
  const visual = c.choices
    .filter((x) => x.kind !== 'audio')
    .sort(
      (a, b) =>
        near(a) - near(b) ||
        (b.height ?? 0) - (a.height ?? 0) ||
        (b.bandwidth ?? 0) - (a.bandwidth ?? 0),
    );
  const rate = (b?: number) => (b ? ' · ' + Math.round(b / 1000) + ' kbps' : '');
  // Mark what matches the playing video, so the right one is obvious.
  const mark = (x: Choice) => (playing !== undefined && near(x) === 0 ? '▶ ' : '');
  const out: Option[] = visual.map((v) => ({
    label:
      mark(v) +
      (v.height ? v.height + 'p' : v.kind === 'muxed' ? w.video : w.videoOnly) +
      rate(v.bandwidth) +
      clock(v.duration),
    video: v.id,
    // HLS picks the group's default rendition and the desktop pairs page
    // tracks by duration; DASH needs one named.
    audio: c.protocol === 'dash' && v.kind === 'video' && bestAudio ? bestAudio.id : undefined,
  }));
  if (bestAudio)
    out.push({
      label: mark(bestAudio) + w.audioOnly + rate(bestAudio.bandwidth) + clock(bestAudio.duration),
      audio: bestAudio.id,
    });
  else {
    const muxed = visual.find(
      (v) =>
        v.kind === 'muxed' && v.codecs && /mp4a|aac|mp3|opus|vorbis|ac-?3|ec-?3/.test(v.codecs),
    );
    if (muxed) out.push({ label: w.audioOnly, video: muxed.id, audioOnly: true });
  }
  return out;
}
