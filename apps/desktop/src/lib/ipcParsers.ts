import { isLocale, type Locale } from './i18n.ts';

export interface SegmentProgress {
  start: number;
  end: number;
  written: number;
}

export interface SpeedPoint {
  tsMs: number;
  bps: number;
}

export interface DownloadSnapshot {
  id: number;
  fileName: string;
  destination: string;
  sourceRedacted: string | null;
  state: string;
  written: number;
  total: number | null;
  currentBps: number | null;
  avgBps: number | null;
  etaSeconds: number | null;
  elapsedMs: number;
  activeWorkers: number;
  workerLimit: number;
  maxWorkers: number;
  retries: number;
  retryBudget: number;
  retryRate: number;
  needsUrl: boolean;
  error: string | null;
  sha256: string | null;
  segments: SegmentProgress[];
  speedHistory: SpeedPoint[];
  queuePosition: number | null;
  createdAt: number;
  updatedAt: number;
}

export interface ProgressBatch {
  tsMs: number;
  aggregateBps: number;
  aggregatePoint: SpeedPoint;
  items: DownloadSnapshot[];
}

export interface DownloadNotification {
  id: number;
  fileName: string;
  kind: 'completed' | 'error' | 'warning';
  message: string;
}

export interface DesktopSettings {
  downloadDir: string;
  maxConcurrentDownloads: number;
  defaultWorkers: number;
  adaptiveConcurrency: boolean;
  dynamicSegmentation: boolean;
  blockKib: number;
  memoryMib: number;
  preallocate: boolean;
  progressHz: number;
  closeToTray: boolean;
  notifyOnComplete: boolean;
  maxRetries: number;
  language: Locale;
  /** Folder with ffmpeg and ffprobe; null searches PATH. */
  ffmpegDir: string | null;
}

function isFiniteNonNeg(v: unknown): v is number {
  return typeof v === 'number' && Number.isFinite(v) && v >= 0;
}

export function parseSpeedPoints(value: unknown): SpeedPoint[] {
  if (!Array.isArray(value)) return [];
  return value.filter(
    (p): p is SpeedPoint =>
      typeof p === 'object' &&
      p !== null &&
      isFiniteNonNeg((p as SpeedPoint).tsMs) &&
      isFiniteNonNeg((p as SpeedPoint).bps),
  );
}

export function parseDownloadNotification(value: unknown): DownloadNotification {
  if (typeof value !== 'object' || !value) {
    throw new Error('Invalid notification payload');
  }
  const n = value as Partial<DownloadNotification>;
  if (
    typeof n.id !== 'number' ||
    !Number.isSafeInteger(n.id) ||
    n.id < 0 ||
    typeof n.fileName !== 'string' ||
    typeof n.message !== 'string' ||
    (n.kind !== 'completed' && n.kind !== 'error' && n.kind !== 'warning')
  ) {
    throw new Error('Malformed notification fields');
  }
  return {
    id: n.id,
    fileName: n.fileName,
    kind: n.kind,
    message: n.message,
  };
}

