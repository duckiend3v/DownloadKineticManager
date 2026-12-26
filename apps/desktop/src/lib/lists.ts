import type { Category, HeaderSetting } from './ipcParsers.ts';

/** "Name: value" lines to headers. Returns the 1-based line of a bad entry. */
export function parseHeaderLines(text: string): HeaderSetting[] | { badLine: number } {
  const out: HeaderSetting[] = [];
  const lines = text.split(/\r?\n/);
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i]!.trim();
    if (!line) continue;
    const at = line.indexOf(':');
    if (at <= 0) return { badLine: i + 1 };
    out.push({ name: line.slice(0, at).trim(), value: line.slice(at + 1).trim() });
  }
  return out;
}

export function formatHeaderLines(headers: HeaderSetting[]): string {
  return headers.map((h) => `${h.name}: ${h.value}`).join('\n');
}

/** "Name | folder | ext ext ext" lines to categories. */
export function parseCategoryLines(text: string): Category[] | { badLine: number } {
  const out: Category[] = [];
  const lines = text.split(/\r?\n/);
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i]!.trim();
    if (!line) continue;
    const parts = line.split('|').map((p) => p.trim());
    if (parts.length !== 3 || !parts[0] || !parts[1] || !parts[2]) return { badLine: i + 1 };
    out.push({
      name: parts[0],
      folder: parts[1],
      extensions: parts[2]
        .split(/[\s,]+/)
        .map((e) => e.replace(/^\./, '').toLowerCase())
        .filter(Boolean),
    });
  }
  return out;
}

export function formatCategoryLines(categories: Category[]): string {
  return categories.map((c) => `${c.name} | ${c.folder} | ${c.extensions.join(' ')}`).join('\n');
}

/** Extensions that run code when opened; the backend enforces the same rule. */
const EXECUTABLE = new Set(
  'exe msi msix msixbundle appx appxbundle bat cmd com scr pif cpl ps1 psm1 vbs vbe js jse wsf wsh hta jar lnk reg inf application gadget msc msp scf url library-ms settingcontent-ms'.split(
    ' ',
  ),
);
export function isExecutableName(name: string): boolean {
  const dot = name.lastIndexOf('.');
  return dot > 0 && EXECUTABLE.has(name.slice(dot + 1).toLowerCase());
}

/** '' (none), or a checksum the backend accepts: `[md5|sha1|sha256|sha512:]hex`. */
export function normalizeChecksum(raw: string): string | null {
  const v = raw.trim();
  if (!v) return '';
  const m = /^(?:(md5|sha-?1|sha-?256|sha-?512)\s*:\s*)?([0-9a-f]+)$/i.exec(v);
  if (!m) return null;
  const hex = m[2]!.toLowerCase();
  const lens: Record<string, number> = { md5: 32, sha1: 40, sha256: 64, sha512: 128 };
  const alg = m[1]?.toLowerCase().replace('-', '');
  if (alg ? lens[alg] !== hex.length : !Object.values(lens).includes(hex.length)) return null;
  return alg ? `${alg}:${hex}` : hex;
}
