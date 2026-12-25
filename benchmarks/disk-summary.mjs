import { readFileSync } from 'node:fs';
import { argv, stdout } from 'node:process';
import assert from 'node:assert/strict';

const rows = readFileSync(argv[2], 'utf8')
  .trim()
  .split(/\r?\n/)
  .map((line) => JSON.parse(line));
const groups = new Map();
// Original Phase 06 files predate the rounds field and used five samples.
const rounds = rows[0].rounds ?? 5;
assert.ok(Number.isInteger(rounds) && rounds >= 1 && rounds <= 20);
const large = rows[0].mode === 'large';
const matrix = ['serial', 'multi', 'slow', 'normal'];
const single = large ? ['large'] : ['fresh', 'reserve', 'bypass', 'direct', 'queued'];
for (const row of rows) {
  assert.equal(row.verified, true);
  assert.equal(row.rounds, rows[0].rounds);
  assert.ok(
    single.includes(row.mode)
      ? row.kib === 256
      : !large && matrix.includes(row.mode) && [64, 128, 256, 512, 1024].includes(row.kib),
  );
  for (const field of ['mibps', 'bytes', 'seconds', 'writes', 'peak_bytes', 'process_ms']) {
    assert.ok(Number.isFinite(row[field]) && row[field] > 0, field);
  }
  for (const field of [
    'cpu_ms',
    'cpu_pct',
    'allocations',
    'copied',
    'stalls',
    'mean_us',
    'sync_ms',
  ]) {
    assert.ok(Number.isFinite(row[field]) && row[field] >= 0, field);
  }
  assert.ok(
    Math.abs(row.bytes / 1048576 / row.seconds - row.mibps) < 1e-6,
    'inconsistent throughput',
  );
  const key = row.mode + ' ' + row.kib;
  if (!groups.has(key)) groups.set(key, []);
  const group = groups.get(key);
  assert.equal(row.round, group.length);
  group.push(row);
}
assert.equal(groups.size, large ? 1 : 25);
for (const group of groups.values()) assert.equal(group.length, rounds + 1, 'incomplete benchmark');
const median = (samples, field, scale = 1) => {
  const v = samples.map((r) => r[field] / scale).sort((a, b) => a - b);
  assert.ok(v.every(Number.isFinite));
  return ((v[Math.floor(v.length / 2)] + v[Math.floor((v.length - 1) / 2)]) / 2).toFixed(2);
};
stdout.write(
  'mode KiB | MiB/s (min..max) | peak MiB | weighted CPU % | mean write us | allocations | copied MiB | queue full | sync ms\n',
);
for (const [key, group] of groups) {
  const samples = group.slice(1);
  const rates = samples.map((x) => x.mibps);
  const fields = [
    key,
    median(samples, 'mibps') +
      ' (' +
      Math.min(...rates).toFixed(1) +
      '..' +
      Math.max(...rates).toFixed(1) +
      ')',
    median(samples, 'peak_bytes', 1048576),
    (
      samples.reduce((s, r) => s + r.cpu_pct * r.process_ms, 0) /
      samples.reduce((s, r) => s + r.process_ms, 0)
    ).toFixed(2),
    median(samples, 'mean_us'),
    median(samples, 'allocations'),
    median(samples, 'copied', 1048576),
    median(samples, 'stalls'),
    median(samples, 'sync_ms'),
  ];
  stdout.write(fields.join(' | ') + '\n');
}