export function parseDownloadSnapshot(value: unknown): DownloadSnapshot {
  if (typeof value !== 'object' || !value) {
    throw new Error('Invalid download snapshot');
  }
  const r = value as Partial<DownloadSnapshot>;
  if (
    typeof r.id !== 'number' ||
    !Number.isSafeInteger(r.id) ||
    r.id <= 0 ||
    typeof r.fileName !== 'string' ||
    typeof r.destination !== 'string' ||
    typeof r.state !== 'string' ||
    !isFiniteNonNeg(r.written)
  ) {
    throw new Error('Malformed download snapshot fields');
  }
  const segments = Array.isArray(r.segments)
    ? r.segments.filter(
        (s): s is SegmentProgress =>
          typeof s === 'object' &&
          s !== null &&
          isFiniteNonNeg((s as SegmentProgress).start) &&
          isFiniteNonNeg((s as SegmentProgress).end) &&
          isFiniteNonNeg((s as SegmentProgress).written),
      )
    : [];
  const speedHistory = parseSpeedPoints(r.speedHistory);
  return {
    id: r.id,
    fileName: r.fileName,
    destination: r.destination,
    sourceRedacted: typeof r.sourceRedacted === 'string' ? r.sourceRedacted : null,
    state: r.state,
    written: r.written,
    total: isFiniteNonNeg(r.total) ? r.total : null,
    currentBps: isFiniteNonNeg(r.currentBps) ? r.currentBps : null,
    avgBps: isFiniteNonNeg(r.avgBps) ? r.avgBps : null,
    etaSeconds: isFiniteNonNeg(r.etaSeconds) ? r.etaSeconds : null,
    elapsedMs: isFiniteNonNeg(r.elapsedMs) ? r.elapsedMs : 0,
    activeWorkers: isFiniteNonNeg(r.activeWorkers) ? r.activeWorkers : 0,
    workerLimit: isFiniteNonNeg(r.workerLimit) ? r.workerLimit : 1,
    maxWorkers: isFiniteNonNeg(r.maxWorkers) ? r.maxWorkers : 1,
    retries: isFiniteNonNeg(r.retries) ? r.retries : 0,
    retryBudget: isFiniteNonNeg(r.retryBudget) ? r.retryBudget : 0,
    retryRate: isFiniteNonNeg(r.retryRate) ? r.retryRate : 0,
    needsUrl: Boolean(r.needsUrl),
    error: typeof r.error === 'string' ? r.error : null,
    sha256: typeof r.sha256 === 'string' ? r.sha256 : null,
    segments,
    speedHistory,
    queuePosition: isFiniteNonNeg(r.queuePosition) ? r.queuePosition : null,
    createdAt: isFiniteNonNeg(r.createdAt) ? r.createdAt : 0,
    updatedAt: isFiniteNonNeg(r.updatedAt) ? r.updatedAt : 0,
  };
}

export function parseSettings(value: unknown): DesktopSettings {
  if (typeof value !== 'object' || !value) {
    throw new Error('Invalid settings response');
  }
  const s = value as Partial<DesktopSettings>;
  if (
    typeof s.downloadDir !== 'string' ||
    !isFiniteNonNeg(s.maxConcurrentDownloads) ||
    !isFiniteNonNeg(s.defaultWorkers) ||
    typeof s.adaptiveConcurrency !== 'boolean' ||
    typeof s.dynamicSegmentation !== 'boolean' ||
    !isFiniteNonNeg(s.blockKib) ||
    !isFiniteNonNeg(s.memoryMib) ||
    typeof s.preallocate !== 'boolean' ||
    !isFiniteNonNeg(s.progressHz) ||
    s.progressHz < 4 ||
    s.progressHz > 10 ||
    typeof s.closeToTray !== 'boolean' ||
    typeof s.notifyOnComplete !== 'boolean' ||
    !isFiniteNonNeg(s.maxRetries) ||
    !isLocale(s.language) ||
    (s.ffmpegDir !== undefined && s.ffmpegDir !== null && typeof s.ffmpegDir !== 'string')
  ) {
    throw new Error('Malformed settings fields');
  }
  return {
    downloadDir: s.downloadDir,
    maxConcurrentDownloads: s.maxConcurrentDownloads,
    defaultWorkers: s.defaultWorkers,
    adaptiveConcurrency: s.adaptiveConcurrency,
    dynamicSegmentation: s.dynamicSegmentation,
    blockKib: s.blockKib,
    memoryMib: s.memoryMib,
    preallocate: s.preallocate,
    progressHz: s.progressHz,
    closeToTray: s.closeToTray,
    notifyOnComplete: s.notifyOnComplete,
    maxRetries: s.maxRetries,
    language: s.language,
    ffmpegDir: typeof s.ffmpegDir === 'string' ? s.ffmpegDir : null,
  };
}

export function parseProgressBatch(value: unknown): ProgressBatch {
  if (typeof value !== 'object' || !value) {
    throw new Error('Invalid progress batch');
  }
  const b = value as Partial<ProgressBatch>;
  if (!isFiniteNonNeg(b.tsMs) || !isFiniteNonNeg(b.aggregateBps) || !Array.isArray(b.items)) {
    throw new Error('Malformed progress batch fields');
  }
  const point =
    b.aggregatePoint &&
    isFiniteNonNeg(b.aggregatePoint.tsMs) &&
    isFiniteNonNeg(b.aggregatePoint.bps)
      ? b.aggregatePoint
      : { tsMs: b.tsMs, bps: b.aggregateBps };
  return {
    tsMs: b.tsMs,
    aggregateBps: b.aggregateBps,
    aggregatePoint: point,
    items: b.items.map(parseDownloadSnapshot),
  };
}
