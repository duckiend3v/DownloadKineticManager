# VelocityDM benchmark protocol

## Phase 16 final performance optimization

Same machine as Phase 09 (Windows 11 Pro 22631, i5-13500HX, 15.7 GiB RAM,
NVMe `HFS512GEJ9X125N` on `D:` NTFS, Rust 1.91.1 release, Node 26.15.0),
2026-12-27. Baseline CLI: commit `8e21e93`, SHA-256 prefix `15692A21CF20`.
Every output was verified by SHA-256 outside the timer and deleted; round
0 is a warm-up and is excluded. Raw rows: [phase-16/](phase-16/).
Medians with [min..max]; n is measured runs.

### Baseline (run-benchmark.ps1, 5 rounds)

| Size | Mode | MB/s | write ms | verify ms | RAM MiB |
|---|---|---:|---:|---:|---:|
| 100MB | single | 533.5 [445..718] | 20 | 0 | 8.5 |
| 100MB | static 8 | 470.8 [246..504] | 71 | 62 | 17.1 |
| 100MB | adaptive | 510.5 [310..543] | 42 | 62 | 10.4 |
| 1GB | single | 645.9 [585..942] | 309 | 0 | 8.9 |
| 1GB | static 8 | 419.3 [316..498] | 1053 | 626 | 17.7 |
| 1GB | adaptive | 364.7 [319..505] | 1349 | 624 | 11.5 |

Bottlenecks: (1) multi-connection writes to one NTFS file (see P16-L2);
(2) the full-file SHA-256 after a multi-connection download, measured as
510 ms/GiB hashing (SHA-NI) plus 167 ms/GiB cached reading; (3) adaptive
admission ramping one connection per step. CPU stayed under 1 % of the 20
logical processors. A standalone write test (1 GiB, 256 KiB blocks,
5 random-order runs with 6 s pauses) gave sequential 1323 ms
[411..2104], 8 interleaved regions 2003 [605..2366], set_len 1702,
sparse 1249, one file per region plus merge 1842: all ranges overlap, so
no write-path change was made.

### Changes, before and after

| Change | Workload | Before | After | Kept |
|---|---|---:|---:|---|
| Adaptive slow start | 100 MB, 4 MB/s per conn, 20 ms (n=7) | 18.1 [18..18] | 25.6 [25..26] | yes |
| | 1 GB loopback (n=7) | 436.5 [353..502] | 437.9 [327..529] | |
| | 3-request origin, 4 MB/s per conn, 20 MB / 100 MB (n=5) | 6.0 / 9.1 | 6.8 / 9.4, same 429 count (5 / 10) | |
| Adaptive start at 4 | 100 MB, 4 MB/s per conn (n=5) | 25.5 | 28.5 | no: one 429 per download on a 3-request origin (`controller_respects_a_limited_origin`) |
| Pipelined digest | verify ms, 1 GB static / adaptive (n=7) | 638 / 634 | 480 / 481 | yes |
| | verify ms, 100 MB | 63 | 48 | |
| 1 MiB blocks (vs 256 KiB) | 100 MB static / adaptive (n=7) | 498.9 / 606.3 | 618.7 / 602.2 | yes |
| | 1 GB static / adaptive (n=7) | 529.1 / 576.9 | 600.8 / 646.6 | |
| Keep bytes before a broken body | `interrupted_segment_requests_only_uncommitted_suffix` | retry from 262144 | retry from 300000 (cut point) | yes |
| Fat LTO, 1 codegen unit | 100 MB and 1 GB, 3 modes (n=7) | -14 % to +3 % median, all ranges overlap; verify unchanged | | no (build 99 s; binary 8.09 to 7.31 MB) |

Final build against the baseline (run-benchmark.ps1, 5 rounds, 1 GB,
[final-ab.jsonl](phase-16/final-ab.jsonl)): single 736.2 to 772.1 MB/s,
static 8 321.1 [289..356] to 480.3 [396..581], adaptive 365.2 to 520.6;
peak working set 8.5 to 11.5, 17.2 to 25.5 and 12.2 to 18.4 MiB. At
100 MB: single 605.7 to 626.2, static 419.1 to 447.6, adaptive 490.9 to
696.7 MB/s.

Block-size ranges overlap; the decision also uses the Phase 09 result
(1 MiB won 5/5 static pairs). The 4 GiB `large_real_file` test verified
4,295,032,835 bytes (sha256 `547375d0…b40e`) in 19.0 s.

### Worker counts (static and adaptive, 3 rounds)

| Workers | 100 MB, 4 MB/s per conn, 20 ms | 50 MB, 16 MB/s shared, 20 ms |
|---:|---:|---:|
| 1 | 4.0 | 15.9 |
| 4 | 15.6 | 15.6 |
| 8 | 30.2 (adaptive 25.5) | 15.6 (adaptive 15.6) |
| 16 | 57.5 (adaptive 36.3) | 15.6 |
| 32 | 103.4 (adaptive 42.2) | 15.6 |
| 64 | 172.2 | 15.5 |

More connections only help when the origin limits each connection; with a
shared bottleneck every count reaches the cap. The default stays 8.

### Comparison with IDM

IDM `v6.43b21 Trial`, default settings (not changed), driven by
`IDMan.exe /d /p /f /n` through
[idm-compare.ps1](../benchmarks/idm-compare.ps1); DKM is the Phase 16
release CLI with default settings (`adaptive`) and a fixed 8 (`static`).
Same server instance, object, destination folder (`D:`), one product at a
time, order reversed every round, 4 s pause, 7 measured rounds. DKM is
timed process start to exit; IDM from the command to the final file being
complete and released. IDM keeps its temporary parts in
`%APPDATA%\IDM` (drive `C:`, same SSD) and copies to `D:`, which is part
of its normal behavior and of its time. The server log showed IDM using up
to 8 connections.

