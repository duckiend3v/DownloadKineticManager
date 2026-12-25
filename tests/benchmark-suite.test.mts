import test from 'node:test';
import assert from 'node:assert/strict';
import { execFile, spawn, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import { createBenchmarkServer, computeReferenceSha256 } from '../benchmarks/bench-server.mjs';
import { summarizeRecords, buildCsvOutputs } from '../benchmarks/summarize-benchmark.mjs';
import { importAndCompareIdm } from '../benchmarks/idm-import.mjs';

const run = promisify(execFile);
const cliPath = resolve('target', 'release', 'velocitydm-cli.exe');

function parseCliJson(stdoutText: string) {
  const events: Record<string, Record<string, unknown>> = {};
  for (const line of stdoutText.trim().split(/\r?\n/)) {
    try {
      const parsed = JSON.parse(line) as { fields?: Record<string, unknown> };
      const msg = parsed.fields?.message;
      if (typeof msg === 'string' && parsed.fields) {
        events[msg] = parsed.fields;
      }
    } catch {
      // Ignore non-JSON lines
    }
  }
  return events;
}

function sha256File(path: string) {
  return createHash('sha256').update(readFileSync(path)).digest('hex');
}

test('bench-server enforces Range, If-Match 412, out-of-bounds 416, and deterministic SHA-256', async () => {
  const bench = await createBenchmarkServer({}, { enableHttps: false });
  try {
    const info = bench.configure({ sizeBytes: 1_000_000, protocol: 'http1', rangeSupported: true });
    assert.equal(info.sha256, computeReferenceSha256(1_000_000).sha256);

    const head = await fetch(info.url, { method: 'HEAD' });
    assert.equal(head.status, 200);
    assert.equal(head.headers.get('accept-ranges'), 'bytes');
    assert.equal(Number(head.headers.get('content-length')), 1_000_000);

    const badMatch = await fetch(info.url, {
      headers: { Range: 'bytes=0-100', 'If-Match': '"wrong"' },
    });
    assert.equal(badMatch.status, 412);

    const badRange = await fetch(info.url, { headers: { Range: 'bytes=1000000-1000010' } });
    assert.equal(badRange.status, 416);
    assert.equal(badRange.headers.get('content-range'), 'bytes */1000000');

    const stats = bench.getStats();
    assert.equal(stats.status412, 1);
    assert.equal(stats.status416, 1);
  } finally {
    await bench.close();
  }
});

test('bench-server aggregate bandwidth cap limits concurrent downloads', async () => {
  const bench = await createBenchmarkServer({}, { enableHttps: false });
  try {
    const info = bench.configure({
      sizeBytes: 1_000_000,
      protocol: 'http1',
      aggregateBps: 4_000_000,
    });
    const started = performance.now();
    const [a, b] = await Promise.all([fetch(info.url), fetch(info.url)]);
    const [ba, bb] = await Promise.all([a.arrayBuffer(), b.arrayBuffer()]);
    const elapsedMs = performance.now() - started;
    assert.equal(ba.byteLength, 1_000_000);
    assert.equal(bb.byteLength, 1_000_000);
    // 2 MB at 4 MB/s should take roughly >= 400 ms (allowing token bucket burst)
    assert.ok(elapsedMs >= 300, `expected >= 300ms under aggregate cap, got ${elapsedMs}ms`);
  } finally {
    await bench.close();
  }
});

test('bench-server integrates with velocitydm-cli for range-unsupported, slow-segment, 429/503, disconnects, and HTTP/2', async (t) => {
  if (!existsSync(cliPath)) {
    t.skip('release velocitydm-cli.exe not built yet');
    return;
  }
  const dir = mkdtempSync(join(tmpdir(), 'vdm-p09-test-'));
  const bench = await createBenchmarkServer({}, { enableHttps: true });
  try {
    // 1. Range unsupported fallback
    let info = bench.configure({ sizeBytes: 1_000_000, protocol: 'http1', rangeSupported: false });
    let out = join(dir, 'no-range.bin');
    let res = await run(cliPath, [
      info.url,
      out,
      '--workers',
      '8',
      '--fixed',
      '--sha256',
      info.sha256,
    ]);
    let events = parseCliJson(res.stdout);
    assert.equal(events.published?.workers, 1);
    assert.equal(sha256File(out), info.sha256);

    // 2. Artificial latency & TTFB check
    info = bench.configure({ sizeBytes: 500_000, protocol: 'http1', latencyMs: 60 });
    out = join(dir, 'latency.bin');
    res = await run(cliPath, [info.url, out, '--workers', '1', '--fixed', '--sha256', info.sha256]);
    events = parseCliJson(res.stdout);
    assert.ok(Number(events.published?.first_byte_ms) >= 50);
    assert.equal(sha256File(out), info.sha256);

    // 3. Slow segment triggers dynamic work stealing
    info = bench.configure({
      sizeBytes: 16_000_000,
      protocol: 'http1',
      slowMode: 'first-socket',
      slowRateBps: 3_000_000,
      fastRateBps: 32_000_000,
    });
    out = join(dir, 'slow-seg.bin');
    res = await run(cliPath, [
      info.url,
      out,
      '--workers',
      '4',
      '--fixed',
      '--dynamic',
      '--sha256',
      info.sha256,
    ]);
    events = parseCliJson(res.stdout);
    assert.ok(Number(events.published?.splits) >= 1, 'expected dynamic split on slow segment');
    assert.equal(sha256File(out), info.sha256);

    // 4. HTTP 429 & 503 recovery
    info = bench.configure({
      sizeBytes: 2_000_000,
      protocol: 'http1',
      maxConcurrentPayload: 2,
      inject503Count: 1,
      retryAfterSecs: 1,
      perRequestBps: 8_000_000,
    });
    out = join(dir, 'overload.bin');
    res = await run(cliPath, [
      info.url,
      out,
      '--workers',
      '4',
      '--fixed',
      '--retries',
      '8',
      '--sha256',
      info.sha256,
    ]);
    events = parseCliJson(res.stdout);
    const overloadStats = bench.getStats();
    assert.ok(overloadStats.status503 >= 1);
    assert.ok(overloadStats.status429 >= 1);
    assert.ok(Number(events.published?.retries) >= 1);
    assert.equal(sha256File(out), info.sha256);

    // 5. Seeded disconnects recovery
    info = bench.configure({
      sizeBytes: 2_000_000,
      protocol: 'http1',
      disconnectCount: 2,
      disconnectAfterBytes: 100_000,
      disconnectSeed: 42,
    });
    out = join(dir, 'disconnect.bin');
    res = await run(cliPath, [
      info.url,
      out,
      '--workers',
      '4',
      '--fixed',
      '--retries',
      '6',
      '--sha256',
      info.sha256,
    ]);
    events = parseCliJson(res.stdout);
    assert.equal(bench.getStats().disconnects, 2);
    assert.ok(Number(events.published?.retries) >= 2);
    assert.equal(sha256File(out), info.sha256);

    // 6. HTTPS + HTTP/2 negotiation succeeds with local benchmark CA
    info = bench.configure({ sizeBytes: 2_000_000, protocol: 'http2' });
    out = join(dir, 'h2.bin');
    res = await run(cliPath, [
      info.url,
      out,
      '--workers',
      '4',
      '--fixed',
      '--benchmark-ca',
      String(info.caCertPath),
      '--sha256',
      info.sha256,
    ]);
    events = parseCliJson(res.stdout);
    assert.ok(Number(events.published?.http2) > 0, 'expected negotiated HTTP/2 responses');
    assert.equal(sha256File(out), info.sha256);

    // 7. Untrusted HTTPS CA fails closed
    const badOut = join(dir, 'h2-fail.bin');
    await assert.rejects(() => run(cliPath, [info.url, badOut, '--workers', '1', '--fixed']));
    assert.equal(existsSync(badOut), false);
  } finally {
    await bench.close();
    rmSync(dir, { recursive: true, force: true });
  }
});

test('summarize-benchmark computes stats honestly and gates p95 on n >= 5', () => {
  const make = (scenario: string, mode: string, round: number, ms: number, ok = true) => ({
    scenario,
    mode,
    protocol: 'http1',
    size_bytes: 10_000_000,
    round,
    status: ok ? 'ok' : 'failed',
    verified: ok,
    total_time_ms: ms,
    avg_throughput_mbps: ok ? 10_000_000 / 1_000_000 / (ms / 1000) : null,
    peak_throughput_mbps: 120,
    ttfb_ms: 2,
    cpu_pct: 5,
    peak_ram_mib: 12,
    disk_write_mbps: 500,
    retries: 0,
    worker_idle_ms: 1,
    splits: 0,
  });

  const twoSamples = summarizeRecords([
    make('s1', 'single', 0, 100),
    make('s1', 'single', 1, 100),
    make('s1', 'single', 2, 200),
    make('s1', 'single', 3, 999, false),
  ]);
  const g2 = twoSamples.groups[0];
  assert.ok(g2);
  assert.equal(g2.n_warmup, 1);
  assert.equal(g2.n_verified, 2);
  assert.equal(g2.n_failed, 1);
  const t2 = g2.metrics.total_time_ms;
  assert.ok(t2);
  assert.equal(t2.p95, null);
  assert.equal(t2.median, 150);

  const fiveSamples = summarizeRecords([
    make('s1', 'static', 1, 100),
    make('s1', 'static', 2, 110),
    make('s1', 'static', 3, 120),
    make('s1', 'static', 4, 130),
    make('s1', 'static', 5, 200),
  ]);
  const g5 = fiveSamples.groups[0];
  assert.ok(g5);
  const t5 = g5.metrics.total_time_ms;
  assert.ok(t5);
  assert.equal(t5.p95, 186);
  assert.ok(t5.iqr !== null);
  assert.ok(t5.cv_pct !== null);

  const { runsCsv, summaryCsv } = buildCsvOutputs(
    [make('s1', 'static', 1, 100)],
    summarizeRecords([make('s1', 'static', 1, 100)]),
  );
  assert.match(runsCsv, /scenario,protocol,size_bytes/);
  assert.match(summaryCsv, /total_time_ms_median/);

  assert.throws(() =>
    summarizeRecords([
      {
        ...make('s1', 'single', 1, 100),
        avg_throughput_mbps: 99999,
      },
    ]),
  );
});

test('idm-import validates real manual entries and rejects placeholders or mismatched digests', () => {
  const digest = 'a'.repeat(64);
  const badDigest = 'b'.repeat(64);
  const idmRows = [
    {
      run_id: 'idm-1',
      round: 1,
      order_index: 1,
      scenario: 'size-100MB',
      size_bytes: 100_000_000,
      connections: 8,
      idm_version: '6.42.20',
      elapsed_ms: 200,
      destination_drive: 'D',
      sha256_expected: digest,
      sha256_actual: digest,
    },
    {
      run_id: 'idm-2',
      round: 2,
      order_index: 2,
      scenario: 'size-100MB',
      size_bytes: 100_000_000,
      connections: 8,
      idm_version: '6.42.20',
      elapsed_ms: 250,
      destination_drive: 'D',
      sha256_expected: digest,
      sha256_actual: digest,
    },
    {
      run_id: 'idm-3',
      round: 3,
      order_index: 3,
      scenario: 'size-100MB',
      size_bytes: 100_000_000,
      connections: 8,
      idm_version: '6.42.20',
      elapsed_ms: 200,
      destination_drive: 'D',
      sha256_expected: digest,
      sha256_actual: badDigest,
    },
  ];
  const vdmGroups = [
    {
      scenario: 'size-100MB',
      size_bytes: 100_000_000,
      connections: 8,
      mode: 'static',
      n_verified: 3,
      median_mbps: 500,
      min_mbps: 490,
      max_mbps: 510,
    },
  ];
  const report = importAndCompareIdm(idmRows, vdmGroups, false);
  assert.equal(report.totals.verified_measured, 2);
  assert.equal(report.totals.failed_measured, 1);
  assert.equal(report.comparisons[0]?.verdict, 'inconclusive');

  const unmatched = importAndCompareIdm(
    idmRows.slice(0, 1),
    [{ ...vdmGroups[0], connections: 1 }],
    false,
  );
  assert.equal(unmatched.comparisons[0]?.verdict, 'unmatched');

  assert.throws(() => importAndCompareIdm([{ ...idmRows[0], idm_version: 'TBD' }], [], false));
  assert.throws(() => importAndCompareIdm([{ ...idmRows[0], sha256_actual: badDigest }], [], true));

  // Verify CSV template exists and is clean
  const dir = mkdtempSync(join(tmpdir(), 'vdm-idm-tpl-'));
  try {
    const template = readFileSync(
      new URL('../benchmarks/idm-template.csv', import.meta.url),
      'utf8',
    );
    assert.match(template, /run_id,round,order_index,scenario,size_bytes,connections,idm_version/);
    writeFileSync(join(dir, 't.csv'), template);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('bench-server rejects filename header injection and handles control API auth/limits/shutdown', async () => {
  const bench = await createBenchmarkServer({}, { enableHttps: false });
  try {
    assert.throws(() => bench.configure({ filename: 'evil"\r\nX-Injected: 1' }));
    assert.throws(() => bench.configure({ filename: '../escape.bin' }));
  } finally {
    await bench.close();
  }

  const serverScript = fileURLToPath(new URL('../benchmarks/bench-server.mjs', import.meta.url));
  const child = spawn(process.execPath, [serverScript, '--control'], {
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  try {
    const readyLine = await new Promise<string>((resolveLine, rejectLine) => {
      let buf = '';
      child.stdout.on('data', (chunk: Buffer) => {
        buf += chunk.toString('utf8');
        const idx = buf.indexOf('\n');
        if (idx >= 0) resolveLine(buf.slice(0, idx));
      });
      child.once('error', rejectLine);
      child.once('exit', (code) => rejectLine(new Error(`server exited early: ${code}`)));
    });
    const ready = JSON.parse(readyLine) as {
      controlPort: number;
      token: string;
    };
    const base = `http://127.0.0.1:${ready.controlPort}`;

    const unauth = await fetch(`${base}/stats`);
    assert.equal(unauth.status, 403);

    const badCfg = await fetch(`${base}/configure`, {
      method: 'POST',
      headers: { 'X-Bench-Token': ready.token, 'Content-Type': 'application/json' },
      body: JSON.stringify({ sizeBytes: -1 }),
    });
    assert.equal(badCfg.status, 400);

    const huge = await fetch(`${base}/configure`, {
      method: 'POST',
      headers: { 'X-Bench-Token': ready.token, 'Content-Type': 'application/json' },
      body: JSON.stringify({ filename: 'a'.repeat(70_000) }),
    });
    assert.equal(huge.status, 413);

    const okCfg = await fetch(`${base}/configure`, {
      method: 'POST',
      headers: { 'X-Bench-Token': ready.token, 'Content-Type': 'application/json' },
      body: JSON.stringify({ sizeBytes: 1_000_000, protocol: 'http2' }),
    });
    assert.equal(okCfg.status, 200);
    const info = (await okCfg.json()) as {
      url: string;
      sha256: string;
      caCertPath: string;
    };
    if (existsSync(cliPath)) {
      const dir = mkdtempSync(join(tmpdir(), 'vdm-ctrl-h2-'));
      try {
        const out = join(dir, 'ctrl-h2.bin');
        await run(cliPath, [
          info.url,
          out,
          '--workers',
          '4',
          '--fixed',
          '--benchmark-ca',
          info.caCertPath,
          '--sha256',
          info.sha256,
        ]);
        assert.equal(sha256File(out), info.sha256);
      } finally {
        rmSync(dir, { recursive: true, force: true });
      }
    }

    const reset = await fetch(`${base}/reset`, {
      method: 'POST',
      headers: { 'X-Bench-Token': ready.token },
    });
    assert.equal(reset.status, 200);

    const statsRes = await fetch(`${base}/stats`, {
      headers: { 'X-Bench-Token': ready.token },
    });
    assert.equal(statsRes.status, 200);
    const stats = (await statsRes.json()) as { payloadRequests: number };
    assert.equal(stats.payloadRequests, 0);

    const exitPromise = new Promise<number | null>((resolveExit) => {
      child.once('exit', (code) => resolveExit(code));
    });
    const shut = await fetch(`${base}/shutdown`, {
      method: 'POST',
      headers: { 'X-Bench-Token': ready.token },
    });
    assert.equal(shut.status, 200);
    assert.equal(await exitPromise, 0);
  } finally {
    if (child.exitCode === null) child.kill();
  }
});

test('HTTP/2 mid-stream disconnect recovery and CLI cancellation leave no corrupt output', async (t) => {
  if (!existsSync(cliPath)) {
    t.skip('release velocitydm-cli.exe not built yet');
    return;
  }
  const dir = mkdtempSync(join(tmpdir(), 'vdm-p09-h2disc-'));
  const bench = await createBenchmarkServer({}, { enableHttps: true });
  try {
    // 1. HTTP/2 mid-stream disconnect recovery
    let info = bench.configure({
      sizeBytes: 2_000_000,
      protocol: 'http2',
      disconnectCount: 1,
      disconnectAfterBytes: 100_000,
    });
    const out = join(dir, 'h2-disc.bin');
    const res = await run(cliPath, [
      info.url,
      out,
      '--workers',
      '4',
      '--fixed',
      '--retries',
      '6',
      '--benchmark-ca',
      String(info.caCertPath),
      '--sha256',
      info.sha256,
    ]);
    const events = parseCliJson(res.stdout);
    assert.ok(Number(events.published?.http2) > 0);
    assert.ok(Number(events.published?.retries) >= 1);
    assert.equal(bench.getStats().disconnects, 1);
    assert.equal(sha256File(out), info.sha256);

    // 2. Kill CLI mid-paced transfer -> must not publish final file
    info = bench.configure({
      sizeBytes: 4_000_000,
      protocol: 'http1',
      perRequestBps: 500_000,
    });
    const cancelOut = join(dir, 'cancelled.bin');
    const child = spawn(cliPath, [info.url, cancelOut, '--workers', '1', '--fixed'], {
      stdio: 'ignore',
    });
    await new Promise((r) => setTimeout(r, 250));
    child.kill();
    const exitCode = await new Promise<number | null>((resolveExit) => {
      child.once('exit', (code) => resolveExit(code));
    });
    assert.notEqual(exitCode, 0);
    assert.equal(existsSync(cancelOut), false);
  } finally {
    await bench.close();
    rmSync(dir, { recursive: true, force: true });
  }
});

test('summarize-benchmark keeps baseline and candidate variants separate and tracks effective connections', () => {
  const row = (variant: string, ms: number, workersEffective: number) => ({
    variant,
    scenario: 'range-unsupported',
    mode: 'static',
    protocol: 'http1',
    size_bytes: 10_000_000,
    round: 1,
    status: 'ok',
    verified: true,
    workers_effective: workersEffective,
    total_time_ms: ms,
    avg_throughput_mbps: 10_000_000 / 1_000_000 / (ms / 1000),
  });
  const summary = summarizeRecords([row('baseline', 100, 1), row('candidate', 80, 1)]);
  assert.equal(summary.groups.length, 2);
  assert.deepEqual(summary.groups.map((g) => g.variant).sort(), ['baseline', 'candidate']);
  assert.ok(summary.groups.every((g) => g.connections === 1));
});

test('idm-import CLI covers verdicts, CSV validation, duplicates, and malformed flags', () => {
  const script = fileURLToPath(new URL('../benchmarks/idm-import.mjs', import.meta.url));
  const dir = mkdtempSync(join(tmpdir(), 'vdm-idm-cli-'));
  const digest = 'c'.repeat(64);
  try {
    const header =
      'run_id,round,order_index,scenario,size_bytes,connections,idm_version,elapsed_ms,destination_drive,sha256_expected,sha256_actual,notes';
    const makeRow = (id: string, round: number, ms: number, conn = 8) =>
      `${id},${round},${round},size-100MB,100000000,${conn},6.42.20,${ms},D,${digest},${digest},`;

    const validCsv = join(dir, 'valid.csv');
    writeFileSync(
      validCsv,
      [header, makeRow('r1', 1, 200), makeRow('r2', 2, 205), makeRow('r3', 3, 210)].join('\n'),
    );
    const vdmJson = join(dir, 'vdm.json');
    const makeVdm = (min: number, med: number, max: number) => ({
      groups: [
        {
          scenario: 'size-100MB',
          size_bytes: 100_000_000,
          mode: 'static',
          connections: 8,
          n_verified: 3,
          metrics: { avg_throughput_mbps: { min, median: med, max } },
        },
      ],
    });
    const runCli = (args: string[]) =>
      spawnSync(process.execPath, [script, ...args], { encoding: 'utf8', timeout: 10_000 });

    // vdm_faster
    writeFileSync(vdmJson, JSON.stringify(makeVdm(600, 620, 640)));
    let out = runCli(['--idm', validCsv, '--vdm', vdmJson]);
    assert.equal(out.status, 0, out.stderr);
    assert.equal(JSON.parse(out.stdout).comparisons[0].verdict, 'vdm_faster');

    // within_5pct_equivalence
    writeFileSync(vdmJson, JSON.stringify(makeVdm(480, 490, 500)));
    out = runCli(['--idm', validCsv, '--vdm', vdmJson]);
    assert.equal(out.status, 0, out.stderr);
    assert.equal(JSON.parse(out.stdout).comparisons[0].verdict, 'within_5pct_equivalence');

    // vdm_slower
    writeFileSync(vdmJson, JSON.stringify(makeVdm(300, 320, 340)));
    out = runCli(['--idm', validCsv, '--vdm', vdmJson]);
    assert.equal(out.status, 0, out.stderr);
    assert.equal(JSON.parse(out.stdout).comparisons[0].verdict, 'vdm_slower');

    // Failure cases
    const badHeader = join(dir, 'bad-header.csv');
    writeFileSync(badHeader, 'run_id,round\na,1\n');
    assert.notEqual(runCli(['--idm', badHeader]).status, 0);

    const dupId = join(dir, 'dup.csv');
    writeFileSync(dupId, [header, makeRow('same', 1, 200), makeRow('same', 2, 210)].join('\n'));
    assert.notEqual(runCli(['--idm', dupId]).status, 0);

    const unclosedQuote = join(dir, 'quote.csv');
    writeFileSync(unclosedQuote, [header, makeRow('q1', 1, 200) + '"unclosed'].join('\n'));
    assert.notEqual(runCli(['--idm', unclosedQuote]).status, 0);

    const badConn = join(dir, 'conn.csv');
    writeFileSync(badConn, [header, makeRow('c1', 1, 200, 65)].join('\n'));
    assert.notEqual(runCli(['--idm', badConn]).status, 0);

    assert.notEqual(runCli(['--idm']).status, 0);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
