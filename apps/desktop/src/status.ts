export interface EngineStatus {
  version: string;
  platform: string;
  architecture: string;
  uptimeMs: number;
}

export function parseStatus(value: unknown): EngineStatus {
  if (typeof value !== 'object' || !value) throw new Error('Missing engine response');
  const { version, platform, architecture, uptimeMs } = value as Partial<EngineStatus>;
  if (
    typeof version !== 'string' ||
    !version.trim() ||
    typeof platform !== 'string' ||
    !platform.trim() ||
    typeof architecture !== 'string' ||
    !architecture.trim() ||
    typeof uptimeMs !== 'number' ||
    !Number.isSafeInteger(uptimeMs) ||
    uptimeMs < 0
  )
    throw new Error('Invalid engine response');
  return { version, platform, architecture, uptimeMs };
}

export function duration(ms: number) {
  const seconds = Math.floor(ms / 1000);
  return [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60]
    .map((n) => String(n).padStart(2, '0'))
    .join(':');
}