| Profile | IDM MB/s (ok/n) | DKM adaptive | DKM static 8 | Adaptive vs IDM |
|---|---:|---:|---:|---:|
| 100 MB loopback | 163.8 [162..183] (7/7) | 607.5 [522..661] | 608.7 | 371 % |
| 1 GB loopback | 224.3 [128..410] (7/7) | 503.6 [371..663] | 558.4 | 225 % |
| 100 MB, 4 MB/s per conn, 20 ms | 22.6 [23..24] (5/7) | 25.6 [26..26] | 30.4 | 114 % |
| 50 MB, 16 MB/s shared, 20 ms | 14.6 [14..15] (6/7) | 15.6 [16..16] | 15.6 | 107 % |

Before Phase 16 the per-connection profile was IDM 22.4 against DKM
adaptive 18.1 (81 %). Every DKM run verified; IDM failures were 180 s
timeouts (P16-L5). These are local loopback results, not WAN results.

## Phase 14 performance guard (P1)

Paired A/B on the Phase 09 harness, same machine and protocol as Phase 09
(Windows 11 Pro 22631, i5-13500HX, NVMe `HFS512GEJ9X125N`, drive `D:`,
High Performance plan, Rust 1.91.1 release). Baseline: CLI built from
`bf63e3e` (before any Phase 14 engine change), SHA-256 `c833943f…4b4`.
Candidate: CLI from the Phase 14 tree, SHA-256 `1ff2c19d…e47`, no limit,
default profile. Round 0 warm-up excluded, alternating order, every output
SHA-256 verified. Raw runs: [phase-14-bench-runs.jsonl](phase-14-bench-runs.jsonl).

Run 1 (5 rounds, 66 records, 0 failed or unverified):

| Size | Mode | n base/cand | Baseline MB/s median [min..max] | Phase 14 MB/s median [min..max] | Δ median | RAM MiB base / cand |
|---|---|---:|---:|---:|---:|---:|
| 100MB | single | 5/5 | 345.5 [290.2..505.6] | 498.7 [309.2..638.7] | +44.4 % | 9.0 / 9.0 |
| 100MB | static | 5/5 | 345.0 [247.9..467.0] | 341.8 [270.0..386.5] | -0.9 % | 15.9 / 17.0 |
| 100MB | adaptive | 5/5 | 437.6 [290.7..599.3] | 451.7 [303.8..512.6] | +3.2 % | 11.1 / 10.9 |
| 1GB | single | 5/5 | 571.6 [515.4..784.4] | 649.7 [586.0..699.9] | +13.7 % | 9.0 / 9.2 |
| 1GB | static | 5/5 | 474.2 [338.6..561.0] | 356.1 [308.4..428.6] | -24.9 % | 17.7 / 17.7 |
| 1GB | adaptive | 5/5 | 499.7 [344.8..587.4] | 440.7 [375.5..615.6] | -11.8 % | 12.4 / 12.4 |

Run 2 (8 rounds, 1 GB only, 0 failed or unverified):

| Size | Mode | n base/cand | Baseline MB/s median [min..max] | Phase 14 MB/s median [min..max] | Δ median |
|---|---|---:|---:|---:|---:|
| 1GB (rerun) | static | 8/8 | 515.9 [394.9..609.0] | 484.7 [320.5..565.1] | -6.0 % |
| 1GB (rerun) | adaptive | 8/8 | 509.0 [333.4..569.5] | 472.7 [329.5..575.4] | -7.1 % |

Reading: medians move in both directions (single +14 % to +44 %, static
and adaptive −1 % to −25 % in run 1, −6 % and −7 % in run 2) and every
candidate range overlaps the baseline range; loopback-to-NVMe spread on this
machine is 30–50 % between runs of the same binary. With no limit the
added hot-path work is two relaxed atomic loads per received chunk. P1 is
recorded as within noise; a small (<10 %) static/adaptive cost at 1 GB cannot
be excluded by these runs and is tracked as P14-L9.

## Phase 09 download engine benchmarking and profiling

Run on Windows 11 Pro build 22631 x64, 13th Gen Intel Core i5-13500HX
(14 cores / 20 logical processors), 15.73 GiB RAM, NVMe `HFS512GEJ9X125N`,
drive `D:` NTFS (143.9 GiB free at start), High Performance power plan,
Rust 1.91.1 MSVC release, Node v26.15.0. Baseline CLI SHA-256:
`cf09da262987ae0c57cee02d826fc1f34d81d05fb9d89cd8a3c4bf36b9fe2927`.
All file sizes use decimal MB (10^6 bytes) and GB (10^9 bytes).

Protocol: separate Node loopback origin (`benchmarks/bench-server.mjs`),
`Cache-Control: no-store, no-cache, must-revalidate`, excluded `round=0`
warm-up, reversed/rotated mode order per round, independent streaming
SHA-256 + length verification on every output file, immediate deletion of
owned temp files. Totals: 168 records, 48 groups, 136 measured runs,
133 verified, 3 expected failures (`disconnects / single`), 0 skipped.
See [summary JSON](phase-09-summary.json), [summary CSV](phase-09-summary.csv),
[all runs CSV](phase-09-runs.csv), [sizes JSONL](phase-09-sizes.jsonl), and
[profiles JSONL](phase-09-profiles.jsonl).

### Size scaling (baseline HTTP/1.1 loopback)

Values are medians across `n=3` (10 MB, 100 MB, 1 GB) or `n=2` (5 GB, 10 GB)
measured runs after excluded 10 MB warm-up. `p95` is omitted (`null`) when
`n < 5`.

