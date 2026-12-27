# DKM benchmark report

This report summarizes the measurements behind the first release. The full
protocol, every run and the raw rows are in [Benchmarks](BENCHMARKS.md) and
[phase-16/](phase-16/).

## Environment

| Item | Value |
|---|---|
| OS | Windows 11 Pro 22631 |
| CPU / RAM | Intel i5-13500HX (20 logical), 15.7 GiB |
| Disk | NVMe `HFS512GEJ9X125N` (DRAM-less), `D:` NTFS |
| DKM | Phase 16 release CLI (Rust 1.91.1), default settings |
| IDM | 6.43 build 21, trial, default settings |
| Network | Local loopback HTTP/1.1 server ([bench-server.mjs](../benchmarks/bench-server.mjs)) |
| Date | 2026-12-27 |

## Method

- Same server instance, file, destination folder and machine for both
  products; one product at a time; the order is reversed every round, with
  a 4 s pause between runs; 7 measured rounds after a warm-up.
- DKM is timed from process start to exit; IDM from the command until the
  final file is complete and released (including its copy from its
  temporary folder, which is part of its normal behavior).
- Every DKM output was verified by SHA-256 outside the timer. Failed runs
  count as failures and are excluded from medians.
- Values are medians with [min..max] in MB/s.

## IDM comparison

| Profile | IDM (ok/n) | DKM adaptive | DKM static 8 | DKM adaptive / IDM |
|---|---:|---:|---:|---:|
| 100 MB, loopback | 163.8 [162..183] (7/7) | 607.5 [522..661] | 608.7 | 371 % |
| 1 GB, loopback | 224.3 [128..410] (7/7) | 503.6 [371..663] | 558.4 | 225 % |
| 100 MB, 4 MB/s per connection, 20 ms | 22.6 [23..24] (5/7) | 25.6 [26..26] | 30.4 | 114 % |
| 50 MB, 16 MB/s shared, 20 ms | 14.6 [14..15] (6/7) | 15.6 [16..16] | 15.6 | 107 % |

IDM failed 4 of 28 runs with a 180 s timeout and no visible progress; the
cause was not visible to the harness.

## DKM on its own (1 GB, 5 rounds)

| Mode | MB/s | Peak working set |
|---|---:|---:|
| Single connection | 772.1 | 11.5 MiB |
| Static 8 connections | 480.3 [396..581] | 25.5 MiB |
| Adaptive (default) | 520.6 | 18.4 MiB |

A 4 GiB + 3 B download was verified byte for byte in 19.0 s
(`large_real_file`). CPU stayed under 1 % of the 20 logical processors.

## What these results do not show

- They are loopback runs on one machine with one SSD. Real internet
  servers, CDNs, TLS, HTTP/2, Wi-Fi, HDDs and other machines were not
  measured. They do not establish that DKM is faster than IDM on the
  internet.
- With a shared bottleneck every connection count reaches the same cap;
  more connections help only when a server limits each connection.
- Multi-connection writes to one file are 2–5x slower than a single
  stream on this SSD (cause not established), and the SHA-256 check costs
  about 0.48 s per GB. See [Known limitations](LIMITATIONS.md).

## Reproducing

Follow [Benchmarks](BENCHMARKS.md#design-a-run) and
[IDM benchmark guide](IDM-BENCHMARK-GUIDE.md):
`benchmarks/run-benchmark.ps1` for DKM alone and
`benchmarks/idm-compare.ps1` for the alternating comparison.
