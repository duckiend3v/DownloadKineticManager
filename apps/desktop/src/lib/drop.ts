/** Most links taken from one drop; the import preview bounds rows too. */
export const MAX_DROPPED_LINKS = 1000;
/** Largest TXT or CSV file read from a drop (the backend checks it too). */
export const MAX_DROPPED_FILE = 4 * 1024 * 1024;

/** http(s) links in dropped text (text/uri-list or plain), in order, once each. */
export function linksFromText(text: string): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  for (const m of text.matchAll(/https?:\/\/[^\s"'<>]+/gi)) {
    if (out.length >= MAX_DROPPED_LINKS) break;
    let raw = m[0].replace(/[),.;\]]+$/, '');
    try {
      const u = new URL(raw);
      if (u.protocol !== 'http:' && u.protocol !== 'https:') continue;
      raw = u.href;
    } catch {
      continue;
    }
    if (!seen.has(raw)) {
      seen.add(raw);
      out.push(raw);
    }
  }
  return out;
}

export type DroppedList = { name: string; csv: boolean };

/** A dropped file DKM reads as a list: TXT or CSV within the size limit. */
export function listFile(name: string, size: number): DroppedList | null {
  const lower = name.toLowerCase();
  const csv = lower.endsWith('.csv');
  if (!csv && !lower.endsWith('.txt')) return null;
  if (size > MAX_DROPPED_FILE) return null;
  return { name, csv };
}
