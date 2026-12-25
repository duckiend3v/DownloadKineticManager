import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { readFileSync, mkdtempSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

test('storage analysis rejects incomplete, unverified and inconsistent measurements', () => {
  const dir = mkdtempSync(join(tmpdir(), 'disk-summary-'));
  try {
    const input = join(dir, 'input.jsonl');
    const script = fileURLToPath(new URL('../benchmarks/disk-summary.mjs', import.meta.url));
    const lines = readFileSync(new URL('../docs/phase-06-large.jsonl', import.meta.url), 'utf8')
      .trim()
      .split(/\r?\n/);
    const run = (data: string[]) => {
      writeFileSync(input, data.join('\n'));
      return spawnSync(process.execPath, [script, input], { encoding: 'utf8', timeout: 10000 });
    };
    const valid = run(lines);
    assert.equal(valid.status, 0, valid.stderr);
    assert.match(valid.stdout, /large 256/);
    for (const bad of [
      lines.slice(0, 1),
      lines.slice(0, -1),
      lines.concat(lines.slice(1, 2)),
      lines.map((line) => line.replace('"verified":true', '"verified":false')),
      lines.map((line) => line.replace('"mibps":', '"mibps":0,"ignored":')),
    ]) {
      assert.equal(run(bad).status, 1);
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
