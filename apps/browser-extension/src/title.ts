// Choose a file name for page media from what the page shows about the
// video, not from site-specific data: the Media Session title, the longest
// caption-like text around the playing element, then document metadata.

/** Trailing links that truncated captions show. */
const more = /(?:\s*(?:…|\.\.\.))?\s*(?:see more|xem thêm|more|thêm)\s*$/i;
/** Lines that are counters, times or UI words rather than a caption. */
const noise =
  /^(?:[\d.,]+\s*[kmb]?|\d{1,2}:\d{2}(?::\d{2})?(?:\s*\/\s*\d{1,2}:\d{2}(?::\d{2})?)?|follow|following|theo dõi|like|share|comment|reply|thích|chia sẻ|bình luận|phản hồi)$/i;

export function clean(text: string): string {
  return text
    .replace(/\p{Cc}/gu, ' ')
    .replace(/\s+/g, ' ')
    .replace(more, '')
    .replace(/^\(\d+\+?\)\s*/, '')
    .trim()
    .slice(0, 150)
    .trim();
}

/** The most caption-like line of a block of visible text. A line that was
 * truncated with "see more" or carries hashtags is a caption; otherwise the
 * longest line wins. */
export function caption(text: string): string {
  let best = '',
    bestScore = -1;
  for (const raw of text.split(/\n+/)) {
    const line = clean(raw);
    if (line.length < 8 || noise.test(line) || !/\p{L}/u.test(line)) continue;
    const marked = more.test(raw.trim()) || /(?:^|\s)#\p{L}/u.test(line);
    const score = (marked ? 10000 : 0) + line.length;
    if (score > bestScore) {
      best = line;
      bestScore = score;
    }
  }
  return best;
}

/** Remove a " | Site" or " - Site" suffix and reject bare site names. */
export function pageTitle(title: string, host: string): string {
  const site = host
    .replace(/^www\.|^web\.|^m\./, '')
    .split('.')[0]!
    .toLowerCase();
  let t = clean(title);
  const parts = t.split(/\s+[|•·–—-]\s+/);
  if (parts.length > 1 && parts.at(-1)!.toLowerCase().includes(site))
    t = parts.slice(0, -1).join(' - ');
  return t.toLowerCase() === site || t.length < 2 ? '' : t;
}

/** First usable name, in order of preference. */
export function choose(candidates: (string | undefined | null)[]): string {
  for (const c of candidates) {
    const t = c ? clean(c) : '';
    if (t.length >= 2) return t;
  }
  return '';
}

/** Last resort when the page names nothing: the site and the time, so two
 * videos of one site do not share a name like "www.facebook.com". */
export function fallbackName(host: string, at: Date): string {
  const site = host.replace(/^(?:www|web|m)\./, '').split('.')[0] || 'video';
  const p = (n: number) => String(n).padStart(2, '0');
  return `${site} ${at.getFullYear()}-${p(at.getMonth() + 1)}-${p(at.getDate())} ${p(at.getHours())}-${p(at.getMinutes())}-${p(at.getSeconds())}`;
}