| Size | Mode | n (ok/fail) | Time ms | Avg MB/s [min..max] | Peak MB/s | TTFB ms | CPU % | RAM MiB | Disk MB/s | Retries | Idle ms |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 10 MB | single | 3/0 | 35.9 | 278.52 [194.7..289.9] | 1315.17 | 0.40 | 0.00 | 8.39 | 4551.2 | 0 | 0.0 |
| 10 MB | static | 3/0 | 40.8 | 245.12 [224.8..278.6] | 1641.77 | 0.94 | 3.83 | 10.53 | 3546.6 | 0 | 16.2 |
| 10 MB | dynamic | 3/0 | 38.7 | 258.19 [193.7..263.1] | 1922.12 | 0.92 | 1.51 | 10.57 | 3877.3 | 0 | 16.4 |
| 10 MB | adaptive | 3/0 | 36.6 | 272.90 [259.2..275.9] | 2628.54 | 0.36 | 0.00 | 9.62 | 4130.9 | 0 | 12.7 |
| 100 MB | single | 3/0 | 170.3 | 587.13 [457.6..627.3] | 988.75 | 0.23 | 1.96 | 8.41 | 4614.7 | 0 | 0.0 |
| 100 MB | static | 3/0 | 199.6 | 501.06 [495.8..501.4] | 795.91 | 0.90 | 1.17 | 17.13 | 1428.8 | 0 | 15.2 |
| 100 MB | dynamic | 3/0 | 188.9 | 529.40 [478.7..568.6] | 1015.82 | 0.89 | 0.75 | 16.35 | 1542.7 | 0 | 82.8 |
| 100 MB | adaptive | 3/0 | 197.0 | 507.55 [449.0..550.7] | 1219.93 | 10.56 | 1.40 | 10.38 | 2680.1 | 0 | 207.5 |
| 1 GB | single | 3/0 | 1123.4 | 890.15 [748.6..1020.1] | 1170.55 | 0.28 | 0.56 | 8.41 | 4091.2 | 0 | 0.0 |
| 1 GB | static | 3/0 | 3263.2 | 306.45 [259.2..333.7] | 938.60 | 0.99 | 0.68 | 16.93 | 455.2 | 0 | 21.3 |
| 1 GB | dynamic | 3/0 | 3210.7 | 311.46 [305.2..333.2] | 978.08 | 0.94 | 0.58 | 17.26 | 476.5 | 0 | 95.2 |
| 1 GB | adaptive | 3/0 | 2463.9 | 405.85 [309.1..485.5] | 1471.04 | 0.43 | 0.70 | 11.85 | 738.0 | 0 | 4386.6 |
| 5 GB | single | 2/0 | 7503.1 | 666.41 [662.9..669.9] | 1329.69 | 0.60 | 0.62 | 8.64 | 2522.8 | 0 | 0.0 |
| 5 GB | static | 2/0 | 18499.7 | 271.54 [253.0..290.1] | 1629.86 | 1.23 | 0.40 | 17.00 | 365.8 | 0 | 1224.2 |
| 5 GB | dynamic | 2/0 | 18337.5 | 272.74 [268.2..277.3] | 1487.60 | 1.13 | 0.33 | 17.27 | 363.7 | 0 | 352.5 |
| 5 GB | adaptive | 2/0 | 16190.8 | 313.79 [274.3..353.3] | 1149.33 | 0.65 | 0.44 | 15.24 | 447.8 | 0 | 11392.1 |
| 10 GB | single | 2/0 | 14084.1 | 710.22 [698.3..722.2] | 1250.55 | 0.59 | 0.68 | 8.74 | 3218.8 | 0 | 0.0 |
| 10 GB | static | 2/0 | 38122.5 | 262.31 [261.5..263.1] | 1944.31 | 0.91 | 0.41 | 16.63 | 355.2 | 0 | 20.0 |
| 10 GB | dynamic | 2/0 | 37376.3 | 267.55 [266.9..268.2] | 1728.02 | 0.96 | 0.39 | 17.29 | 366.8 | 0 | 471.6 |
| 10 GB | adaptive | 2/0 | 34164.5 | 292.74 [289.2..296.3] | 1890.05 | 0.46 | 0.49 | 13.97 | 411.5 | 0 | 33154.2 |

### Network, fault, and HTTP/2 profiles (baseline, n=3 per mode)

