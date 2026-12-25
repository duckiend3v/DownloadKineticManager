export interface MetricSummary {
  n: number;
  median: number | null;
  min: number | null;
  max: number | null;
  iqr: number | null;
  cv_pct: number | null;
  p95: number | null;
}
export interface GroupSummary {
  experiment?: string;
  variant: string;
  scenario: string;
  size_bytes: number;
  mode: string;
  connections: number;
  protocol: string;
  n_warmup: number;
  n_total_measured: number;
  n_verified: number;
  n_failed: number;
  n_skipped: number;
  integrity_pass_rate: number | null;
  http2_verified_count: number;
  metrics: Record<string, MetricSummary>;
}
export interface BenchmarkSummary {
  generated_utc: string;
  environment: unknown;
  totals: {
    records: number;
    groups: number;
    measured: number;
    verified: number;
    failed: number;
    skipped: number;
  };
  groups: GroupSummary[];
}
export function summarizeRecords(
  records: Record<string, unknown>[],
  environment?: unknown,
): BenchmarkSummary;
export function buildCsvOutputs(
  records: Record<string, unknown>[],
  summary: BenchmarkSummary,
): { runsCsv: string; summaryCsv: string };
