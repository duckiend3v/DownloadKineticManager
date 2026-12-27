import type { Locale } from './i18n.ts';

export interface UpdateInfo {
  currentVersion: string;
  version: string;
  notes: string | null;
  date: string | null;
}

export type UpdateProgress =
  | { phase: 'downloading'; downloaded: number; total: number | null }
  | { phase: 'verified' }
  | { phase: 'pausing' }
  | { phase: 'installing' }
  | { phase: 'failed'; message: string };

const str = (v: unknown): v is string => typeof v === 'string';
const optStr = (v: unknown): string | null => (str(v) ? v : null);
const count = (v: unknown): v is number =>
  typeof v === 'number' && Number.isSafeInteger(v) && v >= 0;

/** `null` means this build is current. */
export function parseUpdateInfo(raw: unknown): UpdateInfo | null {
  if (raw === null) return null;
  if (typeof raw !== 'object') throw new Error('Invalid update info');
  const r = raw as Record<string, unknown>;
  if (!str(r.currentVersion) || !str(r.version)) throw new Error('Invalid update info');
  return {
    currentVersion: r.currentVersion,
    version: r.version,
    notes: optStr(r.notes),
    date: optStr(r.date),
  };
}

export function parseUpdateProgress(raw: unknown): UpdateProgress | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const r = raw as Record<string, unknown>;
  switch (r.phase) {
    case 'downloading':
      if (!count(r.downloaded)) return null;
      return {
        phase: 'downloading',
        downloaded: r.downloaded,
        total: count(r.total) ? r.total : null,
      };
    case 'verified':
    case 'pausing':
    case 'installing':
      return { phase: r.phase };
    case 'failed':
      return str(r.message) ? { phase: 'failed', message: r.message } : null;
    default:
      return null;
  }
}

/** Whole percent, or null when the size is unknown. */
export function updatePercent(p: UpdateProgress): number | null {
  if (p.phase !== 'downloading' || !p.total) return null;
  return Math.min(100, Math.floor((p.downloaded * 100) / p.total));
}

const en = {
  section: 'Updates',
  desc: 'Updates are downloaded over HTTPS and installed only when their signature matches. Downloads are paused and their progress saved first.',
  current: 'Current version {v}',
  check: 'Check for updates',
  checking: 'Checking…',
  upToDate: 'You have the latest version',
  available: 'Version {v} is available',
  install: 'Download and install',
  downloading: 'Downloading update… {p}',
  verified: 'Signature verified',
  pausing: 'Pausing downloads and saving progress…',
  installing: 'Starting the installer…',
  failed: 'Update failed: {m}',
  retry: 'Try again',
  version: 'Version',
  updateTo: 'Update to {v}',
  latest: 'Latest',
};
const vi: typeof en = {
  section: 'Cập nhật',
  desc: 'Bản cập nhật được tải qua HTTPS và chỉ được cài khi chữ ký hợp lệ. Các lượt tải sẽ được tạm dừng và lưu tiến độ trước.',
  current: 'Phiên bản hiện tại {v}',
  check: 'Kiểm tra cập nhật',
  checking: 'Đang kiểm tra…',
  upToDate: 'Bạn đang dùng phiên bản mới nhất',
  available: 'Đã có phiên bản {v}',
  install: 'Tải và cài đặt',
  downloading: 'Đang tải bản cập nhật… {p}',
  verified: 'Chữ ký hợp lệ',
  pausing: 'Đang tạm dừng lượt tải và lưu tiến độ…',
  installing: 'Đang khởi động trình cài đặt…',
  failed: 'Cập nhật thất bại: {m}',
  retry: 'Thử lại',
  version: 'Phiên bản',
  updateTo: 'Cập nhật lên {v}',
  latest: 'Mới nhất',
};
export type UpdateMessages = typeof en;
export const UPDATE_MESSAGES: Record<Locale, UpdateMessages> = { en, vi };