| Profile | Size | Mode | ok/fail | Time ms | Avg MB/s [min..max] | TTFB ms | Retries | Notes |
| --- | ---: | --- | ---: | ---: | ---: | ---: | ---: | --- |
| per-request-cap | 10 MB | single | 3/0 | 2602.9 | 3.84 [3.8..3.9] | 63.18 | 0 | 4 MB/s cap, 20 ms latency |
| per-request-cap | 10 MB | static | 3/0 | 464.8 | 21.51 [20.9..21.8] | 45.08 | 0 | 5.6x faster than single |
| per-request-cap | 10 MB | dynamic | 3/0 | 460.9 | 21.70 [21.5..21.9] | 45.91 | 0 | 5.6x faster than single |
| per-request-cap | 10 MB | adaptive | 3/0 | 1149.2 | 8.70 [8.5..8.7] | 61.80 | 0 | Short transfer limits ramp |
| aggregate-cap | 10 MB | single | 3/0 | 678.5 | 14.74 [14.7..14.9] | 31.93 | 0 | 16 MB/s shared bucket |
| aggregate-cap | 10 MB | static | 3/0 | 719.5 | 13.90 [13.8..14.0] | 31.13 | 0 | Shared cap respected |
| aggregate-cap | 10 MB | dynamic | 3/0 | 721.8 | 13.85 [13.7..13.9] | 30.88 | 0 | Shared cap respected |
| aggregate-cap | 10 MB | adaptive | 3/0 | 719.5 | 13.90 [13.9..14.0] | 30.63 | 0 | Shared cap respected |
| slow-segment | 16 MB | single | 3/0 | 5375.5 | 2.98 [3.0..3.0] | 24.63 | 0 | First socket capped at 3 MB/s |
| slow-segment | 16 MB | static | 3/0 | 727.6 | 21.99 [16.0..22.1] | 12.37 | 0 | 7.4x faster than single |
| slow-segment | 16 MB | dynamic | 3/0 | 729.7 | 21.93 [21.4..22.0] | 7.37 | 0 | Work stealing enabled |
| slow-segment | 16 MB | adaptive | 3/0 | 723.4 | 22.12 [21.3..22.3] | 5.89 | 0 | 7.4x faster than single |
| overload-429-503 | 10 MB | single | 3/0 | 3063.4 | 3.26 [3.2..3.3] | 15.72 | 1 | Recovered from 503 |
| overload-429-503 | 10 MB | static | 3/0 | 2376.0 | 4.21 [4.2..4.2] | 18.76 | 5 | 429 burst + 503 recovered |
| overload-429-503 | 10 MB | dynamic | 3/0 | 2370.3 | 4.22 [4.2..4.2] | 20.42 | 5 | 429 burst + 503 recovered |
| overload-429-503 | 10 MB | adaptive | 3/0 | 2620.4 | 3.82 [3.8..3.8] | 23.93 | 1 | Avoided 429 burst (1 retry) |
| disconnects | 10 MB | single | 0/3 | — | — | — | — | Expected: serial cannot resume mid-body |
| disconnects | 10 MB | static | 3/0 | 158.4 | 63.13 [59.9..64.8] | 1.39 | 2 | Both disconnects recovered |
| disconnects | 10 MB | dynamic | 3/0 | 153.9 | 64.96 [59.8..67.8] | 1.53 | 2 | Both disconnects recovered |
| disconnects | 10 MB | adaptive | 3/0 | 165.3 | 60.50 [59.5..69.2] | 0.67 | 2 | Both disconnects recovered |
| range-unsupported | 10 MB | all 4 | 3/0 each | 53.7–60.1 | 166.40–186.30 | 0.43–0.49 | 0 | Fell back to 1 worker |
| https-http2 | 100 MB | single | 3/0 | 242.3 | 412.64 [398.3..438.2] | 0.90 | 0 | HTTP/2 negotiated (3/3) |
| https-http2 | 100 MB | static | 3/0 | 298.3 | 335.24 [327.1..356.6] | 2.91 | 0 | HTTP/2 negotiated (3/3) |
| https-http2 | 100 MB | dynamic | 3/0 | 293.7 | 340.52 [337.2..378.5] | 2.87 | 0 | HTTP/2 negotiated (3/3) |
| https-http2 | 100 MB | adaptive | 3/0 | 301.5 | 331.68 [314.3..351.9] | 1.06 | 0 | HTTP/2 negotiated (3/3) |

### Profiling and root-cause bottleneck analysis

See [profile JSON](phase-09-profile.json). WPR/ETW capture was requested
with `-UseWpr` and honestly recorded `wpr_reason: "requires_administrator"`
because the shell was not elevated; run
`pwsh -NoProfile -File benchmarks/profile-windows.ps1 -UseWpr` in an
elevated Administrator shell for `.etl` capture.

1. **Interleaved multi-offset NTFS writes (dominant bottleneck on >=1 GB)**:
   - On `size-10GB`: `single` spent `3,113 ms` writing (`3,218.8 MB/s`),
     whereas `static` spent `28,160 ms` writing (`355.2 MB/s`, 73.9% of
     total 38.1 s — **9.0x slower**).
   - Controlled worker-count check on 1 GB showed a monotonic cliff:
     1 worker = 397 ms, 2 workers = 1,235 ms, 4 workers = 1,758 ms,
     8 workers = 2,412 ms (6.1x slower).
   - `--preallocate` did **not** eliminate this penalty (`grow-256k-2`:
     1,917 ms vs `prealloc-256k`: 1,885 ms; `grow-1024k`: 1,234 ms vs
     `prealloc-1024k`: 1,573 ms).
2. **Post-transfer SHA-256 re-read on multi-connection downloads**:
   - `verify_ms` scaled linearly at ~605–628 ms/GB (`613 ms` on 1 GB,
     `3,473 ms` on 5 GB, `6,735 ms` on 10 GB — ~18–19% of total time).
     `single` hashes inline during streaming (`verify_ms = 0`).
3. **Assembly copies and FIFO stalls**:
   - Nearly 100% of loopback payload bytes passed through assembly vectors
     because HTTP/1.1 emitted 64 KiB chunks while `block_bytes` defaulted to
     256 KiB. Queue stalls reached `38,145` on 10 GB `static` because the
     2-slot FIFO blocked behind the slower multi-offset writer.
4. **CPU headroom**: total process CPU stayed under ~1.5% across 20 logical
   processors (4–36% of a single core), showing I/O and NTFS behavior—not
   CPU saturation—dominated loopback throughput.

### Paired optimization A/B experiments

Five alternating pairs per configuration against `work/p09-baseline-cli.exe`
after excluded 10 MB warm-up. See [optimization A/B JSONL](phase-09-opt-ab.jsonl)
and [block size A/B JSONL](phase-09-block-ab.jsonl).

- **v1 (`multi_thread(4)` + `Body::next_chunk` coalescing + inline Span-0 hash + 50 ms watch throttle + skip redundant seek + 1 MiB verify buffer)**:
  reduced `verify_ms` by 15.6–35.5%, but regressed `size-1GB single`
  (1/5 wins, -9.5% median paired gain) and `size-1GB dynamic` (1/5 wins,
  -7.7%). Reverted `multi_thread(4)`.
