# Phase 18: release preparation and documentation

Status: **documentation and checks complete; release is beta (0.2.0),
not stable**. Publishing needs the maintainer's confirmation.

## Scope

- Compare the roadmap with the implementation and record, per feature, the
  evidence that it works or the reason it is not verified.
- Write the release documents (README, CONTRIBUTING, CHANGELOG, LICENSE,
  SECURITY, guides, benchmark report, limitations, third-party notices,
  release checklist and notes).
- Run every test, linter and production build on the release commit.

Not in scope: new features, the P08 reliability evaluation, tagging or
publishing a release, publishing the browser extension.

## Feature verification

Pass means an automated or recorded test on Windows backs it; the evidence
column names it. Partial means it works where tested but a stated part is
not tested.

| Feature | Result | Evidence |
|---|---|---|
| Download engine stability | Pass | 217 Rust tests, 5 consecutive clean runs ([checks](phase-18-checks.txt)); 10-minute soak and stress tests (Phase 15 A7); 4 GiB file verified (Phase 15 A6, Phase 16) |
| Multi-connection download | Pass | `ranges`, `connections` tests; worker trials ([Phase 03/05](BENCHMARKS.md)) |
| Dynamic segmentation | Pass | Work-stealing and split tests (Phase 04, `review-split.jsonl`) |
| Adaptive concurrency | Pass | `controller_respects_a_limited_origin`, adaptive profiles (Phase 16) |
| Pause / resume | Pass | `persistence` (17 tests, 40 clean runs), `resume_exact_suffixes_including_one_worker` |
| Crash recovery | Pass | `store::tests` crash points, `kill_and_recover` (Phase 07, 15) |
| Queue management | Pass | Desktop manager tests; Phase 14 manual checks ([phase-14-checks](phase-14-checks.txt)) |
| Browser integration | Pass | `extension:smoke` on Chrome 160, Edge 159, Brave 159 (this phase); live handoff Phase 12. Native-messaging E2E not rerun since Phase 12 (S15-14) |
| Media download | Partial | Pipeline tests with real FFmpeg (Phase 13 A1–A16); live pages tested on Brave only |
| Proxy support | Pass | `proxy.rs`: HTTP proxy with auth over HTTP and TLS, SOCKS5 with remote DNS, diagnostics. PAC/WPAD not supported |
| Security tests | Pass with one documented finding | Phase 15 audit, redaction tests; `cargo deny` ok, `pnpm audit` clean, `cargo audit` 1 Linux-only advisory (S18-01) |
| Performance benchmarks | Partial | Loopback only, one machine ([report](BENCHMARK-REPORT.md)); no WAN/TLS/HDD |
| Installer and uninstall | Partial | NSIS install, uninstall and purge verified (Phase 17); NSIS and MSI build here; MSI install and clean VM not tested |
| Auto update | Pass | Signed E2E update with a running download (Phase 17 criterion 9); v0.1.0 release signature verified against the app key |
| Reliability evaluation (roadmap P08) | Not done | Not started |

## Findings in this phase

- P18-R1 (fixed): `persistence` tests failed in 3 of 5 workspace runs. The
  pause/cancel helper assumed the download was still running after its
  first committed block; with 1 MiB blocks (Phase 16) and an unpaced
  origin the download could finish first. The test origin now paces every
  `durable` response and the span-seek test uses it; 0 failures in 40
  runs, then 5 clean workspace runs. Engine code is unchanged.
- S18-01: `cargo audit` reports RUSTSEC-2026-0724 in `zbus` 5.19.0, which
  only Linux builds of three Tauri plugins use; it is not in the Windows
  build (`cargo tree` and `cargo deny` with the Windows target). Not
  ignored in any configuration; revisit when the plugins accept zbus 6.9.
- `extension:smoke` needs `DKM_BROWSER` on this machine (no Playwright
  Chromium); it passed on all three installed browsers.

## Deliverables

| Document | Path |
|---|---|
| README | [README.md](../README.md) |
| Contributing | [CONTRIBUTING.md](../CONTRIBUTING.md) |
| Changelog | [CHANGELOG.md](../CHANGELOG.md) |
| License (MIT) | [LICENSE](../LICENSE) |
| Security policy | [SECURITY.md](../SECURITY.md), model in [docs/SECURITY.md](SECURITY.md) |
| Architecture | [ARCHITECTURE.md](ARCHITECTURE.md) (new overview) |
| Development guide | [DEVELOPMENT.md](DEVELOPMENT.md) (new quick start, layout, checks) |
| User guide | [USER-GUIDE.md](USER-GUIDE.md) |
| Extension installation | [EXTENSION-INSTALL.md](EXTENSION-INSTALL.md) |
| Troubleshooting | [TROUBLESHOOTING.md](TROUBLESHOOTING.md) |
| Benchmark report | [BENCHMARK-REPORT.md](BENCHMARK-REPORT.md) |
| Known limitations | [LIMITATIONS.md](LIMITATIONS.md) |
| Third-party notices | [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md) |
| Release checklist | [RELEASE-CHECKLIST.md](RELEASE-CHECKLIST.md) |
| Release notes | [release-notes/v0.2.0.md](release-notes/v0.2.0.md) |

## Release readiness

Ready for a **0.2.0 beta** once the maintainer pushes tag `v0.2.0`, checks
the draft and publishes it as a pre-release. Not ready for 1.0: P08,
internet benchmarks, Authenticode, MSI install and clean-VM tests are open
(see the checklist's "Stable only").
