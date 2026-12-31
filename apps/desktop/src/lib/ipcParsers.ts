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
  network: NetworkSettings;
  organizeByCategory: boolean;
  categories: Category[];
  duplicate: DuplicatePolicy;
  schedule: Schedule;
  clipboardWatch: boolean;
  confirmBrowserDownloads: boolean;
  showCompleteDialog: boolean;
  showProgressWindow: boolean;
  splitWithoutValidators: boolean;
  launchAtStartup: boolean;
  minimizeToTray: boolean;
  notifyOnError: boolean;
  theme: Theme;
  autoRetryAttempts: number;
  autoRetryDelaySecs: number;
}

export const THEMES = [
  'system',
  'light',
  'dark',
  'ocean',
  'forest',
  'sunset',
  'violet',
  'graphite',
] as const;
export type Theme = (typeof THEMES)[number];
export type DuplicatePolicy = 'rename' | 'skip' | 'overwrite';
export type ProxyModeName = 'system' | 'direct' | 'manual';

export interface HeaderSetting {
  name: string;
  value: string;
}

export interface NetworkSettings {
  proxyMode: ProxyModeName;
  proxyUrl: string;
  proxyUser: string;
  /** A password is stored in Windows Credential Manager. */
  proxyPasswordSaved: boolean;
  userAgent: string;
  headers: HeaderSetting[];
  retryBaseMs: number;
  retryMaxMs: number;
  /** KiB/s, 0 for unlimited. */
  speedLimitKib: number;
}

export interface Category {
  name: string;
  extensions: string[];
  folder: string;
}

export interface Schedule {
  enabled: boolean;
  start: string;
  stop: string;
  /** Monday first. */
  days: boolean[];
}

export interface DiagnosticReport {
  firstHop: string;
  dnsMs: number | null;
  addresses: string[];
  connectMs: number | null;
  responseMs: number | null;
  status: number | null;
  httpVersion: string | null;
  ranges: boolean | null;
  length: number | null;
  contentType: string | null;
  server: string | null;
  failure: string | null;
  detail: string | null;
}

export interface ImportRow {
  line: number;
  url: string;
  fileName: string | null;
  directory: string | null;
  checksum: string | null;
}
export interface ImportIssue {
  line: number;
  message: string;
}
export interface ImportPreview {
  rows: ImportRow[];
  issues: ImportIssue[];
}

const str = (v: unknown, d = ''): string => (typeof v === 'string' ? v : d);
const bool = (v: unknown, d = false): boolean => (typeof v === 'boolean' ? v : d);
const num = (v: unknown, d = 0): number => (isFiniteNonNeg(v) ? v : d);

function parseHeaders(v: unknown): HeaderSetting[] {
  if (!Array.isArray(v)) return [];
  return v
    .filter((h): h is Record<string, unknown> => typeof h === 'object' && h !== null)
    .map((h) => ({ name: str(h.name), value: str(h.value) }));
}

export function parseNetwork(value: unknown): NetworkSettings {
  const n = (typeof value === 'object' && value ? value : {}) as Record<string, unknown>;
  const mode = n.proxyMode === 'direct' || n.proxyMode === 'manual' ? n.proxyMode : 'system';
  return {
    proxyMode: mode,
    proxyUrl: str(n.proxyUrl),
    proxyUser: str(n.proxyUser),
    proxyPasswordSaved: bool(n.proxyPasswordSaved),
    userAgent: str(n.userAgent),
    headers: parseHeaders(n.headers),
    retryBaseMs: num(n.retryBaseMs, 100),
    retryMaxMs: num(n.retryMaxMs, 3200),
    speedLimitKib: num(n.speedLimitKib),
  };
}

export function parseCategories(value: unknown): Category[] {
  if (!Array.isArray(value)) return [];
  return value
    .filter((c): c is Record<string, unknown> => typeof c === 'object' && c !== null)
    .map((c) => ({
      name: str(c.name),
      folder: str(c.folder),
      extensions: Array.isArray(c.extensions)
        ? c.extensions.filter((e): e is string => typeof e === 'string')
        : [],
    }));
}

export function parseSchedule(value: unknown): Schedule {
  const s = (typeof value === 'object' && value ? value : {}) as Record<string, unknown>;
  const days =
    Array.isArray(s.days) && s.days.length === 7 && s.days.every((d) => typeof d === 'boolean')
      ? (s.days as boolean[])
      : [true, true, true, true, true, true, true];
  return {
    enabled: bool(s.enabled),
    start: str(s.start, '01:00'),
    stop: str(s.stop, '07:00'),
    days,
  };
}

export function parseDiagnosticReport(value: unknown): DiagnosticReport {
  const r = (typeof value === 'object' && value ? value : {}) as Record<string, unknown>;
  const optNum = (v: unknown) => (isFiniteNonNeg(v) ? v : null);
  const optStr = (v: unknown) => (typeof v === 'string' ? v : null);
  return {
    firstHop: str(r.firstHop),
    dnsMs: optNum(r.dnsMs),
    addresses: Array.isArray(r.addresses) ? r.addresses.filter((a) => typeof a === 'string') : [],
    connectMs: optNum(r.connectMs),
    responseMs: optNum(r.responseMs),
    status: optNum(r.status),
    httpVersion: optStr(r.httpVersion),
    ranges: typeof r.ranges === 'boolean' ? r.ranges : null,
    length: optNum(r.length),
    contentType: optStr(r.contentType),
    server: optStr(r.server),
    failure: optStr(r.failure),
    detail: optStr(r.detail),
  };
}

export function parseImportPreview(value: unknown): ImportPreview {
  const p = (typeof value === 'object' && value ? value : {}) as Record<string, unknown>;
  const issues = (v: unknown): ImportIssue[] =>
    Array.isArray(v)
      ? v
          .filter((i): i is Record<string, unknown> => typeof i === 'object' && i !== null)
          .map((i) => ({ line: num(i.line), message: str(i.message) }))
      : [];
  const opt = (v: unknown) => (typeof v === 'string' && v ? v : null);
  return {
    rows: Array.isArray(p.rows)
      ? p.rows
          .filter((r): r is Record<string, unknown> => typeof r === 'object' && r !== null)
          .map((r) => ({
            line: num(r.line),
            url: str(r.url),
            fileName: opt(r.fileName),
            directory: opt(r.directory),
            checksum: opt(r.checksum),
          }))
      : [],
    issues: issues(p.issues),
  };
}
export const parseImportIssues = (v: unknown): ImportIssue[] =>
  parseImportPreview({ rows: [], issues: v }).issues;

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
    network: parseNetwork(s.network),
    organizeByCategory: bool(s.organizeByCategory),
    categories: parseCategories(s.categories),
    duplicate: s.duplicate === 'skip' || s.duplicate === 'overwrite' ? s.duplicate : 'rename',
    schedule: parseSchedule(s.schedule),
    clipboardWatch: bool(s.clipboardWatch),
    confirmBrowserDownloads: bool(s.confirmBrowserDownloads, true),
    showCompleteDialog: bool(s.showCompleteDialog, true),
    showProgressWindow: bool(s.showProgressWindow, true),
    splitWithoutValidators: bool(s.splitWithoutValidators, true),
    launchAtStartup: bool(s.launchAtStartup),
    minimizeToTray: bool(s.minimizeToTray),
    notifyOnError: bool(s.notifyOnError, true),
    theme: THEMES.includes(s.theme as Theme) ? (s.theme as Theme) : 'system',
    autoRetryAttempts: num(s.autoRetryAttempts, 2),
    autoRetryDelaySecs: num(s.autoRetryDelaySecs, 30),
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
