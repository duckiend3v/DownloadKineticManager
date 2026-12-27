// Collect release assets, write latest.json for the Tauri updater and
// SHA256SUMS for every asset. Signs nothing: the .sig files come from
// `tauri build` with TAURI_SIGNING_PRIVATE_KEY set.
//
// Usage: node scripts/release-assets.mjs <bundle dir> <out dir> <tag> <repo>
//   bundle dir  target/release/bundle
//   out dir     an empty folder; extra assets (zips, reports) may already be there
//   tag         v1.2.3, must match the app version
//   repo        owner/name on GitHub, for download URLs
import { createHash } from 'node:crypto';
import {
  copyFileSync,
  existsSync,
  readdirSync,
  readFileSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { basename, join } from 'node:path';
import process from 'node:process';

export function assetName(file) {
  // GitHub replaces spaces in asset names; make the names predictable.
  return basename(file)
    .replace(/\s+-\s+/g, '.')
    .replace(/[^A-Za-z0-9._-]+/g, '.')
    .replace(/\.{2,}/g, '.');
}

export function manifest({ version, notes, pubDate, platforms }) {
  if (!/^\d+\.\d+\.\d+$/.test(version)) throw new Error(`bad version ${version}`);
  for (const [key, p] of Object.entries(platforms)) {
    if (!/^windows-x86_64-nsis$/.test(key)) throw new Error(`bad platform ${key}`);
    if (!p.url.startsWith('https://')) throw new Error(`${key} url must be https`);
    if (!p.signature) throw new Error(`${key} has no signature`);
  }
  return { version, notes, pub_date: pubDate, platforms };
}

export function sha256sums(dir) {
  return readdirSync(dir)
    .filter((f) => f !== 'SHA256SUMS' && statSync(join(dir, f)).isFile())
    .sort()
    .map(
      (f) =>
        `${createHash('sha256')
          .update(readFileSync(join(dir, f)))
          .digest('hex')}  ${f}`,
    )
    .join('\n')
    .concat('\n');
}

function main([bundle, out, tag, repo]) {
  if (!bundle || !out || !tag || !repo)
    throw new Error('usage: release-assets.mjs <bundle> <out> <tag> <repo>');
  const version = tag.replace(/^v/, '');
  const pick = (sub, ext) => {
    const dir = join(bundle, sub);
    const files = readdirSync(dir).filter((f) => f.endsWith(ext) && f.includes(`_${version}_`));
    if (files.length !== 1)
      throw new Error(`expected one ${ext} for ${version} in ${dir}, found ${files.length}`);
    return join(dir, files[0]);
  };
  // NSIS only since ADR-029 (the MSI was dropped).
  const installers = { nsis: pick('nsis', '-setup.exe') };
  const platforms = {};
  for (const [kind, file] of Object.entries(installers)) {
    const name = assetName(file);
    copyFileSync(file, join(out, name));
    if (existsSync(`${file}.sig`)) {
      copyFileSync(`${file}.sig`, join(out, `${name}.sig`));
      platforms[`windows-x86_64-${kind}`] = {
        signature: readFileSync(`${file}.sig`, 'utf8').trim(),
        url: `https://github.com/${repo}/releases/download/${tag}/${name}`,
      };
    }
  }
  const signed = Object.keys(platforms).length;
  if (signed === 1) {
    const body = manifest({
      version,
      notes: `DKM ${version}`,
      pubDate: new Date().toISOString(),
      platforms,
    });
    writeFileSync(join(out, 'latest.json'), `${JSON.stringify(body, null, 2)}\n`);
  } else if (signed !== 0) {
    throw new Error('unexpected signed installers');
  } else {
    console.warn(
      'No updater signatures: latest.json not written, auto update unavailable for this release.',
    );
  }
  writeFileSync(join(out, 'SHA256SUMS'), sha256sums(out));
}

if (process.argv[1] && import.meta.url.endsWith(basename(process.argv[1])))
  main(process.argv.slice(2));
