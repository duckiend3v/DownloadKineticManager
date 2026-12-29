import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { parseStatus, type EngineStatus } from '../status.ts';
import type { Locale } from './i18n.ts';
import {
  parseUpdateInfo,
  parseUpdateProgress,
  type UpdateInfo,
  type UpdateProgress,
} from './update.ts';
import {
  parseDiagnosticReport,
  parseDownloadNotification,
  parseDownloadSnapshot,
  parseImportIssues,
  parseImportPreview,
  parseProgressBatch,
  parseSettings,
  parseSpeedPoints,
  type DiagnosticReport,
  type DuplicatePolicy,
  type HeaderSetting,
  type ImportIssue,
  type ImportPreview,
  type ImportRow,
  type NetworkSettings,
  type DesktopSettings,
  type DownloadNotification,
  type DownloadSnapshot,
  type ProgressBatch,
  type SegmentProgress,
  type SpeedPoint,
} from './ipcParsers.ts';

export type {
  DiagnosticReport,
  DuplicatePolicy,
  HeaderSetting,
  ImportIssue,
  ImportPreview,
  ImportRow,
  NetworkSettings,
  DesktopSettings,
  DownloadNotification,
  DownloadSnapshot,
  EngineStatus,
  Locale,
  ProgressBatch,
  SegmentProgress,
  SpeedPoint,
};
export {
  parseDownloadNotification,
  parseDownloadSnapshot,
  parseProgressBatch,
  parseSettings,
  parseSpeedPoints,
};

export interface AddDownloadInput {
  url: string;
  directory?: string;
  fileName?: string;
  workers?: number;
  adaptive?: boolean;
  dynamic?: boolean;
  maxRetries?: number;
  expectedSha256?: string;
  startImmediately?: boolean;
  /** `algorithm:hex` or bare hex (MD5, SHA-1, SHA-256, SHA-512). */
  checksum?: string;
  /** 'global' follows Settings. */
  proxyMode?: 'global' | 'system' | 'direct' | 'manual';
  proxyUrl?: string;
  proxyUser?: string;
  proxyPassword?: string;
  userAgent?: string;
  headers?: HeaderSetting[];
  speedLimitKib?: number;
  duplicate?: DuplicatePolicy;
  confirmOverwrite?: boolean;
}

export interface FinishedDownload {
  id: number;
  fileName: string;
  destination: string;
  size: number | null;
}

export interface BrowserOffer {
  token: string;
  url: string;
  fileName: string;
  directory: string;
}

