// Build the native messaging host and place it where Tauri's externalBin
// expects it: src-tauri/binaries/dkm-native-<target triple>.exe.
// Usage: node scripts/sidecar.mjs debug|release
import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdirSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';

const profile = process.argv[2];
if (profile !== 'debug' && profile !== 'release') {
  throw new Error('usage: sidecar.mjs debug|release');
}
const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '../../..');
const triple = /host: (\S+)/.exec(execFileSync('rustc', ['-vV'], { encoding: 'utf8' }))?.[1];
if (!triple) throw new Error('could not read the Rust host triple');
const args = ['build', '--locked', '-p', 'dkm-native'];
if (profile === 'release') args.push('--release');
execFileSync('cargo', args, { cwd: root, stdio: 'inherit' });
const ext = process.platform === 'win32' ? '.exe' : '';
const out = join(here, '../src-tauri/binaries');
mkdirSync(out, { recursive: true });
const target = process.env.CARGO_TARGET_DIR
  ? resolve(root, process.env.CARGO_TARGET_DIR)
  : join(root, 'target');
copyFileSync(join(target, profile, `dkm-native${ext}`), join(out, `dkm-native-${triple}${ext}`));
