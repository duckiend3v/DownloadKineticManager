import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { parseStatus, type EngineStatus } from '../status.ts';
import type { Locale } from './i18n.ts';
import {
  parseDownloadNotification,
  parseDownloadSnapshot,
  parseProgressBatch,
  parseSettings,
  parseSpeedPoints,
  type DesktopSettings,
  type DownloadNotification,
  type DownloadSnapshot,
  type ProgressBatch,
  type SegmentProgress,
  type SpeedPoint,
} from './ipcParsers.ts';

export type {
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
  onOpenNewDownload: (handler: () => void): Promise<UnlistenFn> =>
    listen('ui:open-new-download', () => handler()),
};
