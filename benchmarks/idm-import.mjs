import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { argv, exit, stdout } from 'node:process';
import { fileURLToPath } from 'node:url';

const PLACEHOLDER_RE = /\b(tbd|todo|mock|fake|placeholder|example|dummy|sample|n\/a)\b/i;
const HEX64_RE = /^[0-9a-fA-F]{64}$/;

function parseCsvLine(line) {
  const cells = [];
  let current = '';
  let inQuotes = false;
  for (let i = 0; i < line.length; i++) {
    const ch = line[i];
    if (inQuotes) {
      if (ch === '"' && line[i + 1] === '"') {
        current += '"';
        i++;
      } else if (ch === '"') {
        inQuotes = false;
      } else {
        current += ch;
      }
    } else if (ch === '"') {
      inQuotes = true;
    } else if (ch === ',') {
      cells.push(current.trim());
      current = '';
    } else {
      current += ch;
    }
  }
  if (inQuotes) throw new Error('Unclosed CSV quote');
  cells.push(current.trim());
  return cells;
}

const REQUIRED_CSV_HEADERS = [
  'run_id',
  'round',
  'order_index',
  'scenario',
  'size_bytes',
  'connections',
  'idm_version',
  'elapsed_ms',
  'destination_drive',
  'sha256_expected',
  'sha256_actual',
];

function parseCsv(text) {
  const lines = text
    .split(/\r?\n/)
    .map((l) => l.trim())
    .filter((l) => l.length > 0 && !l.startsWith('#'));
  if (lines.length < 2) {
    throw new Error('IDM CSV must include a header row and at least one data row');
  }
  const headers = parseCsvLine(lines[0]);
  for (const required of REQUIRED_CSV_HEADERS) {
    if (!headers.includes(required)) {
      throw new Error(`IDM CSV missing required header: ${required}`);
    }
  }
  return lines.slice(1).map((line, idx) => {
    const values = parseCsvLine(line);
    if (values.length > headers.length) {
      throw new Error(
        `IDM CSV row ${idx + 1} has ${values.length} columns, expected at most ${headers.length}`,
      );
    }
    const obj = {};
    for (let i = 0; i < headers.length; i++) {
      obj[headers[i]] = values[i] ?? '';
    }
    return obj;
  });
}

function parsePositiveInt(val, label) {
  const n = Number(val);
  if (!Number.isSafeInteger(n) || n <= 0) {
    throw new Error(`Invalid ${label}: ${val}`);
  }
  return n;
}

function parseNonNegInt(val, label) {
  const n = Number(val);
  if (!Number.isSafeInteger(n) || n < 0) {
    throw new Error(`Invalid ${label}: ${val}`);
  }
  return n;
}

function parsePositiveNum(val, label) {
  const n = Number(val);
  if (!Number.isFinite(n) || n <= 0) {
    throw new Error(`Invalid ${label}: ${val}`);
  }
  return n;
}

function requiredText(val, label) {
  if (typeof val !== 'string' || val.trim().length === 0) {
    throw new Error(`Missing ${label}`);
  }
  return val.trim();
}

function validateIdmRow(raw, index, strictIntegrity) {
  const run_id = requiredText(String(raw.run_id ?? ''), `row ${index} run_id`);
  if (PLACEHOLDER_RE.test(run_id)) {
    throw new Error(`row ${index}: placeholder run_id rejected (${run_id})`);
  }
  const round = parseNonNegInt(raw.round, `row ${index} round`);
  const order_index = parsePositiveInt(raw.order_index, `row ${index} order_index`);
  const scenario = requiredText(String(raw.scenario ?? ''), `row ${index} scenario`);
  const size_bytes = parsePositiveInt(raw.size_bytes, `row ${index} size_bytes`);
  const connections = parsePositiveInt(raw.connections, `row ${index} connections`);
  if (connections > 64) throw new Error(`row ${index}: connections must be 1..=64`);
  const idm_version = requiredText(String(raw.idm_version ?? ''), `row ${index} idm_version`);
  if (PLACEHOLDER_RE.test(idm_version)) {
    throw new Error(`row ${index}: placeholder idm_version rejected (${idm_version})`);
  }
  const elapsed_ms = parsePositiveNum(raw.elapsed_ms, `row ${index} elapsed_ms`);
  const destination_drive = requiredText(
    String(raw.destination_drive ?? ''),
    `row ${index} destination_drive`,
  );
  if (PLACEHOLDER_RE.test(destination_drive)) {
    throw new Error(`row ${index}: placeholder destination_drive rejected (${destination_drive})`);
  }
  const sha256_expected = requiredText(
    String(raw.sha256_expected ?? ''),
    `row ${index} sha256_expected`,
  ).toLowerCase();
  const sha256_actual = requiredText(
    String(raw.sha256_actual ?? ''),
    `row ${index} sha256_actual`,
  ).toLowerCase();
  if (!HEX64_RE.test(sha256_expected) || !HEX64_RE.test(sha256_actual)) {
    throw new Error(`row ${index}: sha256 values must be 64 hexadecimal digits`);
  }
  const verified = sha256_expected === sha256_actual;
  if (!verified && strictIntegrity) {
    throw new Error(`row ${index}: SHA-256 mismatch for ${run_id}`);
  }
  const throughput_mbps = size_bytes / 1_000_000 / (elapsed_ms / 1000);
  return {
    run_id,
    round,
    order_index,
    scenario,
    size_bytes,
    connections,
    idm_version,
    elapsed_ms,
    throughput_mbps,
    destination_drive,
    sha256_expected,
    sha256_actual,
    verified,
    notes: typeof raw.notes === 'string' ? raw.notes.trim() : '',
  };
}

