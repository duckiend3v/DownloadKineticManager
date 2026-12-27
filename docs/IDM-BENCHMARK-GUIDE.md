# Manual IDM benchmark guide

This guide defines a controlled, repeatable procedure for comparing
Internet Download Manager (IDM) with VelocityDM under matched conditions.
VelocityDM never bypasses IDM's UI or settings and never fabricates or
estimates IDM results.

## Automated runs (Phase 16)

With the user's approval of 2026-12-27, IDM may also be driven through its
documented command line by
[idm-compare.ps1](../benchmarks/idm-compare.ps1), which never changes IDM
settings:

```powershell
pwsh -NoProfile -File benchmarks/idm-compare.ps1 -SizeBytes 100000000 -Rounds 7 -Vdm 'adaptive,static' -Out work/idm.jsonl -ServerArgs '--per-request-bps,4000000,--latency-ms,20'
```

The manual procedure below remains valid.

## Preconditions

- Same Windows machine, power plan (High Performance), and background load
  (close browsers, updaters, antivirus scans where appropriate, and other
  downloads).
- Same destination drive and folder (local NTFS volume).
- Same URL, byte size, HTTP protocol, and server settings from
  [bench-server.mjs](../benchmarks/bench-server.mjs).
- Same connection limit where configurable (for example, `1` for serial
  comparison or `8` for multi-connection comparison).
- Never run VelocityDM and IDM concurrently.
- Run one warm-up transfer (`round = 0`, excluded from medians) followed by
  at least three measured rounds (`round = 1..3`, or `1..2` for 5 GB / 10 GB).
- Alternate execution order across rounds (for example: round 1 = VDM then
  IDM; round 2 = IDM then VDM; round 3 = VDM then IDM).

## Step 1: Start the standalone benchmark server

From the repository root in PowerShell 7:

```powershell
# Example: 100 MB decimal, HTTP/1.1, Range enabled
node benchmarks/bench-server.mjs --serve --port 18080 --size-mb 100 --protocol http1 --filename velocitydm-100MB.bin --log work/idm-server.jsonl
```

For larger files or fault/shaping profiles, adjust the flags:

- `--size-bytes 1000000000` (1 GB decimal), `5000000000` (5 GB), or
  `10000000000` (10 GB)
- `--no-range` (Range unsupported mode)
- `--per-request-bps 4000000` (4 MB/s per request)
- `--aggregate-bps 16000000` (16 MB/s shared aggregate cap)
- `--latency-ms 20` (artificial response header delay)
- `--slow-mode first-socket --slow-rate-bps 3000000 --fast-rate-bps 32000000`
- `--max-concurrent 3 --inject-503 1 --retry-after 1`
- `--disconnect-count 2 --disconnect-after 1000000`

Record the printed JSON readiness line (`url`, `sizeBytes`, `sha256`).
The server always sends `Cache-Control: no-store, no-cache, must-revalidate`
to suppress HTTP caching.

## Step 2: Configure IDM

1. Open IDM and record its exact version from **Help -> About IDM**
   (for example, `6.42.20`).
2. Open **Options -> Connection**:
   - Set **Default max. conn. number** to match the VelocityDM test (`1` or `8`).
   - Disable Speed Limiter unless testing a matched cap.
3. Open **Options -> Save to** and set the destination folder on the same
   drive used for VelocityDM (for example, `D:\Downloads\idm-bench`).
4. Ensure any previous partial or completed copy of the target file is
   deleted before each trial.

## Step 3: Execute alternating rounds

For each round:

1. Close or reset any extra apps and allow a brief idle pause (2–3 seconds)
   between trials.
2. In IDM, add the exact `url` printed by `bench-server.mjs` and start the
   transfer.
3. Record exact wall-clock elapsed time (`elapsed_ms`, from download start
   to completion on disk). If using the server's `BURST` log in
   `work/idm-server.jsonl`, verify `payloadRequests`, `peakConcurrentPayload`,
   and `bytesOffered` match your configured connection limit and file size.
4. Compute the independent SHA-256 of the downloaded file in PowerShell:

   ```powershell
   (Get-FileHash -Algorithm SHA256 -LiteralPath 'D:\Downloads\idm-bench\velocitydm-100MB.bin').Hash.ToLowerInvariant()
   ```

5. Delete the downloaded file before the next trial.

## Step 4: Record results in CSV

Copy [idm-template.csv](../benchmarks/idm-template.csv) to
`work/idm-results.csv` and fill in every column using your real measured
observations:

- `run_id`: unique identifier (e.g., `idm-100MB-c8-r1`)
- `round`: `0` for warm-up (excluded from medians), `1..N` for measured runs
- `order_index`: sequential execution index across your session
- `scenario`: exact matching VelocityDM scenario name (e.g., `size-100MB`,
  `size-1GB`, `per-request-cap`, `aggregate-cap`, `slow-segment`,
  `overload-429-503`, `disconnects`, `range-unsupported`)
- `size_bytes`: exact decimal byte size
- `connections`: `1` through `64`
- `idm_version`: exact version string from **Help -> About IDM**
- `elapsed_ms`: positive measured duration in milliseconds
- `destination_drive`: drive letter (e.g., `D`)
- `sha256_expected`: 64-hex reference digest printed by `bench-server.mjs`
- `sha256_actual`: 64-hex digest measured from the downloaded file
- `notes`: cache state, background activity, or any deviation

Do not include placeholder values (`TBD`, `mock`, `fake`, etc.). The
importer rejects them.

## Step 5: Import and compare

```powershell
node benchmarks/idm-import.mjs `
  --idm work/idm-results.csv `
  --vdm docs/phase-09-summary.json `
  --out-json work/idm-comparison.json `
  --out-csv work/idm-comparison.csv
```

The comparator:

- Rejects missing fields, duplicate `run_id` values, placeholder versions,
  and datasets with zero verified measured runs.
- Excludes SHA-256 mismatches from throughput medians (or exits nonzero with
  `--strict-integrity`).
- Matches rows strictly on `(scenario, size_bytes, connections)`. Unmatched
  groups are labeled `unmatched` and never compared.
- Labels a matched comparison `vdm_faster` or `vdm_slower` only when both
  tools have at least three verified runs, min/max ranges do not overlap,
  and the median difference exceeds 5%. Differences within 5% are labeled
  `within_5pct_equivalence`; smaller or overlapping sets are labeled
  `inconclusive`.

## Cache and hardware caveats

Loopback benchmarks eliminate real WAN latency, packet loss, and TLS proxy
behavior. OS page caching speeds up repeated reads and writes on NVMe SSDs.
To test cold-disk behavior, restart or use a separate volume without OS
caching effects, and note the exact cache policy in the `notes` column.
