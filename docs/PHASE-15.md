# Phase 15 - Security audit, reliability and comprehensive testing

Status: complete. Criteria A1-A10 met; S15-07 resolved by replacing
`chrono` with `jiff` (user decision). Requested on 2026-12-27.

## Scope

Audit the whole repository as a security and Rust systems review, fix
verifiable defects, add the missing kinds of tests and record the
remaining risks. Findings and fixes are in the
[security audit report](SECURITY-AUDIT-PHASE-15.md); the standing policy is
in [SECURITY.md](SECURITY.md).

Exclusions: no new product features; no change to the agreed stack other
than the approved `chrono` to `jiff` swap; no installer, code signing or
packaged build.

## Acceptance criteria

| ID | Criterion | Evidence |
|---|---|---|
| A1 | Every checklist area reviewed with a recorded result | Audit report, checklist table |
| A2 | Findings classified by severity; each verifiable defect fixed with a regression test | Audit report S15-01..S15-06 and their tests |
| A3 | `cargo audit`, `cargo deny check` and `pnpm audit` run; no vulnerability is ignored and no check is disabled | Check log |
| A4 | Unit, integration and property-based tests pass | `cargo test --workspace`, `pnpm test` |
| A5 | Fault injection, network interruption, crash recovery, concurrent and stress tests pass | `stress`, `ranges`, `persistence`, `store::tests` crash points, `connections` |
| A6 | Large file (> 4 GiB) download verified | `large_real_file` in release |
| A7 | A soak test of at least 10 minutes shows no failure, leaked file or resource growth | `stress::soak` |
| A8 | Browser integration exercised on a real browser | `extension:smoke` |
| A9 | Regression suite run after each group of changes | Check log |
| A10 | SECURITY.md and the audit report exist; remaining risks are listed | This folder, KNOWN_ISSUES |

## Test additions

- Property-based (proptest, already a dev dependency of the engine):
  file names and Content-Disposition, checksum parsing, native frames and
  requests, CSV import, schedule windows against a brute-force model.
- Fault injection: the range fixture's `chaos` mode resets connections,
  cuts bodies short and answers 503 on a fixed pseudo-random share of
  requests.
- Stress: 24 segmented downloads through one engine with admission limit
  8 under `chaos`, with random cancellations; every file is hashed and no
  partial may remain.
- Soak: the stress round repeated for `DKM_SOAK_SECS`, checking working set
  and handle growth of the process.
- Regression tests for each fix (see the report).

Existing coverage reused as evidence: crash recovery by killing a child
process at each durable point (`store::tests`), network interruption and
resume (`dropped_network_resumes_from_durable_cursor`,
`interrupted_segment_requests_only_uncommitted_suffix`), concurrency and
budgets (`connections`), and the browser smoke test.

## Results

Recorded in [phase-15-checks.txt](phase-15-checks.txt).