function median(values) {
  const s = [...values].sort((a, b) => a - b);
  const mid = Math.floor(s.length / 2);
  return s.length % 2 === 0 ? (s[mid - 1] + s[mid]) / 2 : s[mid];
}

function loadVdmRows(path) {
  const text = readFileSync(path, 'utf8').trim();
  if (!text) return [];
  if (path.endsWith('.json')) {
    const parsed = JSON.parse(text);
    if (Array.isArray(parsed.groups)) {
      return parsed.groups.map((g) => ({
        scenario: g.scenario,
        size_bytes: g.size_bytes,
        connections: g.connections ?? (g.mode === 'single' ? 1 : 8),
        mode: g.mode,
        n_verified: g.n_verified,
        median_mbps: g.metrics.avg_throughput_mbps.median,
        min_mbps: g.metrics.avg_throughput_mbps.min,
        max_mbps: g.metrics.avg_throughput_mbps.max,
      }));
    }
    throw new Error('Unsupported VelocityDM JSON format');
  }
  const rows = text
    .split(/\r?\n/)
    .filter((l) => l.trim().length > 0)
    .map((l) => JSON.parse(l))
    .filter((r) => r.round > 0 && r.status === 'ok' && r.verified);
  const groups = new Map();
  for (const r of rows) {
    const conns = r.mode === 'single' ? 1 : (r.workers_effective ?? 8);
    const key = `${r.scenario}|${r.size_bytes}|${conns}|${r.mode}`;
    if (!groups.has(key)) {
      groups.set(key, {
        scenario: r.scenario,
        size_bytes: r.size_bytes,
        connections: conns,
        mode: r.mode,
        rates: [],
      });
    }
    groups.get(key).rates.push(r.avg_throughput_mbps);
  }
  return [...groups.values()].map((g) => ({
    scenario: g.scenario,
    size_bytes: g.size_bytes,
    connections: g.connections,
    mode: g.mode,
    n_verified: g.rates.length,
    median_mbps: median(g.rates),
    min_mbps: Math.min(...g.rates),
    max_mbps: Math.max(...g.rates),
  }));
}

export function importAndCompareIdm(rawRows, vdmGroups = [], strictIntegrity = false) {
  if (!Array.isArray(rawRows) || rawRows.length === 0) {
    throw new Error('No IDM rows provided');
  }
  const validated = rawRows.map((r, i) => validateIdmRow(r, i + 1, strictIntegrity));
  const seenIds = new Set();
  for (const r of validated) {
    if (seenIds.has(r.run_id)) throw new Error(`Duplicate run_id: ${r.run_id}`);
    seenIds.add(r.run_id);
  }

  const measured = validated.filter((r) => r.round > 0);
  const verifiedMeasured = measured.filter((r) => r.verified);
  if (verifiedMeasured.length === 0) {
    throw new Error('IDM dataset contains zero verified measured rows (round > 0)');
  }

  const groupMap = new Map();
  for (const r of validated) {
    const key = `${r.scenario}|${r.size_bytes}|${r.connections}`;
    if (!groupMap.has(key)) {
      groupMap.set(key, {
        scenario: r.scenario,
        size_bytes: r.size_bytes,
        connections: r.connections,
        idm_versions: new Set(),
        rows: [],
      });
    }
    const g = groupMap.get(key);
    g.idm_versions.add(r.idm_version);
    g.rows.push(r);
  }

  const comparisons = [];
  for (const g of groupMap.values()) {
    const m = g.rows.filter((r) => r.round > 0);
    const ok = m.filter((r) => r.verified);
    const fail = m.filter((r) => !r.verified);
    const rates = ok.map((r) => r.throughput_mbps);
    const idmMedian = rates.length ? median(rates) : null;
    const idmMin = rates.length ? Math.min(...rates) : null;
    const idmMax = rates.length ? Math.max(...rates) : null;

    const matches = vdmGroups.filter(
      (v) =>
        v.scenario === g.scenario &&
        v.size_bytes === g.size_bytes &&
        v.connections === g.connections &&
        v.n_verified > 0,
    );

    if (matches.length === 0) {
      comparisons.push({
        scenario: g.scenario,
        size_bytes: g.size_bytes,
        connections: g.connections,
        vdm_mode: null,
        idm_versions: [...g.idm_versions],
        idm_n_verified: ok.length,
        idm_n_failed: fail.length,
        idm_median_mbps: idmMedian,
        idm_min_mbps: idmMin,
        idm_max_mbps: idmMax,
        vdm_n_verified: 0,
        vdm_median_mbps: null,
        vdm_min_mbps: null,
        vdm_max_mbps: null,
        delta_pct: null,
        verdict: 'unmatched',
      });
      continue;
    }

    for (const vdm of matches) {
      const deltaPct =
        idmMedian !== null && idmMedian > 0
          ? ((vdm.median_mbps - idmMedian) / idmMedian) * 100
          : null;
      const overlaps =
        idmMin !== null && idmMax !== null && !(vdm.min_mbps > idmMax || vdm.max_mbps < idmMin);
      let verdict = 'inconclusive';
      if (deltaPct !== null && ok.length >= 3 && vdm.n_verified >= 3) {
        if (Math.abs(deltaPct) <= 5) verdict = 'within_5pct_equivalence';
        else if (!overlaps && deltaPct > 5) verdict = 'vdm_faster';
        else if (!overlaps && deltaPct < -5) verdict = 'vdm_slower';
      }
      comparisons.push({
        scenario: g.scenario,
        size_bytes: g.size_bytes,
        connections: g.connections,
        vdm_mode: vdm.mode,
        idm_versions: [...g.idm_versions],
        idm_n_verified: ok.length,
        idm_n_failed: fail.length,
        idm_median_mbps: idmMedian,
        idm_min_mbps: idmMin,
        idm_max_mbps: idmMax,
        vdm_n_verified: vdm.n_verified,
        vdm_median_mbps: vdm.median_mbps,
        vdm_min_mbps: vdm.min_mbps,
        vdm_max_mbps: vdm.max_mbps,
        delta_pct: deltaPct,
        verdict,
      });
    }
  }

  return {
    generated_utc: new Date().toISOString(),
    totals: {
      raw_rows: validated.length,
      measured_rows: measured.length,
      verified_measured: verifiedMeasured.length,
      failed_measured: measured.length - verifiedMeasured.length,
    },
    comparisons,
  };
}

