# Phase 16 - Final performance optimization

Status: complete for the measured loopback profiles; WAN performance not
measured. Requested on 2026-12-27; reviewed the same day (P16-R1..R5).

## Scope

Rerun the baseline, analyze network, memory, disk, runtime and frontend
costs, optimize in small groups with before/after measurements, evaluate
the release profile and worker counts 1-64, tune adaptive defaults from
data and compare with IDM under matched conditions.

Exclusions: no new features; no stack change; no `unsafe`; no change to
the integrity design (full-file SHA-256 and the durable journal).

## Acceptance criteria

| ID | Criterion | Evidence | Result |
|---|---|---|---|
| A1 | Baseline rerun with the documented protocol | BENCHMARKS.md Phase 16 baseline, `phase-16/baseline-sizes.jsonl` | Met |
| A2 | Each kept change has a before/after benchmark and no throughput regression on the other measured profiles | BENCHMARKS.md change table and final A/B | Met; peak RAM rose 3-8 MiB per job (accepted, P16-R4) |
| A3 | Data integrity after each change: every benchmark output SHA-256 verified; 4 GiB test passes | all rows `verified: true` for DKM; `large_real_file` | Met |
| A4 | Regression tests pass after each group | fmt, clippy, `cargo test --workspace` (27 suites), pnpm checks | Met |
| A5 | Changes without measurable benefit are reverted | adaptive start 4, LTO, IPC payload, write-path variants | Met |
| A6 | Release profile evaluated by benchmark | LTO A/B | Met (unchanged) |
| A7 | Workers 1, 4, 8, 16, 32, 64 tested | worker table | Met |
| A8 | Adaptive defaults tuned from data | slow start kept; start 4 rejected | Met |
| A9 | DKM median throughput at least 95 % of IDM in comparable tests | IDM table: 107-371 % with default settings | Met on the four loopback profiles |
| A10 | No fabricated results; bottlenecks and next steps reported | KNOWN_ISSUES P16-L1..L8 | Met |

## Changes

- `http-transport/src/metrics.rs`: slow start in the adaptive controller.
- `download-engine/src/transfer.rs`: pipelined digest (`verify_digest`);
  keep bytes received before a broken body.
- `download-engine/src/transfer/io.rs`, desktop `settings.rs` and
  `SettingsView.tsx`: 1 MiB default blocks, 96 MiB desktop budget.
- `benchmarks/idm-compare.ps1`: alternating DKM/IDM harness;
  `benchmarks/p16-sum.cjs`, `benchmarks/p16-idm-sum.cjs`: summaries.
- Tests: `pipelined_digest_matches_and_cancels`,
  `adaptive_starts_at_two_within_the_ceiling`, slow-start steps in
  `ramp_cooldown_and_rollback`, a 429 bound in
  `controller_respects_a_limited_origin`, the exact resume offset in
  `interrupted_segment_requests_only_uncommitted_suffix`. Tests that relied
  on 256 KiB blocks pin it (`disk_full_preserves_previous_commit`) or use a
  slower fixture (`/paced`, 100 ms steps).

## Frontend

Progress events are batched at the configured rate (default 6 Hz) and
stop when nothing is active; the list is virtualized with memoized rows.
Measured: 5.7 KB JSON and 5.2 us serialization per active download per
event. React render counts and WebView CPU were not profiled (P16-L7).

## Next steps

1. Measure on real WAN and TLS origins (P16-L1).
2. Find the cause of slow multi-offset NTFS writes on this SSD (P16-L2),
   for example with an elevated WPR trace.
3. Overlap the digest with the transfer for the contiguous prefix (P16-L3).
