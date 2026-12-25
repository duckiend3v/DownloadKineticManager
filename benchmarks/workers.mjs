import { createServer } from 'node:http';
import { Buffer } from 'node:buffer';
import { execFile } from 'node:child_process';
import { createHash } from 'node:crypto';
import { once } from 'node:events';
import { createReadStream } from 'node:fs';
import { mkdir, mkdtemp, stat, unlink, rmdir } from 'node:fs/promises';
import { performance } from 'node:perf_hooks';
import { join, resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { argv, env, stdout } from 'node:process';
import { Readable } from 'node:stream';
import { pipeline } from 'node:stream/promises';
import { promisify } from 'node:util';
import assert from 'node:assert/strict';

const run = promisify(execFile);
const cli = resolve(env.CARGO_TARGET_DIR ?? 'target', 'release', 'velocitydm-cli.exe');
const previous = env.VDM_BASELINE;
const settings = previous ? [1, 8] : [1, 4, 8, 16, 32];
const adaptive = argv.includes('--adaptive');
const size = (adaptive ? 16 : 128) * 1024 * 1024;
const block = Buffer.alloc(262139);
for (let i = 0; i < block.length; i++) block[i] = (i * 97) ^ (i >>> 9);
function* source(start, end) {
  while (start < end) {
    const at = start % block.length;
    const chunk = block.subarray(at, at + Math.min(end - start, block.length - at));
    yield chunk;
    start += chunk.length;
  }
}
const reference = createHash('sha256');
for (const chunk of source(0, size)) reference.update(chunk);
const digest = reference.digest('hex');
const etag = '"' + digest + '"';
let counters;
async function* paced(start, end, rate, res, stats) {
  const begin = performance.now();
  let sent = 0;
  for (const chunk of source(start, end)) {
    for (let i = 0; i < chunk.length; i += 65536) {
      const piece = chunk.subarray(i, i + 65536);
      sent += piece.length;
      const wait = begin + (sent * 1000) / (rate * 1048576) - performance.now();
      if (wait > 0) await delay(wait);
      if (res.destroyed) return;
      stats.offered += piece.length;
      yield piece;
    }
  }
}
const server = createServer(async (req, res) => {
  if (!counters || req.url !== '/fixture' || !['GET', 'HEAD'].includes(req.method)) {
    res.writeHead(404).end();
    return;
  }
  const headers = { 'Accept-Ranges': 'bytes', ETag: etag, 'Cache-Control': 'no-store' };
  if (req.method === 'HEAD') {
    res.writeHead(200, { ...headers, 'Content-Length': size }).end();
    return;
  }
  const match = /^bytes=(\d+)-(\d+)$/.exec(req.headers.range ?? '');
  const start = match ? Number(match[1]) : 0;
  const end = match ? Number(match[2]) + 1 : size;
  if (start >= end || end > size) {
    res.writeHead(416, { 'Content-Range': 'bytes */' + size }).end();
    return;
  }
  if (match) headers['Content-Range'] = 'bytes ' + start + '-' + (end - 1) + '/' + size;
  const stats = counters;
  const probe = match && start === 0 && end === 1;
  if (probe) stats.probes++;
  else {
    if (match && req.headers['if-match'] !== etag) {
      res.writeHead(412).end();
      return;
    }
    stats.requests++;
    stats.peak = Math.max(stats.peak, ++stats.active);
    res.once('close', () => stats.active--);
  }
  res.writeHead(match ? 206 : 200, { ...headers, 'Content-Length': end - start });
  try {
    let body = source(start, end);
    if (adaptive && !probe) {
      stats.slowSocket ??= req.socket;
      const slow =
        (stats.profile === 'uneven' && stats.slowSocket === req.socket) ||
        (stats.profile === 'persistent' && start < size / 4);
      const rate = slow ? 4 : 32;
      body = paced(start, end, rate, res, stats);
    }
    await pipeline(Readable.from(body, { objectMode: false }), res);
  } catch {
    res.destroy();
  }
});
server.maxConnections = 80;
server.setTimeout(30000, (socket) => socket.destroy());
await mkdir('work', { recursive: true });
const dir = await mkdtemp(join('work', 'ranges-'));
const log = (value) => stdout.write(JSON.stringify(value) + '\n');
const records = [];
server.listen(0, '127.0.0.1');
try {
  await once(server, 'listening');
  const url = 'http://127.0.0.1:' + server.address().port + '/fixture';
  if (adaptive) await compare(url);
  else {
    log({ utc: new Date().toISOString(), bytes: size, sha256: digest, settings, rounds: 5 });
    for (let round = 0; round <= 5; round++) {
      for (let i = 0; i < settings.length; i++) {
        const workers = settings[(i + Math.max(0, round - 1)) % settings.length];
        const variants = previous ? [true, false] : [false];
        if (round % 2 === 0) variants.reverse();
        for (const baseline of variants) {
          const path = join(dir, round + '-' + workers + '.bin');
          counters = { peak: 0, active: 0, requests: 0, probes: 0 };
          try {
            const begin = performance.now();
            const result = await run(
              baseline ? previous : cli,
              [url, path, '--fixed', '--workers', String(workers), '--sha256', digest],
              { timeout: 120000, windowsHide: true },
            );
            const elapsed = performance.now() - begin;
            const summary = JSON.parse(result.stdout.trim().split('\n').at(-1)).fields;
            assert.equal(summary.message, 'published');
            assert.equal(summary.sha256, digest);
            assert.equal(summary.written, size);
            assert.equal(summary.workers, workers);
            assert.equal(summary.retries, 0);
            assert.equal(counters.requests, workers);
            assert.equal(counters.probes, workers === 1 ? 0 : 1);
            assert.ok(counters.peak > 0 && counters.peak <= workers);
            assert.equal((await stat(path)).size, size);
            const file = createHash('sha256');
            for await (const buf of createReadStream(path)) file.update(buf);
            assert.equal(file.digest('hex'), digest);
            const row = {
              round,
              workers,
              ...(previous ? { baseline } : {}),
              ms: elapsed,
              MiBps: ((size / 1048576) * 1000) / elapsed,
              peak: counters.peak,
              requests: counters.requests,
              probes: counters.probes,
              retries: summary.retries,
              verified: true,
            };
            records.push(row);
            log(row);
            await unlink(path);
          } catch (error) {
            log({ round, workers, verified: false, error: error.code ?? 'failed' });
            throw error;
          }
        }
      }
    }
    for (const workers of settings) {
      const samples = records.filter((x) => x.round && !x.baseline && x.workers === workers);
      const rates = samples.map((x) => x.MiBps).sort((a, b) => a - b);
      log({
        workers,
        n: rates.length,
        min: rates[0],
        median: rates[2],
        max: rates[4],
        peak: Math.max(...samples.map((x) => x.peak)),
      });
    }
  }
  await rmdir(dir);
} finally {
  server.close();
  server.closeAllConnections();
}

async function compare(url) {
  log({
    utc: new Date().toISOString(),
    bytes: size,
    sha256: digest,
    workers: 4,
    rounds: 5,
    slowMiBps: 4,
    fastMiBps: 32,
  });
  for (const profile of ['uneven', 'uniform', 'persistent']) {
    for (let round = 0; round <= 5; round++) {
      for (const dynamic of round % 2 ? [false, true] : [true, false]) {
        const path = join(dir, profile + '-' + round + '-' + dynamic + '.bin');
        counters = { profile, peak: 0, active: 0, requests: 0, probes: 0, offered: 0 };
        try {
          const args = [url, path, '--fixed', '--workers', '4', '--sha256', digest];
          if (dynamic) args.push('--dynamic');
          const begin = performance.now();
          const result = await run(cli, args, { timeout: 30000, windowsHide: true });
          const ms = performance.now() - begin;
          const data = JSON.parse(result.stdout.trim().split('\n').at(-1)).fields;
          assert.equal(data.message, 'published');
          assert.equal(data.sha256, digest);
          assert.equal(data.written, size);
          assert.equal(data.workers, 4);
          assert.equal(data.requests, 1 + counters.probes + counters.requests);
          assert.equal(data.retries, 0);
          assert.equal(counters.requests, 4 + 2 * data.splits);
          assert.ok(data.peak_requests <= 4);
          assert.equal(counters.probes, 1);
          assert.equal((await stat(path)).size, size);
          const file = createHash('sha256');
          for await (const buf of createReadStream(path)) file.update(buf);
          assert.equal(file.digest('hex'), digest);
          const row = {
            round,
            profile,
            dynamic,
            ms,
            MiBps: ((size / 1048576) * 1000) / ms,
            peak: counters.peak,
            payloadRequests: counters.requests,
            offered: counters.offered,
            ...data,
            verified: true,
          };
          records.push(row);
          log(row);
          await unlink(path);
        } catch (error) {
          log({ round, profile, dynamic, verified: false, error: error.code ?? 'failed' });
          throw error;
        }
      }
    }
    const samples = records.filter((x) => x.round && x.profile === profile);
    const times = (mode) => samples.filter((x) => x.dynamic === mode).map((x) => x.ms);
    const fixed = times(false),
      adaptiveTimes = times(true);
    const wins = fixed.filter((ms, i) => adaptiveTimes[i] < ms).length;
    const sorted = (values) => values.sort((a, b) => a - b);
    log({
      profile,
      wins,
      fixed: sorted(fixed),
      adaptive: sorted(adaptiveTimes),
      reduction: 1 - adaptiveTimes[2] / fixed[2],
    });
  }
}
