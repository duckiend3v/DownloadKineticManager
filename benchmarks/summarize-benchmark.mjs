import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { argv, exit, stdout } from 'node:process';
import { fileURLToPath } from 'node:url';

const METRICS = [
  'total_time_ms',
  'engine_elapsed_ms',
  'avg_throughput_mbps',
  'peak_throughput_mbps',
  'peak_progress_mbps',
  'ttfb_ms',
  'header_latency_ms',
  'cpu_pct',
  'peak_ram_mib',
  'disk_write_mbps',
  'write_ms',
  'probe_ms',
  'verify_ms',
  'sync_ms',
  'publish_ms',
  'admission_wait_ms',
  'retries',
  'worker_idle_ms',
  'tail_ms',
  'splits',
  'queue_stalls',
  'assembly_allocations',
  'copied_bytes',
];

function csvCell(value) {
  if (value === null || value === undefined) return '';
  const text = String(value);
  if (/[",\r\n]/.test(text)) {
    return '"' + text.replace(/"/g, '""') + '"';
  }
  return text;
}

function toCsv(headers, rows) {
  const lines = [headers.map(csvCell).join(',')];
  for (const row of rows) {
    lines.push(headers.map((h) => csvCell(row[h])).join(','));
  }
  return lines.join('\n') + '\n';
}

function quantile(sorted, p) {
  if (sorted.length === 0) return null;
  if (sorted.length === 1) return sorted[0];
  const idx = (sorted.length - 1) * p;
  const lo = Math.floor(idx);
  const hi = Math.ceil(idx);
  const weight = idx - lo;
  return sorted[lo] * (1 - weight) + sorted[hi] * weight;
}

function summarizeValues(values) {
  const valid = values.filter((v) => typeof v === 'number' && Number.isFinite(v));
  if (valid.length === 0) {
    return { n: 0, median: null, min: null, max: null, iqr: null, cv_pct: null, p95: null };
  }
  const sorted = [...valid].sort((a, b) => a - b);
  const n = sorted.length;
  const median = quantile(sorted, 0.5);
  const min = sorted[0];
  const max = sorted[n - 1];
  const iqr = n >= 4 ? quantile(sorted, 0.75) - quantile(sorted, 0.25) : null;
  let cv_pct = null;
  if (n >= 2) {
    const mean = sorted.reduce((s, v) => s + v, 0) / n;
    const variance = sorted.reduce((s, v) => s + (v - mean) ** 2, 0) / (n - 1);
    cv_pct = mean > 0 ? (Math.sqrt(variance) / mean) * 100 : null;
  }
  // Never infer tail latency from fewer than 5 observations.
  const p95 = n >= 5 ? quantile(sorted, 0.95) : null;
  return { n, median, min, max, iqr, cv_pct, p95 };
}

function validateRecord(row, index) {
  if (!row || typeof row !== 'object') {
    throw new Error(`Row ${index}: expected JSON object`);
  }
  for (const key of ['scenario', 'mode']) {
    if (typeof row[key] !== 'string' || row[key].length === 0) {
      throw new Error(`Row ${index}: missing string field "${key}"`);
    }
  }
  if (!Number.isSafeInteger(row.size_bytes) || row.size_bytes <= 0) {
    throw new Error(`Row ${index}: invalid size_bytes=${row.size_bytes}`);
  }
  if (!Number.isInteger(row.round) || row.round < 0) {
    throw new Error(`Row ${index}: invalid round=${row.round}`);
  }
  if (typeof row.verified !== 'boolean') {
    throw new Error(`Row ${index}: verified must be boolean`);
  }
  if (!['ok', 'failed', 'skipped'].includes(row.status)) {
    throw new Error(`Row ${index}: status must be ok, failed, or skipped`);
  }

  if (row.status === 'ok') {
    if (!row.verified) {
      throw new Error(`Row ${index}: status=ok requires verified=true`);
    }
    if (
      typeof row.total_time_ms !== 'number' ||
      !Number.isFinite(row.total_time_ms) ||
      row.total_time_ms <= 0
    ) {
      throw new Error(`Row ${index}: invalid total_time_ms=${row.total_time_ms}`);
    }
    if (
      typeof row.avg_throughput_mbps !== 'number' ||
      !Number.isFinite(row.avg_throughput_mbps) ||
      row.avg_throughput_mbps <= 0
    ) {
      throw new Error(`Row ${index}: invalid avg_throughput_mbps=${row.avg_throughput_mbps}`);
    }
    const expectedMbps = row.size_bytes / 1_000_000 / (row.total_time_ms / 1000);
    if (Math.abs(expectedMbps - row.avg_throughput_mbps) / Math.max(expectedMbps, 1) > 1e-3) {
      throw new Error(
        `Row ${index}: inconsistent avg_throughput_mbps=${row.avg_throughput_mbps}, expected=${expectedMbps.toFixed(4)}`,
      );
    }
    if (row.sha256_expected && row.sha256_actual && row.sha256_expected !== row.sha256_actual) {
      throw new Error(`Row ${index}: verified=true with SHA-256 mismatch`);
    }
    for (const metric of METRICS) {
      const val = row[metric];
      if (val !== undefined && val !== null) {
        if (typeof val !== 'number' || !Number.isFinite(val) || val < 0) {
          throw new Error(`Row ${index}: invalid metric ${metric}=${val}`);
        }
      }
    }
  }
}

export function summarizeRecords(records, environment = null) {
  if (!Array.isArray(records) || records.length === 0) {
    throw new Error('No benchmark records found');
  }
  records.forEach((row, i) => validateRecord(row, i + 1));

  const groupMap = new Map();
  for (const row of records) {
    const variant =
      typeof row.variant === 'string' && row.variant.length > 0 ? row.variant : 'current';
    const experiment =
      typeof row.experiment === 'string' && row.experiment.length > 0 ? row.experiment : null;
    const key = `${experiment ? experiment + '|' : ''}${variant}|${row.scenario}|${row.size_bytes}|${row.mode}`;
    if (!groupMap.has(key)) {
      groupMap.set(key, {
        experiment,
        variant,
        scenario: row.scenario,
        size_bytes: row.size_bytes,
        mode: row.mode,
        protocol: row.protocol ?? 'http1',
        rows: [],
      });
    }
    groupMap.get(key).rows.push(row);
  }

  const groups = [];
  for (const entry of groupMap.values()) {
    const warmupRows = entry.rows.filter((r) => r.round === 0 && r.status !== 'skipped');
    const skippedRows = entry.rows.filter((r) => r.status === 'skipped');
    const measuredRows = entry.rows.filter((r) => r.round > 0 && r.status !== 'skipped');
    const verifiedRows = measuredRows.filter((r) => r.status === 'ok' && r.verified);
    const failedRows = measuredRows.filter((r) => r.status !== 'ok' || !r.verified);

    const metrics = {};
    for (const m of METRICS) {
      metrics[m] = summarizeValues(verifiedRows.map((r) => r[m]));
    }
    const effStats = summarizeValues(verifiedRows.map((r) => r.workers_effective));
    const connections =
      effStats.median !== null ? Math.round(effStats.median) : entry.mode === 'single' ? 1 : 8;

    groups.push({
      ...(entry.experiment ? { experiment: entry.experiment } : {}),
      variant: entry.variant,
      scenario: entry.scenario,
      size_bytes: entry.size_bytes,
      mode: entry.mode,
      connections,
      protocol: entry.protocol,
      n_warmup: warmupRows.length,
      n_total_measured: measuredRows.length,
      n_verified: verifiedRows.length,
      n_failed: failedRows.length,
      n_skipped: skippedRows.length,
      integrity_pass_rate:
        measuredRows.length > 0 ? verifiedRows.length / measuredRows.length : null,
      http2_verified_count: verifiedRows.filter((r) => (r.http2_responses ?? 0) > 0).length,
      metrics,
    });
  }

  const totalMeasured = groups.reduce((s, g) => s + g.n_total_measured, 0);
  const totalVerified = groups.reduce((s, g) => s + g.n_verified, 0);
  const totalFailed = groups.reduce((s, g) => s + g.n_failed, 0);
  const totalSkipped = groups.reduce((s, g) => s + g.n_skipped, 0);

  return {
    generated_utc: new Date().toISOString(),
    environment,
    totals: {
      records: records.length,
      groups: groups.length,
      measured: totalMeasured,
      verified: totalVerified,
      failed: totalFailed,
      skipped: totalSkipped,
    },
    groups,
  };
}

export function buildCsvOutputs(records, summary) {
  const runHeaders = [
    'utc',
    'variant',
    'scenario',
    'protocol',
    'size_bytes',
    'mode',
    'round',
    'order_index',
    'status',
    'verified',
    'total_time_ms',
    'engine_elapsed_ms',
    'avg_throughput_mbps',
    'peak_throughput_mbps',
    'peak_progress_mbps',
    'ttfb_ms',
    'header_latency_ms',
    'cpu_pct',
    'peak_ram_mib',
    'disk_write_mbps',
    'probe_ms',
    'write_ms',
    'verify_ms',
    'sync_ms',
    'publish_ms',
    'admission_wait_ms',
    'retries',
    'worker_idle_ms',
    'tail_ms',
    'splits',
    'queue_stalls',
    'assembly_allocations',
    'copied_bytes',
    'workers_effective',
    'http1_responses',
    'http2_responses',
    'server_payload_requests',
    'server_peak_concurrent',
    'server_429',
    'server_503',
    'server_disconnects',
    'sha256_expected',
    'sha256_actual',
    'error',
  ];

  const summaryHeaders = [
    'variant',
    'scenario',
    'protocol',
    'size_bytes',
    'mode',
    'connections',
    'n_warmup',
    'n_total_measured',
    'n_verified',
    'n_failed',
    'n_skipped',
    'integrity_pass_rate',
  ];
  for (const m of [
    'total_time_ms',
    'avg_throughput_mbps',
    'peak_throughput_mbps',
    'ttfb_ms',
    'cpu_pct',
    'peak_ram_mib',
    'disk_write_mbps',
    'verify_ms',
    'sync_ms',
    'retries',
    'worker_idle_ms',
    'splits',
  ]) {
    summaryHeaders.push(
      `${m}_median`,
      `${m}_min`,
      `${m}_max`,
      `${m}_iqr`,
      `${m}_cv_pct`,
      `${m}_p95`,
    );
  }

  const summaryRows = summary.groups.map((g) => {
    const out = {
      variant: g.variant,
      scenario: g.scenario,
      protocol: g.protocol,
      size_bytes: g.size_bytes,
      mode: g.mode,
      connections: g.connections,
      n_warmup: g.n_warmup,
      n_total_measured: g.n_total_measured,
      n_verified: g.n_verified,
      n_failed: g.n_failed,
      n_skipped: g.n_skipped,
      integrity_pass_rate: g.integrity_pass_rate === null ? '' : g.integrity_pass_rate.toFixed(4),
    };
    for (const m of [
      'total_time_ms',
      'avg_throughput_mbps',
      'peak_throughput_mbps',
      'ttfb_ms',
      'cpu_pct',
      'peak_ram_mib',
      'disk_write_mbps',
      'verify_ms',
      'sync_ms',
      'retries',
      'worker_idle_ms',
      'splits',
    ]) {
      const s = g.metrics[m];
      for (const field of ['median', 'min', 'max', 'iqr', 'cv_pct', 'p95']) {
        out[`${m}_${field}`] = s[field] === null ? '' : Number(s[field].toFixed(4));
      }
    }
    return out;
  });

  return {
    runsCsv: toCsv(runHeaders, records),
    summaryCsv: toCsv(summaryHeaders, summaryRows),
  };
}

function fmt(val, digits = 2) {
  return val === null || val === undefined ? '—' : val.toFixed(digits);
}

function printMarkdown(summary) {
  const lines = [
    '| Scenario | Size (MB) | Mode | n (ok/fail) | Time ms (med) | Avg MB/s (med [min..max]) | Peak MB/s | TTFB ms | CPU % | RAM MiB | Disk MB/s | Retries | Idle ms |',
    '| --- | ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |',
  ];
  for (const g of summary.groups) {
    const m = g.metrics;
    const avg = m.avg_throughput_mbps;
    lines.push(
      `| ${g.scenario} | ${(g.size_bytes / 1_000_000).toFixed(0)} | ${g.mode} | ${g.n_verified}/${g.n_failed} | ${fmt(m.total_time_ms.median, 1)} | ${fmt(avg.median)} [${fmt(avg.min, 1)}..${fmt(avg.max, 1)}] | ${fmt(m.peak_throughput_mbps.median)} | ${fmt(m.ttfb_ms.median, 2)} | ${fmt(m.cpu_pct.median, 2)} | ${fmt(m.peak_ram_mib.median, 2)} | ${fmt(m.disk_write_mbps.median, 1)} | ${fmt(m.retries.median, 0)} | ${fmt(m.worker_idle_ms.median, 1)} |`,
    );
  }
  stdout.write(lines.join('\n') + '\n');
}

function parseArgs(args) {
  const inputs = [];
  let outDir = null;
  let envPath = null;
  for (let i = 0; i < args.length; i++) {
    if (args[i] === '--out-dir' && i + 1 < args.length) {
      outDir = args[++i];
    } else if (args[i] === '--env' && i + 1 < args.length) {
      envPath = args[++i];
    } else if (!args[i].startsWith('--')) {
      inputs.push(args[i]);
    }
  }
  return { inputs, outDir, envPath };
}

if (process.argv[1] && resolve(process.argv[1]) === resolve(fileURLToPath(import.meta.url))) {
  const { inputs, outDir, envPath } = parseArgs(argv.slice(2));
  if (inputs.length === 0) {
    stdout.write(
      'Usage: node benchmarks/summarize-benchmark.mjs <runs.jsonl...> [--env environment.json] [--out-dir <dir>]\n',
    );
    exit(1);
  }
  const records = [];
  for (const file of inputs) {
    const content = readFileSync(file, 'utf8').trim();
    if (!content) continue;
    for (const line of content.split(/\r?\n/)) {
      if (line.trim().length > 0) records.push(JSON.parse(line));
    }
  }
  const environment = envPath ? JSON.parse(readFileSync(envPath, 'utf8')) : null;
  const summary = summarizeRecords(records, environment);
  if (outDir) {
    mkdirSync(outDir, { recursive: true });
    const { runsCsv, summaryCsv } = buildCsvOutputs(records, summary);
    writeFileSync(join(outDir, 'summary.json'), JSON.stringify(summary, null, 2) + '\n', 'utf8');
    writeFileSync(join(outDir, 'runs.csv'), runsCsv, 'utf8');
    writeFileSync(join(outDir, 'summary.csv'), summaryCsv, 'utf8');
  }
  printMarkdown(summary);
}
