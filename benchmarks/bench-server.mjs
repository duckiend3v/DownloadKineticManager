import { createServer as createHttp1Server } from 'node:http';
import { createSecureServer as createHttp2Server, constants as h2Constants } from 'node:http2';
import { Buffer } from 'node:buffer';
import { createHash, randomBytes, timingSafeEqual } from 'node:crypto';
import { once } from 'node:events';
import { appendFile, mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { performance } from 'node:perf_hooks';
import { join, resolve } from 'node:path';
import { argv, exit, stdout } from 'node:process';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { generateLocalTlsMaterial } from './tls-cert.mjs';

const BLOCK_LEN = 1_048_573; // Prime length near 1 MiB for non-repeating slices
const CHUNK_LEN = 65_536;
const DETERMINISTIC_BLOCK = Buffer.allocUnsafe(BLOCK_LEN);
for (let i = 0; i < BLOCK_LEN; i++) {
  DETERMINISTIC_BLOCK[i] = ((i * 131 + 17) ^ (i >>> 8) ^ (i >>> 16)) & 0xff;
}

const digestCache = new Map();

export function computeReferenceSha256(sizeBytes) {
  if (!Number.isSafeInteger(sizeBytes) || sizeBytes < 0) {
    throw new Error(`Invalid sizeBytes: ${sizeBytes}`);
  }
  const cached = digestCache.get(sizeBytes);
  if (cached) return cached;
  const hash = createHash('sha256');
  let pos = 0;
  while (pos < sizeBytes) {
    const at = pos % BLOCK_LEN;
    const len = Math.min(sizeBytes - pos, BLOCK_LEN - at);
    hash.update(DETERMINISTIC_BLOCK.subarray(at, at + len));
    pos += len;
  }
  const sha256 = hash.digest('hex');
  const info = { sha256, etag: `"${sha256}"` };
  digestCache.set(sizeBytes, info);
  return info;
}

function makePrng(seed) {
  let state = seed >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

class TokenBucket {
  constructor(bytesPerSec) {
    this.rate = bytesPerSec;
    this.burst = Math.max(CHUNK_LEN * 2, Math.floor(bytesPerSec * 0.05));
    this.tokens = this.burst;
    this.lastRefill = performance.now();
  }

  refill() {
    const now = performance.now();
    const elapsedSec = (now - this.lastRefill) / 1000;
    if (elapsedSec > 0) {
      this.tokens = Math.min(this.burst, this.tokens + elapsedSec * this.rate);
      this.lastRefill = now;
    }
  }

  async consume(bytes, isCancelled) {
    let remaining = bytes;
    while (remaining > 0) {
      if (isCancelled()) return false;
      this.refill();
      const take = Math.min(remaining, Math.floor(this.tokens));
      if (take > 0) {
        this.tokens -= take;
        remaining -= take;
        if (remaining <= 0) return true;
      }
      const need = Math.min(remaining, this.burst);
      const waitMs = Math.max(1, ((need - this.tokens) / this.rate) * 1000);
      await delay(Math.min(waitMs, 50));
    }
    return true;
  }
}

function defaultConfig() {
  return {
    sizeBytes: 10_000_000,
    protocol: 'http1',
    rangeSupported: true,
    perRequestBps: null,
    aggregateBps: null,
    latencyMs: 0,
    latencyJitterMs: 0,
    slowMode: 'none', // 'none' | 'first-socket' | 'first-quarter' | 'tail'
    slowRateBps: 3_000_000,
    fastRateBps: 32_000_000,
    maxConcurrentPayload: null,
    retryAfterSecs: 1,
    inject503Count: 0,
    inject503Rate: 0,
    disconnectCount: 0,
    disconnectRate: 0,
    disconnectAfterBytes: 1_000_000,
    disconnectSeed: 42,
    faultProbes: false,
    filename: 'fixture.bin',
  };
}

const MAX_CONTROL_BODY_BYTES = 65_536;
const SAFE_FILENAME_RE = /^[A-Za-z0-9._-]{1,128}$/;

class PayloadTooLargeError extends Error {
  constructor() {
    super('control request body exceeds 64 KiB');
  }
}

function tokensEqual(supplied, expected) {
  if (typeof supplied !== 'string') return false;
  const a = Buffer.from(supplied, 'utf8');
  const b = Buffer.from(expected, 'utf8');
  if (a.length !== b.length) return false;
  return timingSafeEqual(a, b);
}

function emptyStats() {
  return {
    acceptedSockets: 0,
    headRequests: 0,
    probeRequests: 0,
    payloadRequests: 0,
    activePayload: 0,
    peakConcurrentPayload: 0,
    status429: 0,
    status503: 0,
    status412: 0,
    status416: 0,
    disconnects: 0,
    bytesOffered: 0,
    http1Requests: 0,
    http2Requests: 0,
    firstRequestAtMs: null,
    lastResponseEndAtMs: null,
    requests: [],
  };
}

function normalizeConfig(input) {
  const cfg = { ...defaultConfig(), ...input };
  if (!Number.isSafeInteger(cfg.sizeBytes) || cfg.sizeBytes < 0) {
    throw new Error('sizeBytes must be a non-negative safe integer');
  }
  if (!['http1', 'http2'].includes(cfg.protocol)) {
    throw new Error('protocol must be http1 or http2');
  }
  if (!['none', 'first-socket', 'first-quarter', 'tail'].includes(cfg.slowMode)) {
    throw new Error(`unsupported slowMode: ${cfg.slowMode}`);
  }
  for (const key of ['perRequestBps', 'aggregateBps', 'maxConcurrentPayload']) {
    if (cfg[key] !== null && (!Number.isFinite(cfg[key]) || cfg[key] <= 0)) {
      throw new Error(`${key} must be null or positive finite number`);
    }
  }
  if (cfg.latencyMs < 0 || cfg.latencyJitterMs < 0) {
    throw new Error('latency values must be non-negative');
  }
  if (cfg.retryAfterSecs < 0) {
    throw new Error('retryAfterSecs must be non-negative');
  }
  if (typeof cfg.filename !== 'string' || !SAFE_FILENAME_RE.test(cfg.filename)) {
    throw new Error(`invalid filename: ${String(cfg.filename)}`);
  }
  return cfg;
}

function parseRangeHeader(header, sizeBytes) {
  if (!header) return null;
  const match = /^bytes=(\d*)-(\d*)$/.exec(header.trim());
  if (!match) return { invalid: true };
  const [, rawStart, rawEnd] = match;
  if (rawStart === '' && rawEnd === '') return { invalid: true };
  let start;
  let end; // exclusive
  if (rawStart === '') {
    const suffix = Number(rawEnd);
    if (!Number.isSafeInteger(suffix) || suffix <= 0) return { invalid: true };
    start = Math.max(0, sizeBytes - suffix);
    end = sizeBytes;
  } else {
    start = Number(rawStart);
    end = rawEnd === '' ? sizeBytes : Number(rawEnd) + 1;
  }
  if (
    !Number.isSafeInteger(start) ||
    !Number.isSafeInteger(end) ||
    start < 0 ||
    start >= sizeBytes ||
    end <= start
  ) {
    return { invalid: true };
  }
  return { invalid: false, start, end: Math.min(end, sizeBytes) };
}

function abortResponse(req, res, isHttp2) {
  if (isHttp2 && req.stream && !req.stream.destroyed) {
    try {
      req.stream.close(h2Constants.NGHTTP2_INTERNAL_ERROR);
      return;
    } catch {
      // Fall through to destroy
    }
  }
  res.destroy();
}

export async function createBenchmarkServer(initialConfig = {}, options = {}) {
  let cfg = normalizeConfig(initialConfig);
  let ref = computeReferenceSha256(cfg.sizeBytes);
  let stats = emptyStats();
  let bucket = cfg.aggregateBps ? new TokenBucket(cfg.aggregateBps) : null;
  let rng = makePrng(cfg.disconnectSeed);
  let remaining503 = cfg.inject503Count;
  let remainingDisconnects = cfg.disconnectCount;
  let slowTargetId = null;
  const enableHttps = options.enableHttps ?? true;
  const logCompleted = options.onBurstComplete ?? null;
  let tlsDir = null;
  let caCertPath = null;
  let tlsMaterial = null;

  let burstId = 0;
  let burstStats = emptyStats();
  const h2Sessions = new Set();

  const trackStart = (isHttp2) => {
    const now = performance.now();
    if (stats.firstRequestAtMs === null) stats.firstRequestAtMs = now;
    if (burstStats.firstRequestAtMs === null) burstStats.firstRequestAtMs = now;
    if (isHttp2) {
      stats.http2Requests++;
      burstStats.http2Requests++;
    } else {
      stats.http1Requests++;
      burstStats.http1Requests++;
    }
  };

  const trackEnd = () => {
    const now = performance.now();
    stats.lastResponseEndAtMs = now;
    burstStats.lastResponseEndAtMs = now;
  };

  const writeChunkWithBackpressure = async (res, chunk) => {
    if (res.destroyed || res.writableEnded) return false;
    const ok = res.write(chunk);
    if (ok) return true;
    return await new Promise((resolvePromise) => {
      const onDrain = () => {
        cleanup();
        resolvePromise(true);
      };
      const onDone = () => {
        cleanup();
        resolvePromise(false);
      };
      const cleanup = () => {
        res.off('drain', onDrain);
        res.off('close', onDone);
        res.off('error', onDone);
      };
      res.once('drain', onDrain);
      res.once('close', onDone);
      res.once('error', onDone);
    });
  };

  const handleRequest = async (req, res) => {
    res.on('error', () => {});
    const isHttp2 = String(req.httpVersion).startsWith('2');
    const urlPath = (req.url ?? '').split('?')[0];
    if (
      (urlPath !== '/fixture' && !urlPath.startsWith('/fixture/')) ||
      (req.method !== 'GET' && req.method !== 'HEAD')
    ) {
      res.writeHead(404, { 'Content-Length': 0 }).end();
      return;
    }

    const reqStart = performance.now();
    trackStart(isHttp2);
    const localCfg = cfg;
    const localRef = ref;
    const localStats = stats;

    let closed = false;
    res.once('close', () => {
      closed = true;
    });

    if (localCfg.latencyMs > 0 || localCfg.latencyJitterMs > 0) {
      const jitter = localCfg.latencyJitterMs > 0 ? rng() * localCfg.latencyJitterMs : 0;
      await delay(localCfg.latencyMs + jitter);
      if (closed || res.destroyed) return;
    }

    const baseHeaders = {
      'Accept-Ranges': localCfg.rangeSupported ? 'bytes' : 'none',
      ETag: localRef.etag,
      'Cache-Control': 'no-store, no-cache, must-revalidate',
      Pragma: 'no-cache',
      'Content-Type': 'application/octet-stream',
      'Content-Disposition': `attachment; filename="${localCfg.filename}"`,
    };

    if (req.method === 'HEAD') {
      localStats.headRequests++;
      res.writeHead(200, { ...baseHeaders, 'Content-Length': localCfg.sizeBytes });
      res.end();
      trackEnd();
      return;
    }

    const rangeHeader = req.headers.range;
    const parsedRange =
      localCfg.rangeSupported && rangeHeader
        ? parseRangeHeader(rangeHeader, localCfg.sizeBytes)
        : null;

    if (parsedRange?.invalid) {
      localStats.status416++;
      res.writeHead(416, {
        ...baseHeaders,
        'Content-Range': `bytes */${localCfg.sizeBytes}`,
        'Content-Length': 0,
      });
      res.end();
      trackEnd();
      return;
    }

    const start = parsedRange ? parsedRange.start : 0;
    const end = parsedRange ? parsedRange.end : localCfg.sizeBytes;
    const isProbe = Boolean(parsedRange && start === 0 && end === 1);

    if (isProbe) {
      localStats.probeRequests++;
      if (!localCfg.faultProbes) {
        const piece = DETERMINISTIC_BLOCK.subarray(0, 1);
        res.writeHead(206, {
          ...baseHeaders,
          'Content-Range': `bytes 0-0/${localCfg.sizeBytes}`,
          'Content-Length': 1,
        });
        res.end(piece);
        trackEnd();
        return;
      }
    } else {
      if (parsedRange && req.headers['if-match'] && req.headers['if-match'] !== localRef.etag) {
        localStats.status412++;
        res.writeHead(412, { 'Content-Length': 0 });
        res.end();
        trackEnd();
        return;
      }
    }

    // Payload fault injection
    const shouldCheckFaults = !isProbe || localCfg.faultProbes;
    if (shouldCheckFaults) {
      if (remaining503 > 0 || (localCfg.inject503Rate > 0 && rng() < localCfg.inject503Rate)) {
        if (remaining503 > 0) remaining503--;
        localStats.status503++;
        burstStats.status503++;
        res.writeHead(503, {
          'Retry-After': String(localCfg.retryAfterSecs),
          'Cache-Control': 'no-store',
          'Content-Length': 0,
        });
        res.end();
        trackEnd();
        return;
      }
      if (
        localCfg.maxConcurrentPayload !== null &&
        localStats.activePayload >= localCfg.maxConcurrentPayload
      ) {
        localStats.status429++;
        burstStats.status429++;
        res.writeHead(429, {
          'Retry-After': String(localCfg.retryAfterSecs),
          'Cache-Control': 'no-store',
          'Content-Length': 0,
        });
        res.end();
        trackEnd();
        return;
      }
    }

    const reqIndex = ++localStats.payloadRequests;
    localStats.activePayload++;
    localStats.peakConcurrentPayload = Math.max(
      localStats.peakConcurrentPayload,
      localStats.activePayload,
    );
    burstStats.payloadRequests++;
    burstStats.activePayload++;
    burstStats.peakConcurrentPayload = Math.max(
      burstStats.peakConcurrentPayload,
      burstStats.activePayload,
    );
    let released = false;
    const releaseActive = () => {
      if (!released) {
        released = true;
        localStats.activePayload--;
        burstStats.activePayload = Math.max(0, burstStats.activePayload - 1);
        trackEnd();
      }
    };
    res.once('close', releaseActive);

    const status = parsedRange ? 206 : 200;
    const respHeaders = {
      ...baseHeaders,
      'Content-Length': end - start,
    };
    if (parsedRange) {
      respHeaders['Content-Range'] = `bytes ${start}-${end - 1}/${localCfg.sizeBytes}`;
    }

    // Determine per-request rate
    let reqRate = localCfg.perRequestBps;
    if (localCfg.slowMode !== 'none') {
      const socketKey = isHttp2 ? reqIndex : req.socket;
      if (slowTargetId === null) slowTargetId = socketKey;
      const isSlow =
        (localCfg.slowMode === 'first-socket' && socketKey === slowTargetId) ||
        (localCfg.slowMode === 'first-quarter' && start < localCfg.sizeBytes / 4) ||
        (localCfg.slowMode === 'tail' && start >= (localCfg.sizeBytes * 3) / 4);
      reqRate = isSlow ? localCfg.slowRateBps : localCfg.fastRateBps;
    }

    const reqLen = end - start;
    const canDisconnect = shouldCheckFaults && reqLen > CHUNK_LEN;
    const shouldDisconnect =
      canDisconnect &&
      (remainingDisconnects > 0
        ? true
        : localCfg.disconnectRate > 0 && rng() < localCfg.disconnectRate);
    const disconnectAt = shouldDisconnect
      ? Math.min(localCfg.disconnectAfterBytes, Math.floor(reqLen / 2))
      : null;
    let disconnectArmed = shouldDisconnect;
    if (disconnectArmed && remainingDisconnects > 0) {
      remainingDisconnects--;
    }

    let sent = 0;
    let disconnected = false;
    try {
      res.writeHead(status, respHeaders);
      if (!isHttp2 && res.flushHeaders) res.flushHeaders();
      const bodyStart = performance.now();
      let pos = start;
      while (pos < end) {
        if (closed || res.destroyed) break;
        const at = pos % BLOCK_LEN;
        const maxPiece = Math.min(end - pos, BLOCK_LEN - at, CHUNK_LEN);
        const piece = DETERMINISTIC_BLOCK.subarray(at, at + maxPiece);

        if (reqRate) {
          const expectedMs = ((sent + piece.length) * 1000) / reqRate;
          const waitMs = bodyStart + expectedMs - performance.now();
          if (waitMs > 0) await delay(waitMs);
          if (closed || res.destroyed) break;
        }
        if (bucket) {
          const ok = await bucket.consume(piece.length, () => closed || res.destroyed);
          if (!ok || closed || res.destroyed) break;
        }

        if (
          disconnectArmed &&
          disconnectAt !== null &&
          sent >= disconnectAt &&
          sent < end - start
        ) {
          disconnected = true;
          disconnectArmed = false;
          localStats.disconnects++;
          burstStats.disconnects++;
          abortResponse(req, res, isHttp2);
          break;
        }

        const ok = await writeChunkWithBackpressure(res, piece);
        if (!ok) break;
        pos += piece.length;
        sent += piece.length;
        localStats.bytesOffered += piece.length;
        burstStats.bytesOffered += piece.length;
      }
      if (!disconnected && !closed && !res.destroyed) {
        res.end();
      }
    } catch {
      abortResponse(req, res, isHttp2);
    } finally {
      releaseActive();
      const elapsedMs = performance.now() - reqStart;
      if (localStats.requests.length < 256) {
        localStats.requests.push({
          method: req.method,
          httpVersion: req.httpVersion,
          start,
          end,
          sent,
          status,
          disconnected,
          elapsedMs,
        });
      }
      if (logCompleted && burstStats.activePayload === 0 && !isProbe) {
        burstId++;
        const done = burstStats;
        const burstDurationMs =
          done.firstRequestAtMs !== null && done.lastResponseEndAtMs !== null
            ? Math.max(0, done.lastResponseEndAtMs - done.firstRequestAtMs)
            : 0;
        burstStats = emptyStats();
        logCompleted({
          utc: new Date().toISOString(),
          burstId,
          payloadRequests: done.payloadRequests,
          peakConcurrentPayload: done.peakConcurrentPayload,
          bytesOffered: done.bytesOffered,
          burstDurationMs,
          status429: done.status429,
          status503: done.status503,
          disconnects: done.disconnects,
        });
      }
    }
  };

  const http1Server = createHttp1Server((req, res) => {
    void handleRequest(req, res);
  });
  http1Server.maxConnections = 160;
  http1Server.keepAliveTimeout = 35_000;
  http1Server.headersTimeout = 40_000;
  http1Server.on('connection', () => {
    stats.acceptedSockets++;
  });
  http1Server.listen(options.httpPort ?? 0, '127.0.0.1');
  await once(http1Server, 'listening');
  const httpPort = http1Server.address().port;

  let http2Server = null;
  let httpsPort = null;
  if (enableHttps) {
    tlsMaterial = generateLocalTlsMaterial();
    await mkdir('work', { recursive: true });
    tlsDir = await mkdtemp(join('work', 'bench-tls-'));
    caCertPath = resolve(join(tlsDir, 'benchmark-ca.pem'));
    await writeFile(caCertPath, tlsMaterial.caCertPem, 'utf8');

    http2Server = createHttp2Server(
      {
        key: tlsMaterial.serverKeyPem,
        cert: tlsMaterial.serverCertPem,
        allowHTTP1: true,
      },
      (req, res) => {
        void handleRequest(req, res);
      },
    );
    http2Server.on('session', (session) => {
      h2Sessions.add(session);
      session.on('error', () => {});
      session.once('close', () => h2Sessions.delete(session));
    });
    http2Server.on('connection', () => {
      stats.acceptedSockets++;
    });
    http2Server.listen(options.httpsPort ?? 0, '127.0.0.1');
    await once(http2Server, 'listening');
    httpsPort = http2Server.address().port;
  }

  const reset = () => {
    stats = emptyStats();
    burstStats = emptyStats();
    bucket = cfg.aggregateBps ? new TokenBucket(cfg.aggregateBps) : null;
    rng = makePrng(cfg.disconnectSeed);
    remaining503 = cfg.inject503Count;
    remainingDisconnects = cfg.disconnectCount;
    slowTargetId = null;
  };

  const configure = (nextConfig) => {
    cfg = normalizeConfig(nextConfig);
    ref = computeReferenceSha256(cfg.sizeBytes);
    reset();
    const port = cfg.protocol === 'http2' ? httpsPort : httpPort;
    const scheme = cfg.protocol === 'http2' ? 'https' : 'http';
    return {
      url: `${scheme}://127.0.0.1:${port}/fixture/${cfg.filename}`,
      sha256: ref.sha256,
      etag: ref.etag,
      sizeBytes: cfg.sizeBytes,
      protocol: cfg.protocol,
      caCertPath: cfg.protocol === 'http2' ? caCertPath : null,
    };
  };

  const getStats = () => {
    const durationMs =
      stats.firstRequestAtMs !== null && stats.lastResponseEndAtMs !== null
        ? Math.max(0, stats.lastResponseEndAtMs - stats.firstRequestAtMs)
        : 0;
    return {
      acceptedSockets: stats.acceptedSockets,
      headRequests: stats.headRequests,
      probeRequests: stats.probeRequests,
      payloadRequests: stats.payloadRequests,
      peakConcurrentPayload: stats.peakConcurrentPayload,
      status429: stats.status429,
      status503: stats.status503,
      status412: stats.status412,
      status416: stats.status416,
      disconnects: stats.disconnects,
      bytesOffered: stats.bytesOffered,
      http1Requests: stats.http1Requests,
      http2Requests: stats.http2Requests,
      serverDurationMs: durationMs,
      requests: stats.requests,
    };
  };

  const closeServer = (srv) =>
    new Promise((resolveClose) => {
      srv.close(() => resolveClose());
    });

  const close = async () => {
    const closing = [];
    http1Server.closeAllConnections?.();
    closing.push(closeServer(http1Server));
    if (http2Server) {
      for (const session of h2Sessions) {
        try {
          session.destroy();
        } catch {
          // Session may already be closed
        }
      }
      h2Sessions.clear();
      closing.push(closeServer(http2Server));
    }
    await Promise.all(closing);
    if (tlsDir) {
      await rm(tlsDir, { recursive: true, force: true });
    }
  };

  return {
    httpPort,
    httpsPort,
    caCertPath,
    caCertPem: tlsMaterial?.caCertPem ?? null,
    configure,
    reset,
    getStats,
    close,
    getConfig: () => ({ ...cfg }),
  };
}

function readArg(args, flag, fallback = null) {
  const idx = args.indexOf(flag);
  if (idx === -1 || idx + 1 >= args.length) return fallback;
  return args[idx + 1];
}

async function readJsonBody(req) {
  const chunks = [];
  let total = 0;
  for await (const chunk of req) {
    total += chunk.length;
    if (total > MAX_CONTROL_BODY_BYTES) {
      throw new PayloadTooLargeError();
    }
    chunks.push(chunk);
  }
  if (chunks.length === 0) return {};
  return JSON.parse(Buffer.concat(chunks).toString('utf8'));
}

async function runControlMode() {
  const token = randomBytes(16).toString('hex');
  const bench = await createBenchmarkServer({}, { enableHttps: true });

  const controlServer = createHttp1Server(async (req, res) => {
    res.on('error', () => {});
    if (!tokensEqual(req.headers['x-bench-token'], token)) {
      res.writeHead(403, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ error: 'forbidden' }));
      return;
    }
    try {
      if (req.method === 'POST' && req.url === '/configure') {
        const body = await readJsonBody(req);
        const info = bench.configure(body);
        res.writeHead(200, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify(info));
        return;
      }
      if (req.method === 'POST' && req.url === '/reset') {
        bench.reset();
        res.writeHead(200, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({ ok: true }));
        return;
      }
      if (req.method === 'GET' && req.url === '/stats') {
        res.writeHead(200, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify(bench.getStats()));
        return;
      }
      if (req.method === 'POST' && req.url === '/shutdown') {
        res.writeHead(200, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({ ok: true }));
        setImmediate(async () => {
          await bench.close();
          controlServer.close();
          exit(0);
        });
        return;
      }
      res.writeHead(404, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ error: 'not found' }));
    } catch (error) {
      const status = error instanceof PayloadTooLargeError ? 413 : 400;
      res.writeHead(status, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ error: error instanceof Error ? error.message : String(error) }));
    }
  });

  controlServer.listen(0, '127.0.0.1');
  await once(controlServer, 'listening');
  const info = {
    controlPort: controlServer.address().port,
    token,
    httpPort: bench.httpPort,
    httpsPort: bench.httpsPort,
    caCertPath: bench.caCertPath,
  };
  stdout.write(JSON.stringify(info) + '\n');

  const cleanup = async () => {
    await bench.close();
    controlServer.close();
    exit(0);
  };
  process.once('SIGINT', () => void cleanup());
  process.once('SIGTERM', () => void cleanup());
}