- **v2 (same as v1 with `current_thread`)**: still reduced `verify_ms`
  (14.2–17.1% on 1 GB), but regressed `size-1GB static` (0/5 wins, -19.5%,
  `write_ms` 1,639 -> 2,548 ms) and `size-1GB single` (1/5 wins, -10.1%)
  due to interleaving inline SHA-256 work on the single writer thread.
  Reverted inline Span-0 hashing, `Body::next_chunk` coalescing, and 50 ms
  watch throttling.
- **v3 (kept: skip redundant `seek` when `file_pos == offset` + up to 1 MiB sequential read buffer in `verify`)**:
  improved 6 of 8 workloads (`100MB single`: 3/5, +13.0%; `100MB dynamic`:
  3/5, +8.4%; `100MB adaptive`: 3/5, +1.4%; `1GB single`: 3/5, +9.0%;
  `1GB static`: 4/5, +18.0%; `1GB adaptive`: 4/5, +20.1%; `100MB static`:
  2/5, -1.2%; `1GB dynamic`: 1/5, -18.6% due to NTFS jitter). Zero new
  dependencies and zero changes to `ADR-008` or durable recovery paths.
- **Block size (`--block-kib 256` vs `1024`)**:
  - `100MB single`: 160 ms vs 184 ms (1024 KiB wins 2/5, -4.0%)
  - `100MB static`: 266 ms vs **223 ms** (1024 KiB wins **5/5**, **+12.5%**, stalls 379 -> 92)
  - `1GB single`: 1,842 ms vs 2,027 ms (1024 KiB wins 1/5, -10.1%)
  - `1GB static`: 4,215 ms vs **3,288 ms** (1024 KiB wins **5/5**, **+23.0%**, stalls 3,810 -> 957)
  - Decision: keep `256 KiB` as the global default and recommend
    `--block-kib 1024` as a workload-specific tuning flag for >= 100 MB–1 GB
    multi-connection downloads.

### IDM controlled comparison status

IDM was detected on this machine (`IDMan.exe`), but no automated IDM run was
executed and **no IDM benchmark data was fabricated**. Follow
[IDM-BENCHMARK-GUIDE.md](IDM-BENCHMARK-GUIDE.md) to run matched alternating
manual trials and import verified CSV/JSON results via
`benchmarks/idm-import.mjs`.

## Phase 07 recovery measurements

The [Windows release fault log](phase-07-checks.txt) covers a 12,583,043-byte
loopback fixture split three ways. Windows terminated a child after the first
committed checkpoint and again inside a later replacement transaction.
Both recoveries reported 4,194,304 durable bytes and requested 8,388,739
payload bytes, excluding the one-byte probe. Both outputs passed independent
SHA-256 verification. Two more children stopped after intent and after
rename. Reopening completed both without payload requests.

The WAL isolation test reads the prior committed state while a second
connection holds an uncommitted update. This evaluates snapshot visibility
and rollback behavior. No WAL throughput comparison or power-loss guarantee
is inferred. The separate 4 GiB regression uses the transient engine.

## Phase 06 review regression runs

Use the Phase 06 fixture and hardware described below. The review reran
the full matrix and large profile with -Rounds 2, rotating order, excluding
round zero only. All [75 matrix runs](phase-06-review-disk.jsonl) and
[three large runs](phase-06-review-large.jsonl) verified independently.
The [summary](phase-06-review-summary.txt) includes timing spread, working
set, CPU estimates, allocation counts, copy volume and latency. This short
rerun checks behavior. Do not use two samples to change defaults.

With 256 KiB blocks, the normal workload used a median of five assembly
allocations versus 517 fresh. The delayed writer saw a median 257 full
queue observations. The 1 GiB + 7 byte run had a median 11.80 MiB process
peak and 461.08 MiB/s, spanning 372.4 to 549.7 MiB/s. Direct and queued
sinks measured 692.18 and 693.50 MiB/s. Timing is sensitive to host load.

The driver now records the planned repetitions and bounds each child
process to 120 seconds. The summary validates all expected groups,
sequential rounds, positive durations and rates, finite counters and
verification flags before producing output. Legacy rows without a round
count use the original five-repetition protocol.

The [paired CLI rerun](phase-06-review-cli.jsonl) compares the original
Phase 06 executable (baseline true) with the reviewed executable using
the 128 MiB fixed-mode protocol below. All 24 outputs verified. Five
measured pairs per setting after warmup yielded single-worker medians
of 795.84 and 667.21 MiB/s and eight-worker medians of 479.44 and
514.15 MiB/s respectively. Serial ranges overlapped (441.79–808.10 and
537.32–788.28 MiB/s). Single-worker parity remains unresolved.

## Phase 06 disk and payload buffers

Windows 11 Pro 22631 x64, i5-13500HX (20 logical processors), 15.7 GiB
visible RAM, High Performance, HFS512GEJ9X125N NVMe, D: NTFS with 4 KiB
clusters. C: and D: share that drive. No HDD or SATA SSD was present.
Windows caching was enabled. Background load was uncontrolled. No cache
flush between trials. Stable Rust 1.91.1 release with Cargo.lock.

Run the [PowerShell driver](../benchmarks/disk.ps1) from the root as in
[Development](DEVELOPMENT.md). One fresh test process per trial, rotating
and reversing order. Exclude only round zero per case. All 150 trials
including 25 warmups passed independent length and SHA-256 checks. See
[raw rows](phase-06-disk.jsonl), [all metrics and min/max](phase-06-summary.txt)
and [analysis](../benchmarks/disk-summary.mjs).

