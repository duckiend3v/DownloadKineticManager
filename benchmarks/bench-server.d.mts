export interface ConfiguredBench {
  url: string;
  sha256: string;
  etag: string;
  sizeBytes: number;
  protocol: 'http1' | 'http2';
  caCertPath: string | null;
}
export interface BenchStats {
  acceptedSockets: number;
  headRequests: number;
  probeRequests: number;
  payloadRequests: number;
  peakConcurrentPayload: number;
  status429: number;
  status503: number;
  status412: number;
  status416: number;
  disconnects: number;
  bytesOffered: number;
  http1Requests: number;
  http2Requests: number;
  serverDurationMs: number;
}
export interface BenchServer {
  httpPort: number;
  httpsPort: number | null;
  caCertPath: string | null;
  caCertPem: string | null;
  configure(config: Record<string, unknown>): ConfiguredBench;
  reset(): void;
  getStats(): BenchStats;
  close(): Promise<void>;
}
export function computeReferenceSha256(sizeBytes: number): { sha256: string; etag: string };
export function createBenchmarkServer(
  initialConfig?: Record<string, unknown>,
  options?: { enableHttps?: boolean; httpPort?: number; httpsPort?: number },
): Promise<BenchServer>;
