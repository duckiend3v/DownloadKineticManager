# Phase 09 benchmark plan

Use the release transient CLI and its Rust tracing, a separate Node loopback
origin and Windows process counters. No desktop changes, IDM automation,
durable-mode claims or changes to the Phase 08 status. Compare fixed serial,
eight fixed ranges, dynamic splitting with fixed admission, and adaptive
admission with fixed ranges. Use decimal MB and GB. Run one excluded 10 MB
warm-up per mode, reverse order on even rounds, measure at least two rounds
per size, and retain every attempt. Use median and min/max, never infer
tail latency from two observations. Repeat network profiles separately.

Require correct protocol and SHA-256 from the generator, engine and independent
file read. Count failures separately, cap run time and disk use, and release
only owned files. Record monotonic elapsed time, rates, CPU, working set,
write and verification costs, request timing, retries, idle time and splits.
Test fixtures, shaping, TLS negotiation, fault handling, statistics and
manual import. Retain JSON and CSV with environment and source evidence.
Use measured workload-specific settings. Require consistent paired gains
above 5% before changing a default. Loopback and filesystem cache can distort
throughput. Require separate matched and alternating trials for IDM.

## Scope and exclusions

- Included: local reproducible server (`benchmarks/bench-server.mjs`), local
  ECDSA P-256 CA + leaf TLS generator (`benchmarks/tls-cert.mjs`), automated
  Windows runner (`benchmarks/run-benchmark.ps1`), profiling harness
  (`benchmarks/profile-windows.ps1`), statistical aggregator and JSON/CSV
  exporter (`benchmarks/summarize-benchmark.mjs`), strict manual IDM importer
  (`benchmarks/idm-import.mjs`, `benchmarks/idm-template.csv`), manual IDM
  guide (`docs/IDM-BENCHMARK-GUIDE.md`), integration tests
  (`tests/benchmark-suite.test.mts`), telemetry fields (`probe_time`,
  `publish_time`), paired optimization experiments, and retained results.
- Excluded: desktop UI changes, browser extension changes, media processing,
  automated IDM execution, fabricated IDM results, durable-mode benchmarks,
  and Phase 08 status changes.

## Retained evidence

- [Size suite raw JSONL](phase-09-sizes.jsonl) (56 rows: 10 MB, 100 MB, 1 GB, 5 GB, 10 GB)
- [Profile suite raw JSONL](phase-09-profiles.jsonl) (112 rows across 7 network/fault/HTTP2 profiles)
- [Summary JSON](phase-09-summary.json), [Summary CSV](phase-09-summary.csv), [Runs CSV](phase-09-runs.csv)
- [Windows profiling report](phase-09-profile.json) (baseline and final; WPR non-admin status recorded)
- [Paired optimization A/B raw JSONL](phase-09-opt-ab.jsonl) (v1, v2, v3)
- [Block size A/B raw JSONL](phase-09-block-ab.jsonl) (256 KiB vs 1024 KiB)
- [Verification checks and hashes](phase-09-checks.txt)
- [Manual IDM benchmark guide](IDM-BENCHMARK-GUIDE.md)