The in-process HTTP/1.1 loopback origin serves a deterministic 65,521-byte
pattern without TLS, shaping or induced loss. The release engine performs
real requests, writes, digest verification, final sync and publication.
Throughput covers submission through publication. An independent reread
follows timing. Serial uses one request for 128 MiB + 7 bytes. Normal uses
up to four workers for the same object. Multi starts four jobs of
32 MiB + 7 bytes each on one engine. Slow uses 64 MiB + 7 bytes and requests 2 ms
of additional sleep per write on the writer thread. This models per-call
latency and inherently rewards larger writes. No retries were observed.

| Block KiB | Serial MiB/s | Normal MiB/s | Multi MiB/s | Slow MiB/s | Multi peak MiB |
| --------- | ------------ | ------------ | ----------- | ---------- | -------------- |
| 64        | 494.86       | 295.80       | 633.05      | 22.73      | 16.61          |
| 128       | 551.17       | 308.23       | 640.35      | 42.84      | 17.71          |
| 256       | 578.33       | 298.23       | 638.66      | 75.63      | 21.15          |
| 512       | 560.65       | 367.39       | 707.68      | 115.31     | 26.13          |
| 1024      | 533.32       | 354.45       | 714.49      | 177.39     | 35.70          |

Values are five-run medians. Peak working set and CPU include the whole
test process, fixture and verification. The driver polls at 5 ms. CPU is
sampled processor time divided by process wall time and logical processors,
weighted by process duration across repetitions. Windows reported zero CPU
ticks for 22 of 125 short samples. These percentages are coarse and can
undercount work. Avoid ranking variants by CPU. An earlier pilot stopped on
a zero reading for a 16 MiB delayed case. The retained matrix uses 64 MiB
for all delayed cases and preserves zero readings.

Write latency is elapsed time inside write_all including injected delay,
excluding seek, hash and sync. At 256 KiB the median per-run means were
75.38, 308.69, 567.33 and 2890.90 microseconds for serial, normal, multi
and slow respectively. Sync time is separate and summed across jobs.
Queue full counts sends that observed zero free slots before enqueue.
The delayed 256 KiB case observed a median 257 full-queue events.

### Decisions from the controlled variants

- Keep 256 KiB as the general default. Larger blocks improved delayed and
  concurrent throughput while increasing working set and write latency.
- Pool assembly vectors. At 256 KiB normal used 5 vector allocations versus
  517 fresh (99.0% fewer, including digest scratch). Throughput was 298.23
  versus 307.02 MiB/s with overlapping ranges. The benefit is allocation
  count. These counters exclude HTTP, fixture and allocator internals.
- Forcing early flush to pass through 32 KiB and larger chunks reduced
  assembly copies from 128 to 125.22 MiB but raised allocations to 16.
  Keep aligned and final chunk forwarding. Leave aggressive bypass test-only.
- Explicit reservation reached 334.28 MiB/s versus 298.23 with growth.
  Keep it optional given the untrusted length, storage cost and limited
  scope of a single local filesystem.
- A separate Windows sink microbenchmark used four fixed producers, a
  128 MiB immutable fixture, disjoint 256 KiB offsets, preallocation and
  one final sync. Four direct seek_write callers reached 945.32 MiB/s
  versus 945.65 for a two-slot FIFO with one owner. Mean operation latency
  including positioning was 330.17 versus 110.57 microseconds. Concurrent
  calls can overlap. Fixture memory dominates both peaks. This experiment
  excludes HTTP. Keep the dedicated writer for its ordering guarantees.

### Larger transfer and CLI comparisons

The [large run](phase-06-large.jsonl) uses normal settings with 256 KiB
blocks and 1 GiB + 7 bytes. Six of six hashes matched, including warmup.
Five measured runs had median throughput 351.65 MiB/s (312.9–483.5),
12.33 MiB median peak working set, 7 assembly allocations and 349.48 us
mean write latency at the median. The duration-weighted process CPU
estimate was 0.27% of all 20 logical processors. Treat that counter
as indicative only. The separate [4 GiB test](phase-06-checks.txt)
verified 4,295,032,835 bytes on the same NVMe.

For CLI comparison, set VDM_BASELINE to the reviewed Phase 05 binary and
run node benchmarks/workers.mjs twice. See [first](phase-06-cli.jsonl)
and [second](phase-06-repeat.jsonl) batches. Each alternated order with
one warmup pair and five measured pairs per setting. The fixed-mode
128 MiB Node loopback benchmark times spawn to exit. All 48 hashes matched.

| Workers | Batch | Reviewed MiB/s | P06 MiB/s | P06 faster pairs |
| ------- | ----- | -------------- | --------- | ---------------- |
| 1       | 1     | 525.60         | 452.17    | 3/5              |
| 1       | 2     | 352.42         | 343.91    | 1/5              |
| 8       | 1     | 342.94         | 389.61    | 5/5              |
| 8       | 2     | 334.15         | 440.47    | 4/5              |

The marginal single-worker medians fell in both batches. Variation across
batches is substantial. Keep the serial regression risk open. The local
eight-worker results do not establish a general performance improvement.

## Phase 00–05 review on Windows x64

The [paired runs](review-ab.jsonl) compare the Phase 05 release CLI
(baseline true) with the reviewed release CLI on the same 128 MiB HTTP
loopback fixture in fixed mode. Timing includes process startup and exit.
Order alternated by round. Exclude round zero from each median. All 112
outputs including warmups and the [repeat runs](review-repeat.jsonl)
passed external SHA-256 verification.

| Workers | Pairs | Baseline MiB/s | Reviewed MiB/s | Reviewed wins |
| ------- | ----- | -------------- | -------------- | ------------- |
| 1       | 5     | 523.29         | 434.02         | 2             |
| 4       | 5     | 315.94         | 312.17         | 3             |
| 8       | 5     | 338.72         | 337.75         | 1             |
| 16      | 5     | 390.49         | 386.32         | 3             |
| 32      | 5     | 387.22         | 361.58         | 2             |
| 1       | 12    | 474.39         | 348.24         | 7             |
| 32      | 12    | 355.23         | 357.63         | 7             |