function requireFiniteNum(raw, label, min = 0) {
  const n = Number(raw);
  if (!Number.isFinite(n) || n < min) {
    throw new Error(`Invalid ${label}: ${raw}`);
  }
  return n;
}

function requireSafeInt(raw, label, min = 0, max = Number.MAX_SAFE_INTEGER) {
  const n = Number(raw);
  if (!Number.isSafeInteger(n) || n < min || n > max) {
    throw new Error(`Invalid ${label}: ${raw}`);
  }
  return n;
}

async function runServeMode(args) {
  const port = requireSafeInt(readArg(args, '--port', '18080'), '--port', 0, 65535);
  const sizeMb = readArg(args, '--size-mb');
  const sizeBytesRaw = readArg(args, '--size-bytes');
  const sizeBytes = sizeBytesRaw
    ? requireSafeInt(sizeBytesRaw, '--size-bytes', 0)
    : sizeMb
      ? requireSafeInt(Number(sizeMb) * 1_000_000, '--size-mb', 0)
      : 100_000_000;
  const protocol = readArg(args, '--protocol', 'http1');
  const filename = readArg(
    args,
    '--filename',
    `velocitydm-${Math.round(sizeBytes / 1_000_000)}MB.bin`,
  );
  const logFile = readArg(args, '--log');
  const rangeSupported = !args.includes('--no-range');
  const perRequestBps = readArg(args, '--per-request-bps');
  const aggregateBps = readArg(args, '--aggregate-bps');
  const latencyMs = requireFiniteNum(readArg(args, '--latency-ms', '0'), '--latency-ms', 0);
  const maxConcurrentPayload = readArg(args, '--max-concurrent');
  const retryAfterSecs = requireFiniteNum(readArg(args, '--retry-after', '1'), '--retry-after', 0);
  const slowMode = readArg(args, '--slow-mode', 'none');
  const slowRateBps = requireFiniteNum(
    readArg(args, '--slow-rate-bps', '3000000'),
    '--slow-rate-bps',
    1,
  );
  const fastRateBps = requireFiniteNum(
    readArg(args, '--fast-rate-bps', '32000000'),
    '--fast-rate-bps',
    1,
  );
  const inject503Count = requireSafeInt(readArg(args, '--inject-503', '0'), '--inject-503', 0);
  const disconnectCount = requireSafeInt(
    readArg(args, '--disconnect-count', '0'),
    '--disconnect-count',
    0,
  );
  const disconnectAfterBytes = requireSafeInt(
    readArg(args, '--disconnect-after', '1000000'),
    '--disconnect-after',
    0,
  );

  const serverConfig = {
    sizeBytes,
    protocol,
    filename,
    rangeSupported,
    perRequestBps: perRequestBps ? requireFiniteNum(perRequestBps, '--per-request-bps', 1) : null,
    aggregateBps: aggregateBps ? requireFiniteNum(aggregateBps, '--aggregate-bps', 1) : null,
    latencyMs,
    maxConcurrentPayload: maxConcurrentPayload
      ? requireSafeInt(maxConcurrentPayload, '--max-concurrent', 1)
      : null,
    retryAfterSecs,
    slowMode,
    slowRateBps,
    fastRateBps,
    inject503Count,
    disconnectCount,
    disconnectAfterBytes,
  };

  const onBurstComplete = async (summary) => {
    const line = JSON.stringify(summary);
    stdout.write(`BURST ${line}\n`);
    if (logFile) {
      await appendFile(logFile, line + '\n', 'utf8');
    }
  };

  const bench = await createBenchmarkServer(serverConfig, {
    enableHttps: protocol === 'http2',
    httpPort: protocol === 'http1' ? port : 0,
    httpsPort: protocol === 'http2' ? port : 0,
    onBurstComplete,
  });
  const configured = bench.configure(serverConfig);

  stdout.write(JSON.stringify({ mode: 'serve', ...configured }) + '\n');
  const cleanup = async () => {
    await bench.close();
    exit(0);
  };
  process.once('SIGINT', () => void cleanup());
  process.once('SIGTERM', () => void cleanup());
}

if (process.argv[1] && resolve(process.argv[1]) === resolve(fileURLToPath(import.meta.url))) {
  const args = argv.slice(2);
  if (args.includes('--control')) {
    await runControlMode();
  } else if (args.includes('--serve')) {
    await runServeMode(args);
  } else {
    stdout.write(
      'Usage: node benchmarks/bench-server.mjs --control | --serve [--port 18080 --size-mb 100 --protocol http1|http2 --no-range ...]\n',
    );
    exit(1);
  }
}