function toCsv(report) {
  const headers = [
    'scenario',
    'size_bytes',
    'connections',
    'vdm_mode',
    'idm_n_verified',
    'idm_n_failed',
    'idm_median_mbps',
    'idm_min_mbps',
    'idm_max_mbps',
    'vdm_n_verified',
    'vdm_median_mbps',
    'vdm_min_mbps',
    'vdm_max_mbps',
    'delta_pct',
    'verdict',
  ];
  const esc = (v) => {
    if (v === null || v === undefined) return '';
    const s = String(v);
    return /[",\r\n]/.test(s) ? '"' + s.replace(/"/g, '""') + '"' : s;
  };
  return (
    [
      headers.join(','),
      ...report.comparisons.map((row) => headers.map((h) => esc(row[h])).join(',')),
    ].join('\n') + '\n'
  );
}

function parseCliArgs(args) {
  const opts = { idm: null, vdm: null, outJson: null, outCsv: null, strictIntegrity: false };
  const requireVal = (flag, idx) => {
    const val = args[idx + 1];
    if (typeof val !== 'string' || val.length === 0 || val.startsWith('--')) {
      throw new Error(`Flag ${flag} requires a value`);
    }
    return val;
  };
  for (let i = 0; i < args.length; i++) {
    if (args[i] === '--idm') opts.idm = requireVal('--idm', i++);
    else if (args[i] === '--vdm') opts.vdm = requireVal('--vdm', i++);
    else if (args[i] === '--out-json') opts.outJson = requireVal('--out-json', i++);
    else if (args[i] === '--out-csv') opts.outCsv = requireVal('--out-csv', i++);
    else if (args[i] === '--strict-integrity') opts.strictIntegrity = true;
    else throw new Error(`Unknown argument: ${args[i]}`);
  }
  return opts;
}

if (process.argv[1] && resolve(process.argv[1]) === resolve(fileURLToPath(import.meta.url))) {
  const opts = parseCliArgs(argv.slice(2));
  if (!opts.idm) {
    stdout.write(
      'Usage: node benchmarks/idm-import.mjs --idm <idm.csv|idm.json> [--vdm <summary.json|runs.jsonl>] [--out-json <path>] [--out-csv <path>] [--strict-integrity]\n',
    );
    exit(1);
  }
  const text = readFileSync(opts.idm, 'utf8');
  const rawRows = opts.idm.endsWith('.json') ? JSON.parse(text) : parseCsv(text);
  const vdmGroups = opts.vdm ? loadVdmRows(opts.vdm) : [];
  const report = importAndCompareIdm(rawRows, vdmGroups, opts.strictIntegrity);
  if (opts.outJson) {
    mkdirSync(dirname(resolve(opts.outJson)), { recursive: true });
    writeFileSync(opts.outJson, JSON.stringify(report, null, 2) + '\n', 'utf8');
  }
  if (opts.outCsv) {
    mkdirSync(dirname(resolve(opts.outCsv)), { recursive: true });
    writeFileSync(opts.outCsv, toCsv(report), 'utf8');
  }
  stdout.write(JSON.stringify(report, null, 2) + '\n');
}