The repeated single-worker run had a lower marginal median but a positive
median paired change (+4.70%). Large swings in both directions leave the
single-worker performance risk open.

On the [16 MiB segmentation fixture](review-split.jsonl) with four slots,
stealing reduced median time by 74.56% for uneven service and 36.39% for
persistent skew. Uniform service took 2.11% longer. The separate
[admission fixture](review-connections.jsonl) measured fixed and adaptive
medians of 279.43 and 809.17 ms on an open origin, then 2337.11 and
792.32 ms under a three-request cap with five and zero 429s respectively.
These local workloads do not establish WAN or IDM performance.

## Phase 05 request admission and connection reuse

The [plan and checks](phase-05-checks.txt) favor adaptive admission on
constrained servers if it reduces overload attempts or failures. The
[pilot](phase-05-pilot.jsonl) preceded endpoint instrumentation. Results
below use the [final run](phase-05-connections.jsonl) only.

Windows 11 x64 build 22631, Core i5-13500HX, 16 GB RAM, NTFS on NVMe,
High Performance, Rust 1.91.1 MSVC release. The Rust fixture runs on
HTTP/1.1 loopback. No TLS, injected packet loss, cache reset or background
load control. Each cell has one warm-up followed by five measurements.
Reverse variant order on odd rounds. Time Engine::download through
publication, including the in-engine digest. Outside timing, compare
the digest with generated source data and hash the published file again.
All 42 rows passed with no exclusions. Times in ms show median and range.

| Origin  | Admission |                      Time | Accepted TCP sockets | 429s per run | Retries per run |
| ------- | --------- | ------------------------: | -------------------: | -----------: | --------------: |
| Open    | Fixed     |    270.39 (264.52–271.03) |                    8 |            0 |               0 |
| Open    | Adaptive  |    771.45 (763.37–775.16) |                    3 |            0 |               0 |
| Limited | Fixed     | 2284.99 (2277.81–2291.80) |                    8 |            5 |               5 |
| Limited | Adaptive  |    771.85 (767.64–779.28) |                    3 |            0 |               0 |

Both modes use eight fixed ranges on 8 MiB, each paced at 4 MiB/s.
The fixture allows three simultaneous payload requests in the limited
profile, with 429 and a one-second Retry-After above that. Both modes
honor overload. The shared test retry budget is 12 to let the fixed
burst recover. The default budget of two would not cover five rejections.
The adaptive controller opened two slots, peaked at three active requests
and raised its target to four near the end. It reduced median time by
66.22% on the limited origin but was slower on the open origin. Keep
adaptive admission as the conservative default and allow a known fixed
limit. These are local results for a short transfer.

| HTTP idle retention | TCP keepalive | Second transfer time | TCP sockets across two transfers |
| ------------------- | ------------- | -------------------: | -------------------------------: |
| 20 ms               | 15 s          |  22.06 (20.79–22.38) |                                2 |
| 30 s                | 15 s          |     4.56 (3.55–4.76) |                                1 |
| 30 s                | Disabled      |     4.37 (3.71–5.57) |                                1 |

Each pool trial primes a fresh engine with a 16 KiB serial download,
waits 100 ms, then times a second 16 KiB download. Each accepted socket
incurs a 15 ms fixture delay. Server counts include priming. Client metrics
cover the second transfer. Both long-retention variants reused one socket.
Choose 30 seconds as a configurable retention window. The experiment
supports retention across the gap but cannot identify an optimal expiry
or compare actual TCP probes over a 15-second outage. Keep the locked
client's 15-second TCP setting. See [reproduction](../benchmarks/README.md).
CPU, memory and disk counters were outside this timing experiment.

## Phase 04 static versus dynamic segmentation

The [predeclared plan and checks](phase-04-checks.txt) require at least
15% lower median elapsed time and four paired wins out of five on the
uneven profile with no integrity failures. The [pilot](phase-04-pilot.jsonl)
covered uneven and uniform rates. A third profile was then added to check
whether the benefit survives throttling both replacement requests. The
table uses only the [final build trials](phase-04-adaptive.jsonl).

Windows 11 x64 build 22631, Core i5-13500HX, 16 GB RAM, NTFS on NVMe,
High Performance plan, Rust 1.91.1 MSVC release, Node 26.15.0. Four slots,
16 MiB deterministic data over HTTP/1.1 loopback with strong ETag. No TLS,
added latency, packet loss or cache reset. Background load uncontrolled.
Each profile ran a warm-up pair and five measured pairs, alternating order.
The CLI used defaults plus four workers, a trusted digest and, for adaptive
runs, --dynamic. Measure launch through exit including probe, sync, hash
and publication. Recheck size and SHA-256 outside the timer. All 36 runs
passed with zero retries. No exclusions. See [commands](../benchmarks/README.md).

- Uneven limits the first payload socket to 4 MiB/s, all others to 32.
  Releasing the slow socket can itself improve throughput.
- Uniform targets 32 MiB/s on every connection.
- Persistent caps each request starting in the first quarter at 4 MiB/s,
  including both successors. Other requests target 32 MiB/s. This models
  independent limits per request, not an aggregate cap.

Elapsed time in ms, median (min to max). Tail is median first-to-last
completion time in ms. Idle is median total idle worker time in ms.

