export interface IdmComparisonRow {
  scenario: string;
  size_bytes: number;
  connections: number;
  vdm_mode: string | null;
  idm_versions: string[];
  idm_n_verified: number;
  idm_n_failed: number;
  idm_median_mbps: number | null;
  idm_min_mbps: number | null;
  idm_max_mbps: number | null;
  vdm_n_verified: number;
  vdm_median_mbps: number | null;
  vdm_min_mbps: number | null;
  vdm_max_mbps: number | null;
  delta_pct: number | null;
  verdict: string;
}
export interface IdmReport {
  generated_utc: string;
  totals: {
    raw_rows: number;
    measured_rows: number;
    verified_measured: number;
    failed_measured: number;
  };
  comparisons: IdmComparisonRow[];
}
export function importAndCompareIdm(
  rawRows: Record<string, unknown>[],
  vdmGroups?: Record<string, unknown>[],
  strictIntegrity?: boolean,
): IdmReport;