export const api = {
  async engineStatus(): Promise<EngineStatus> {
    return parseStatus(await invoke<unknown>('engine_status'));
  },
  async listDownloads(): Promise<DownloadSnapshot[]> {
    const res = await invoke<unknown>('list_downloads');
    if (!Array.isArray(res)) throw new Error('Invalid downloads list');
    return res.map(parseDownloadSnapshot);
  },
  async getAggregateHistory(): Promise<SpeedPoint[]> {
    return parseSpeedPoints(await invoke<unknown>('get_aggregate_history'));
  },
  async getDownloadDetails(id: number): Promise<DownloadSnapshot> {
    return parseDownloadSnapshot(await invoke<unknown>('get_download_details', { id }));
  },
  async addDownload(request: AddDownloadInput): Promise<DownloadSnapshot> {
    return parseDownloadSnapshot(await invoke<unknown>('add_download', { request }));
  },
  pauseDownload: (id: number) => invoke<void>('pause_download', { id }),
  resumeDownload: (id: number, url?: string) =>
    invoke<void>('resume_download', { id, url: url ?? null }),
  cancelDownload: (id: number, deletePartial: boolean) =>
    invoke<void>('cancel_download', { id, deletePartial }),
  retryDownload: (id: number, url?: string) =>
    invoke<void>('retry_download', { id, url: url ?? null }),
  removeDownload: (id: number) => invoke<void>('remove_download', { id }),
  pauseAll: () => invoke<void>('pause_all'),
  resumeAll: () => invoke<void>('resume_all'),
  clearCompleted: () => invoke<number>('clear_completed'),
  reorderQueue: (id: number, direction: -1 | 1) => invoke<void>('reorder_queue', { id, direction }),
  async getSettings(): Promise<DesktopSettings> {
    return parseSettings(await invoke<unknown>('get_settings'));
  },
  async updateSettings(settings: DesktopSettings): Promise<DesktopSettings> {
    return parseSettings(await invoke<unknown>('update_settings', { settings }));
  },
  openDetailsWindow: (id: number) => invoke<void>('open_details_window', { id }),
  revealInFolder: (id: number) => invoke<void>('reveal_in_folder', { id }),
  quitApp: () => invoke<void>('quit_app'),
  async checkUpdate(): Promise<UpdateInfo | null> {
    return parseUpdateInfo(await invoke<unknown>('check_update'));
  },
  installUpdate: () => invoke<void>('install_update'),
  onUpdateProgress: (handler: (p: UpdateProgress) => void): Promise<UnlistenFn> =>
    listen<unknown>('update://progress', (e) => {
      const p = parseUpdateProgress(e.payload);
      if (p) handler(p);
    }),
  onProgress: (handler: (batch: ProgressBatch) => void): Promise<UnlistenFn> =>
    listen<unknown>('downloads:progress', (event) => {
      try {
        handler(parseProgressBatch(event.payload));
      } catch {
        // Ignore malformed event payloads
      }
    }),
  onChanged: (handler: (items: DownloadSnapshot[]) => void): Promise<UnlistenFn> =>
    listen<unknown>('downloads:changed', (event) => {
      if (Array.isArray(event.payload)) {
        try {
          handler(event.payload.map(parseDownloadSnapshot));
        } catch {
          // Ignore malformed event payloads
        }
      }
    }),
  onNotification: (handler: (note: DownloadNotification) => void): Promise<UnlistenFn> =>
    listen<unknown>('downloads:notification', (event) => {
      try {
        handler(parseDownloadNotification(event.payload));
      } catch {
        // Ignore malformed notification payloads
      }
    }),
  onSettingsChanged: (handler: (settings: DesktopSettings) => void): Promise<UnlistenFn> =>
    listen<unknown>('settings:changed', (event) => {
      try {
        handler(parseSettings(event.payload));
      } catch {
        // Ignore malformed settings payloads
      }
    }),
  /** Browser downloads waiting for the name and folder (ADR-030). */
  pendingBrowserDownloads: () => invoke<BrowserOffer[]>('pending_browser_downloads'),
  confirmBrowserDownload: (token: string, fileName: string, directory: string, start: boolean) =>
    invoke<unknown>('confirm_browser_download', { token, fileName, directory, start }),
  discardBrowserDownload: (token: string) => invoke<void>('discard_browser_download', { token }),
  onBrowserConfirm: (handler: () => void): Promise<UnlistenFn> =>
    listen('browser:confirm', () => handler()),
  finishedDownloads: () => invoke<FinishedDownload[]>('finished_downloads'),
  dismissFinished: (id: number) => invoke<void>('dismiss_finished', { id }),
  onFinished: (handler: () => void): Promise<UnlistenFn> =>
    listen('downloads:finished', () => handler()),
  onOpenNewDownload: (handler: () => void): Promise<UnlistenFn> =>
    listen('ui:open-new-download', () => handler()),
  openDownload: (id: number, confirmed: boolean) =>
    invoke<void>('open_download', { id, confirmed }),
  setTaskSpeed: (id: number, kib: number) => invoke<void>('set_task_speed', { id, kib }),
  getTaskSpeed: (id: number) => invoke<number>('get_task_speed', { id }),
  async setProxyPassword(password: string | null): Promise<DesktopSettings> {
    return parseSettings(await invoke<unknown>('set_proxy_password', { password }));
  },
  async diagnoseNetwork(
    url: string,
    network: NetworkSettings,
    password: string | null,
  ): Promise<DiagnosticReport> {
    return parseDiagnosticReport(
      await invoke<unknown>('diagnose_network', { url, network, password }),
    );
  },
  exportSettings: (path: string) => invoke<void>('export_settings', { path }),
  async importSettings(path: string): Promise<DesktopSettings> {
    return parseSettings(await invoke<unknown>('import_settings', { path }));
  },
  exportHistory: (path: string, csv: boolean) => invoke<number>('export_history', { path, csv }),
  async previewImport(path: string): Promise<ImportPreview> {
    return parseImportPreview(await invoke<unknown>('preview_import', { path }));
  },
  async previewImportText(text: string, csv: boolean): Promise<ImportPreview> {
    return parseImportPreview(await invoke<unknown>('preview_import_text', { text, csv }));
  },
  async importDownloads(rows: ImportRow[], start: boolean): Promise<ImportIssue[]> {
    return parseImportIssues(await invoke<unknown>('import_downloads', { rows, start }));
  },
  armShutdown: (enabled: boolean, confirmed: boolean) =>
    invoke<void>('arm_shutdown', { enabled, confirmed }),
  cancelShutdown: () => invoke<void>('cancel_shutdown'),
  onClipboardUrl: (handler: (url: string) => void): Promise<UnlistenFn> =>
    listen<unknown>('clipboard:url', (e) => {
      if (typeof e.payload === 'string') handler(e.payload);
    }),
  onShutdownArmed: (handler: (armed: boolean) => void): Promise<UnlistenFn> =>
    listen<unknown>('shutdown:armed', (e) => handler(e.payload === true)),
  onShutdownStarted: (handler: (seconds: number) => void): Promise<UnlistenFn> =>
    listen<unknown>('shutdown:started', (e) =>
      handler(typeof e.payload === 'number' ? e.payload : 60),
    ),
};