| Profile    | Static                    | Dynamic                | Paired wins | Median reduction | Tail static / dynamic | Idle static / dynamic |
| ---------- | ------------------------- | ---------------------- | ----------: | ---------------: | --------------------: | --------------------: |
| Uneven     | 1058.40 (1055.14–1088.12) | 241.12 (239.07–244.18) |         5/5 |           77.22% |        875.20 / 60.90 |      2625.29 / 121.30 |
| Uniform    | 181.34 (180.29–193.55)    | 181.09 (179.26–185.30) |         3/5 |            0.14% |           0.28 / 0.28 |           0.55 / 0.50 |
| Persistent | 1044.91 (1039.89–1055.08) | 650.80 (635.79–654.70) |         5/5 |           37.72% |       874.74 / 470.08 |      2623.45 / 939.09 |

Each uneven and persistent dynamic trial split once, increasing payload
requests from four to six. The fixture offered 262,134 extra bytes per
such run. This counts application data offered to the stream, not wire
traffic. The measured peak imbalance was 3.75 MiB in both modes on these
profiles. Uniform runs never split and show no clear advantage. Keep
adaptive scheduling opt-in. These small local samples do not predict WAN
performance or compare against IDM. CPU, peak memory and OS disk counters
were outside this timing experiment.

## Phase 03 fixed worker counts

Measure end-to-end release CLI throughput against a Node 26.15.0 HTTP/1.1
loopback origin on Windows 11 x64 build 22631, Core i5-13500HX, 16 GB RAM,
NTFS on NVMe, High Performance power plan, Rust 1.91.1 MSVC. The origin
serves a deterministic 128 MiB buffer with a strong ETag. No shaping, TLS
or cache resets. Background activity was uncontrolled.

Each mode had one warm-up, then five measured runs with rotated order.
Elapsed time spans process launch through exit, including probes, writes,
sync, hashing and publication. Serial mode hashes during transfer. Parallel
mode reads the assembled file again in order. A separate size and SHA-256
check after timing passed for all 30 runs. No retries or excluded failures.

| Requested workers | Median MiB/s | Min MiB/s | Max MiB/s |
| ----------------: | -----------: | --------: | --------: |
|                 1 |       623.72 |    558.83 |    767.30 |
|                 4 |       411.14 |    314.12 |    431.00 |
|                 8 |       453.06 |    303.57 |    463.70 |
|                16 |       481.66 |    274.41 |    500.08 |
|                32 |       498.49 |    383.94 |    526.81 |

The server observed each requested level of concurrent payload responses
at least once, excluding probes. Serial mode had the highest median on
this host. Loopback does not establish the best WAN setting or relative
performance against IDM. Keep the requested default of eight for now.
See [reproduction steps](../benchmarks/README.md), [raw measurements](phase-03-workers.jsonl)
and [source and binary hashes](phase-03-checks.txt).

## Phase 02 memory and integrity check

Goal: test whether the release CLI accumulates the payload in memory. The
predeclared limit was less than 32 MiB of peak working set growth from 8 MiB
to 4 GiB plus one byte. Two intermediate sizes were added for the final run.
One fresh process per size, in ascending order. No excluded trials, explicit
warm-up, traffic shaping or cache reset. Windows 11 x64, Core i5-13500HX,
approximately 16 GB RAM, NTFS on NVMe, Rust 1.91.1 MSVC release build.
The server streamed a repeated 0x5A byte over HTTP/1.1 loopback. No TLS,
parallel ranges or retries. Power mode and background load were uncontrolled.

| Payload        | Observed peak working set in bytes | SHA-256 and final length |
| -------------- | ---------------------------------: | ------------------------ |
| 8 MiB          |                          9,035,776 | Match                    |
| 128 MiB        |                          9,195,520 | Match                    |
| 1 GiB          |                          9,220,096 | Match                    |
| 4 GiB + 1 byte |                          9,359,360 | Match                    |

The largest observed increase was 323,584 bytes. This is a process memory
regression check, scoped to the tested setup. It excludes the fixture process,
OS file cache and test harness. No speed conclusion or IDM comparison follows.
See [reproduction](../benchmarks/README.md) and [raw results](phase-02-checks.txt).

## Design a run

1. State the question, workload, metric definitions, success thresholds,
   warm-up policy, repetition count and exclusion rules before collecting data.
2. Record the source revision, release build settings, dependency versions,
   Windows build, CPU, RAM, disk, filesystem, power mode and background load.
3. Use an authorized controlled server. Record object size and reference
   digest, protocol, TLS settings, server limits, range behavior, bandwidth,
   latency, loss, cache state and destination storage.
4. Exercise single and concurrent transfers, small and large files, range
   support and fallback, throttling, interruptions and recovery. Separate
   network-limited and disk-limited workloads.

## Compare with IDM

Record both product versions and settings. Use the same machine, server,
object, network profile, cache policy, destination conditions, job count,
connection limits and timing boundaries. Alternate run order and run one
product at a time. Reset local state between trials except for deliberately
prepared recovery tests. Record deviations and keep unmatched trials separate.

Do not claim parity or superiority on unmatched runs. Define a practical
equivalence margin and uncertainty method before a parity test. Limit any
conclusion to the measured workload and report inconclusive results openly.

## Measure and retain evidence

- Measure elapsed time with a monotonic clock from submission to successful
  publication. Compute useful throughput as verified payload bytes divided by
  elapsed seconds. Report retries and retransmitted bytes separately.
- Record peak memory, CPU utilization, disk activity, active connections,
  cancellation latency and time to resume. Specify units and sampling methods.
- Verify final length and digest independently. Keep timeouts, corruptions and
  failed runs in the failure count. Exclude them from successful throughput
  summaries and show the denominator for each metric.
- Retain sanitized per-run data, exact commands, configuration, run order,
  timestamps, sample counts and analysis scripts. Report medians and spread.
  Report tail percentiles only when sample size supports them.
- Link results and limitations from [Progress](PROGRESS.md). Record confirmed
  defects in [Known issues](KNOWN_ISSUES.md). Never publish credentials,
  private download URLs or authentication headers.
