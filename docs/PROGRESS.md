# Download Kinetic Manager progress

## Phase 12 Windows native integration

Implemented and verified direct GET handoff on Chrome, Edge and Brave.
The [guide](NATIVE-MESSAGING.md) covers registration, protocol and scope.
See [checks](phase-12-checks.txt) for SHA-256, replay and browser evidence,
including the 2026-12-25 re-verification on the committed sources.

## Phase 11 Chromium extension client complete

The [plan](PHASE-11.md) covers only the MV3 client. See the
[guide](BROWSER-EXTENSION.md), [ADR-015](DECISIONS.md),
[known limits](KNOWN_ISSUES.md), initial [Windows checks](phase-11-checks.txt)
and [review checks](phase-11-review-checks.txt). Client implementation and
acceptance checks are complete. Native host implementation, registration and
live desktop handoff remain a separate integration boundary.

- Review fixes require a valid durable reservation from prepare, persist the
  reservation with the original transaction ID, and send both on every commit
  retry. Existing Chromium downloads are cancelled only after journaling and
  are committed only after exact USER_CANCELED confirmation. Ambiguous API
  results retain the ticket for recovery. URL labels hide query strings and
  neutralize markup characters.
- Final verification: format check, lint, both TypeScript projects and test
  typecheck, 31 Node tests, extension build, workspace frontend build, Rust
  format check, Clippy with warnings denied, and 110 Rust tests all passed.
- Chrome 160.0.8195.44, Edge 159.0.4402.78, Brave 159.1.101.68 and Chromium
  for Testing 148.0.7778.96 passed the packaged-client smoke in disposable
  profiles, including worker restart, filters, browser fallback, duplicate
  suppression, link selection/page scans and integrity-checked fixture
  downloads. The loopback grant is test-only. Protocol tests use injected
  host replies; no actual desktop handoff or registered host is claimed.

## Phase 10 branding follow-up

The active folder is `Download Kinetic Manager`. After the Windows file locks
were released, the original VelocityDM tree was archived outside the code
directory. All 178 original project files were verified by SHA-256 before
the progress update. Only this document and the new verification log
differed at the final comparison. Use the new workspace for future changes.

The title bars and favicon use [the DKM mark](../apps/desktop/public/mark.svg).
Tauri generated the Windows icon and MV3 PNGs from that SVG. The Tauri tray
uses the default window icon. The package identities, data locations and
languages remain unchanged. See [Windows checks](phase-10-brand-checks.txt)
for the desktop build, icon verification, EN/VI smoke test and unit tests.

## Initial scope

The initial request covered [engineering rules](../AGENTS.md) and six
project documents. The initial workspace contained no application sources,
build manifests, test suites or Git metadata.

The [architecture](ARCHITECTURE.md) describes the target design. The
[decisions](DECISIONS.md) record agreed constraints. The
[roadmap](ROADMAP.md) proposes the following phases.

| Phase                                               | Status                         | Implementation evidence                                                  |
| --------------------------------------------------- | ------------------------------ | ------------------------------------------------------------------------ |
| P00 - Development environment setup                 | Complete                       | [Windows audit](phase-00-checks.txt)                                     |
| P01 - Project initialization and architecture       | Complete                       | [Windows build and tests](phase-01-checks.txt)                           |
| P02 - Core download engine                          | Complete                       | [Transfer checks](phase-02-checks.txt)                                   |
| P03 - Multi-connection download engine              | Complete                       | [Windows tests](phase-03-checks.txt)                                     |
| P04 - Dynamic segmentation and work stealing        | Complete                       | [Windows checks](phase-04-checks.txt)                                    |
| P05 - Advanced connection management                | Complete                       | [Windows checks](phase-05-checks.txt)                                    |
| Windows desktop controls                            | Deferred                       | None                                                                     |
| P06 - Disk I/O and memory optimization              | Complete on Windows x64 NVMe   | [Storage checks](phase-06-checks.txt)                                    |
| P12 - Native Messaging                              | Verified for direct GET        | [Windows checks](phase-12-checks.txt)                                    |
| P11 - Chromium browser extension                    | Complete; host in P12          | [Review checks](phase-11-review-checks.txt)                              |
| P07 - Pause, resume, persistence and crash recovery | Reviewed on Windows x64 NTFS   | [Review checks](phase-07-review-checks.txt)                              |
| P13 - Video and audio download engine               | Complete; A12 verified on Brave | [Plan](PHASE-13.md), [Windows checks](phase-13-checks.txt)               |
| P14 - Advanced download manager features           | Complete (reviewed 2026-12-27)        | [Plan](PHASE-14.md), [Checks](phase-14-checks.txt)                  |
| P15 - Security audit, reliability and testing      | Complete (reviewed 2026-12-27)        | [Plan](PHASE-15.md), [Audit](SECURITY-AUDIT-PHASE-15.md)            |
| P16 - Final performance optimization               | Complete on loopback (reviewed 2026-12-27); WAN not measured | [Plan](PHASE-16.md), [Benchmarks](BENCHMARKS.md), [Raw data](phase-16/) |
| P17 - Production build, installer, auto update       | Open (reviewed 2026-12-27): build, registration, updater code tested; NSIS uninstall and E2E signed update verified; v0.1.0 released with CI green; MSI install pending | [Plan](PHASE-17.md), [Release](RELEASE.md) |
| P18 - Release preparation and documentation        | Complete (2026-12-27): docs, checks and builds done; 0.2.0 beta prepared, not published | [Plan](PHASE-18.md), [Checks](phase-18-checks.txt), [Checklist](RELEASE-CHECKLIST.md) |
| P19 - IDM-style browser capture (ADR-027)          | Complete (2026-12-27); real Google Drive not tested automatically | [Plan](PHASE-19.md), [Checks](phase-19-checks.txt) |
| P08 - Reliability and performance evaluation        | Not started                    | None                                                                     |
| P09 - Download engine benchmarking and profiling    | Reviewed on Windows x64 NVMe   | [Benchmarks](BENCHMARKS.md), [review checks](phase-09-review-checks.txt) |
| P10 - Production desktop UI/UX                      | Reviewed on Windows x64        | [Desktop UI](PHASE-10.md), [review checks](phase-10-review-checks.txt)   |

## Phase 10 implementation review, DKM rename, and EN/VI localization

The application has been rebranded to **DKM - Download Kinetic Manager**
(binary `dkm.exe`, `productName: "DKM - Download Kinetic Manager"`,
`identifier: "app.dkm.desktop"`, MV3 manifest updated) with full **English
(`en`) / Vietnamese (`vi`)** language switching across the React UI,
settings persistence, standalone details windows, command palette, and
system tray menu/tooltip. See [review checks](phase-10-review-checks.txt),
[ADR-014](DECISIONS.md), and `VDM-21` through `VDM-30` in
[Known issues](KNOWN_ISSUES.md).

A senior engineering review closed ten defects (`VDM-21`–`VDM-30`): shared
`Engine`/`Budget` cloning across concurrent downloads, removal of blocking
filesystem calls from Tokio runtime threads, destination reservation under
`inner` lock to prevent concurrent `add_download` collisions, graceful
shutdown flushing checkpoints before exit plus acyclic lock ordering in
`progress_loop`, accurate `delete_on_cancel` settlement, safe zero-elapsed
instantaneous speed + final unknown-length segment emission, `sync_all` on
settings save + `max_retries` validation + scalar tray tooltip updates,
strict runtime IPC validators + live `settings:changed` sync across
windows, UI polish (`ToastHost` independent timers, `DownloadTable` scroll
clamp, honest idle `Now —` on `ThroughputChart`, `ContextMenu` bounds,
dead `button.tsx` deleted), and expanded Rust/Node/WebView2 test coverage.

Verification passed cleanly on Windows 11 x64: `cargo fmt`, `cargo clippy
-- -D warnings`, `cargo test` (110 passed, 0 failed, 4 ignored), `cargo
build --locked --offline --all-features`, Prettier, ESLint, TypeScript,
`pnpm test` (19/19), Vite & Tauri offline builds (`target/debug/dkm.exe`),
and the WebView2 E2E smoke test with visual verification of
[details EN](phase-10-details.png), [overview EN](phase-10-overview.png),
and [overview VI](phase-10-vi.png). Phase 08 remains `Not started`.

## Phase 10 production desktop UI/UX

See [Phase 10 summary](PHASE-10.md), [verification log](phase-10-checks.txt),
[details screenshot](phase-10-details.png), and
[overview screenshot](phase-10-overview.png). Phase 08 remains `Not started`.

- Added engine telemetry (`SegmentProgress`, `Progress::current_bytes_per_second`,
  `redact_url`, `JobDetails`, `Store::list_details`, `Store::remove`,
  `Store::run_with_telemetry`) while preserving `download-engine` independence.
- Implemented the Tauri 2 desktop backend (`settings.rs`, `manager.rs`,
  `commands.rs`, `tray.rs`, `main.rs`) with zero new Cargo crates
  (`features = ["tray-icon"]`), event-driven `Notify`-gated progress batching
  (4–10 Hz configurable), queue scheduling, close-to-tray handling, and
  standalone details window support.
- Built the Raycast/Linear-inspired dark-navy React UI (`#0B0F19` / `#111827`
  / `#263244` / `#3B82F6`) with custom title bar, sidebar, overview KPIs,
  virtualized container-query table, ResizeObserver throughput chart, segment
  bar/table, queue/completed/failed views, settings, search/filters, command
  palette (`Ctrl+K`), context menus, and in-app toast notifications.
- Verified with `cargo fmt`, `cargo clippy -- -D warnings`, 104 Rust tests,
  Prettier, ESLint, TypeScript across all workspaces, 17 Node tests, offline
  Tauri debug build, and the real Windows WebView2 E2E smoke test (secret
  redaction, 4 MB paced download SHA-256 verification, 404 failure flow,
  settings persistence, and command palette open/close).

## Phase 09 implementation review

A full senior-level audit closed seven defects (`VDM-14` through `VDM-20`;
see [Known issues](KNOWN_ISSUES.md) and [ADR-012](DECISIONS.md)). Key fixes:
corrected durable resume `file_pos: Option<u64>` tracking so Span 0 always
seeks after prefix hashing, enforced the exact reserved memory budget via
`Buffers::take_verify_buffer()`, hardened `--benchmark-ca` to loopback
HTTPS with a 64 KiB cap and zero redirects, tightened `bench-server.mjs`
security/HTTP2 teardown/disconnects/burst stats, eliminated stderr deadlock
and all 21 `PSScriptAnalyzer` warnings in the PowerShell runner/profiler,
separated `variant`/`connections` in `summarize-benchmark.mjs`, hardened
`idm-import.mjs` validation, and fixed RFC 5280 time encoding in
`tls-cert.mjs`.

See [review checks](phase-09-review-checks.txt) for exact rerun results:
99 Rust workspace tests (including new regression tests for `VDM-14`,
`VDM-15`, `VDM-16`), 14 Node/TypeScript tests (including control-mode
`403`/`400`/`413`/HTTP2 shutdown, HTTP/2 mid-stream disconnect recovery,
mid-transfer CLI kill, variant separation, and IDM CLI verdicts/errors),
0 `PSScriptAnalyzer` issues across both PowerShell scripts, and clean
runtime smoke runs of `run-benchmark.ps1 -Suite quick` and
`profile-windows.ps1`. Regenerated `docs/phase-09-summary.{json,csv}` and
`docs/phase-09-runs.csv` with `variant` and `connections`. Phase 08 remains
`Not started`.

## Phase 09 download engine benchmarking and profiling

See [plan](PHASE-09.md), [results and analysis](BENCHMARKS.md),
[IDM guide](IDM-BENCHMARK-GUIDE.md), [limitations](KNOWN_ISSUES.md), and
[verification log](phase-09-checks.txt). Phase 08 remains `Not started`.

| Acceptance                                                                                                                                 | Evidence                                                                                                                                                                                                                                                      |
| ------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Reproducible local server (Range, per-request & aggregate caps, latency, slow segments, disconnects, 429/503, no-range, HTTP/1.1 & HTTP/2) | `benchmarks/bench-server.mjs`, `benchmarks/tls-cert.mjs`, and `tests/benchmark-suite.test.mts` (10/10 passed).                                                                                                                                                |
| Decimal sizes 10 MB, 100 MB, 1 GB, 5 GB, 10 GB across 4 modes                                                                              | [phase-09-sizes.jsonl](phase-09-sizes.jsonl) — all 5 sizes verified 100% SHA-256, 0 skipped on `D:` (143.9 GiB free).                                                                                                                                         |
| 10 metrics, multi-round stats, JSON/CSV export                                                                                             | [summary JSON](phase-09-summary.json), [summary CSV](phase-09-summary.csv), [runs CSV](phase-09-runs.csv); `p95` gated on `n >= 5`.                                                                                                                           |
| Windows profiling & WPR/ETW status                                                                                                         | [phase-09-profile.json](phase-09-profile.json) (tracing phase timings + Windows CPU/RAM counters; WPR honestly reports `requires_administrator`).                                                                                                             |
| Network, fault, and HTTP/2 recovery profiles                                                                                               | [phase-09-profiles.jsonl](phase-09-profiles.jsonl) — 7 profiles; `disconnects / single` 0/3 expected, all ranged modes 3/0 verified; `https-http2` 3/3 negotiated HTTP/2 across all 4 modes.                                                                  |
| Data-driven bottleneck analysis & paired A/B optimization                                                                                  | [phase-09-opt-ab.jsonl](phase-09-opt-ab.jsonl) (v1, v2 reverted regressions; v3 kept skip-seek + up to 1 MiB verify buffer) and [phase-09-block-ab.jsonl](phase-09-block-ab.jsonl) (keep 256 KiB default; `--block-kib 1024` wins 5/5 on 100 MB/1 GB static). |
| Controlled IDM protocol & importer (no fabricated data)                                                                                    | [IDM-BENCHMARK-GUIDE.md](IDM-BENCHMARK-GUIDE.md), `benchmarks/idm-template.csv`, `benchmarks/idm-import.mjs` (rejects placeholders, mismatched digests, unmatched groups).                                                                                    |

## Phase 07 implementation review

The [review plan](PHASE-07.md) covers the headless engine and CLI. Three
regressions failed before correction. Deletion removed a replacement file,
resume modified a hard-linked file and a malformed probe erased a valid
checkpoint. All three passed after [ADR-011](DECISIONS.md).

The [review log](phase-07-review-checks.txt) includes the failing baseline.
The Windows workspace passed 96 Rust tests including 16 persistence tests.
Additional cases cover v1 upgrade and suffix accounting, inconsistent
publication evidence, an active pathname swap, first-stop precedence,
unknown job locks, terminal URL status and strict CLI hash parsing.
The writer now retains a dirty checkpoint if pause arrives during final
sync. Durable jobs never reinterpret a new destination directory as a
request for automatic naming. Startup releases SQL readers before hashing.

Release reruns passed three storage and 16 persistence tests, including four
child kills, SQLite integrity checks and independent final digests. The
4,295,032,835-byte transfer and 42 connection trials passed. Five frontend
tests, the two-response WebView2 smoke test, PowerShell checks, formatters,
linters, builds and type checks passed. The two CLI builds confirmed that
v2 upgrades an empty v1 database and that v1 rejects the upgraded file.
The disk profiling benchmark remains separate. See [limitations](KNOWN_ISSUES.md)
for local trust, power loss and platform coverage. The Phase 07 acceptance
criteria pass on Windows x64 NTFS. No subsequent phase was implemented.

## Phase 07 durable downloads

See the [plan](PHASE-07.md), [schema](../crates/download-engine/src/transfer/schema.sql),
[design](ARCHITECTURE.md), [decision](DECISIONS.md), [usage](DEVELOPMENT.md)
and [limitations](KNOWN_ISSUES.md). The user-assigned Phase 07 supersedes
the proposed media label. Browser, desktop controls and media are deferred.

| Acceptance                        | Evidence                                                                                                                                                                                                |
| --------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Pause and resume verified bytes   | resume_exact_suffixes_including_one_worker compares every resumed HTTP interval with committed cursors and independently checks the final file.                                                         |
| Restart and checkpoint ordering   | kill_and_recover kills four child processes, checks SQLite integrity, asserts the durable prefix and verifies final files.                                                                              |
| Reject stale or invalid input     | Changed ETag, Last-Modified, lost range support, missing and modified partials, premature EOF and an incorrect expected digest all have integration coverage.                                           |
| Control and credentials           | Active cancel with retention or deletion, blocked concurrent ownership, query URL renewal after 403 and CLI reopening passed.                                                                           |
| Storage failures and finalization | Injected writer disk full preserves the previous snapshot. An identical competing destination cannot claim completion while the partial remains. A changed completed file loses Completed on reopening. |
| SQLite                            | Schema version checks and a concurrent WAL reader test passed. SQL and file work run on blocking workers or the existing writer.                                                                        |

The original Windows workspace run passed 88 Rust tests. Release reruns
passed three storage tests and nine persistence integration tests.
The crash helper runs only under its parent. The earlier regression run
passed five frontend tests, 42 connection trials and a 4,295,032,835-byte
transfer. The separate disk benchmark was outside this run.

## Phase 06 implementation review

The [review plan](PHASE-06.md) covers the 104-file delivery on Windows
x64 NVMe. See [review evidence](phase-06-review-checks.txt) for the
baseline, regression failures, commands and source hashes. The original
Phase 06 results below remain historical.

The reviewed workspace passed 76 regular Rust tests, five Node/TypeScript
tests, formatting, strict Clippy, lint, type checks and builds. The
4,295,032,835-byte release test matched SHA-256. Three publication tests
also passed three repeated release runs each. Storage reruns verified 78
outputs including warmups. The retained RustSec snapshot reported zero
known vulnerabilities across 511 locked packages. The same three advisory
warnings remain outside the Windows x64 all-features tree. The pnpm audit
reported no known vulnerabilities. These checks do not establish absence
of application security defects.

All 42 connection regression trials and 24 CLI comparison downloads
verified. The [review comparison](BENCHMARKS.md) leaves serial throughput
parity open. No blocking correctness failure remains in these checks.

- Fixed publication after abandonment, stale status after an already
  claimed move, initial progress blocking the runtime and unused buffer
  reservations. Verify the before/after boundary with the three review_drop
  tests, including a competing destination. Verify Tokio responsiveness
  and concurrent admission with review_initial_progress_does_not_block_tokio,
  review_serial_fallback_returns_surplus_slots and
  review_dynamic_budget_uses_actual_pool_size.
- Hardened the benchmark driver and analyzer. The new Node test rejects
  warm-up-only, missing, duplicate, unverified and invalid-rate samples.
  [Storage results](BENCHMARKS.md) cover the five block sizes, concurrent
  and delayed transfers, allocation variants and positioned writes.
- See [ADR-009](DECISIONS.md) and [VDM-09 through VDM-13](KNOWN_ISSUES.md).
  The budget still covers logical application payloads. The use of trusted
  directories and the limits of CPU sampling and available hardware remain.
  Persistence, UI changes and subsequent phases are outside this review.

## P06 - Disk I/O and memory optimization

See the [plan](PHASE-06.md), [architecture](ARCHITECTURE.md),
[decision](DECISIONS.md), [measurements](BENCHMARKS.md) and
[remaining storage risks](KNOWN_ISSUES.md). The requested storage phase
supersedes the proposed P06 browser label. Browser work remains deferred.

The workspace passed 70 regular Rust tests, four TypeScript tests, checks,
lint and builds. Three opt-in Rust cases ran separately in release mode
for large-file integrity, connection regression and disk benchmarking.
All 156 storage and 48 CLI trials verified. No HDD or SATA SSD was present.
The single-worker performance question remains open.

| Criteria | Evidence                                                                                                                                                                                                                                                                  |
| -------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1, 2, 17 | reservation_is_atomic_cancellable_and_released, saturated_queue_cancels_without_advancing_the_cursor and budget_caps_active_producers_and_preserves_hashes cover the shared budget, blocking and cancellation.                                                            |
| 3–7, 14  | Windows sharing tests, handoff properties, the one-slot Tokio regression, simultaneous jobs and independent output hashes exercise exclusive direct-to-part writes with bounded writer threads.                                                                           |
| 8–10     | reservation_is_real_and_unknown_length_stays_empty, preallocated_restart_overwrites_the_entire_object, insufficient_space_fails_before_publication, windows_sharing_and_access_errors, locked_destination_survives and full_queue_shutdown_preserves_cause_and_cleans_up. |
| 11–13    | The release matrix compares block size, copied bytes, fresh and pooled allocation, reservation and positioned versus queued sinks.                                                                                                                                        |
| 15, 16   | Final sync precedes no-clobber publication. Digest mismatch, collision, interruption, retry, cancellation, fallback and large-file tests guard integrity. Persistent recovery remains deferred.                                                                           |

## Independent review of phases 00 through 05

The [review log](review-checks.txt) retains baseline reproductions and
the verification commands, toolchain, results and corrected source hashes.
See [closed defects](KNOWN_ISSUES.md) and [decisions](DECISIONS.md).

| Scope | Evidence from this review                                                                                                                                                                                            |
| ----- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| P00   | Sixteen readiness checks, eight environment unit cases and a native Rust MSVC probe passed. The setup script ran in audit mode.                                                                                      |
| P01   | Desktop and MV3 builds, four TypeScript tests and two observed IPC responses from the rebuilt Tauri app passed.                                                                                                      |
| P02   | HTTP, HTTPS, cancellation, timeout, digest and publication tests passed. Serial memory growth was 458,752 bytes across the sampled sizes including 4 GiB plus one byte.                                              |
| P03   | The release integration test wrote 4,295,032,835 bytes and matched the fixture digest. All [30 worker trials](review-static.jsonl) passed.                                                                           |
| P04   | Range properties and concurrent handoff tests passed including the combined adaptive controller test. [36 trials](review-split.jsonl) verified hashes and reconciled payload and total requests.                     |
| P05   | The full workspace passed 60 regular Rust tests. Both opt-in Rust tests ran separately. The [42 connection trials](review-connections.jsonl) confirmed reuse and the different trade-offs on open and limited hosts. |

No blocking correctness regression remains in the exercised Windows scope.
The [paired release runs](BENCHMARKS.md) leave single-worker throughput
parity unresolved.
The release checks support moving to planning for the next requested
phase. This does not certify production readiness or start another phase.
Hosted CI and browser installation were outside the local run.

## P05 - Advanced connection management

The [verification log](phase-05-checks.txt) records the plan, file hashes,
commands and toolchain. Windows checks passed with 54 regular Rust tests,
the separate 4,295,032,835-byte regression, the explicit release benchmark
and four TypeScript tests. Hosted CI was not run. Desktop controls remain
deferred under the revised phase assignment.

- HTTP/1.1 fixtures verified reuse across transfers, idle expiry, disabled
  pooling, configuration isolation and release at EOF. A TLS ALPN fixture
  served six HTTP/2 responses with overlapping streams on one accepted
  TCP socket. Mismatched trust settings could not reuse that client.
- Concurrent downloads exercised global, hostname and task limits through
  body reads. Retry tests covered seconds and date parsing, 429, 503,
  cancellation of a shared host pause, permanent failures and exhaustion.
- EWMA and controller tests covered probing, plateau rollback, hysteresis
  and connection errors. [Benchmarks](BENCHMARKS.md) compare open and
  limited origins and idle pool settings. The [segmentation regression](phase-05-segments.jsonl)
  holds request admission fixed to isolate the earlier scheduler.
- Locked Reqwest marks HTTP/3 unstable and requires a separate build flag.
  No HTTP/3 runtime or WAN performance claim is made.

## P04 - Dynamic segmentation and work stealing

The [plan and verification log](phase-04-checks.txt) includes commands,
tool versions and file hashes. Windows workspace checks passed with 42 Rust
tests, four TypeScript tests and the separate release-mode static regression
for 4,295,032,835 bytes. Hosted CI was not run.

- Generated split sequences check contiguous u64 coverage, no overlaps or
  gaps, exact progress and rejection of stale writer boundaries.
- Generated loopback handoffs verify monotonic progress, final byte count
  and independent SHA-256. Concurrent cancellation before or during
  reassignment leaves no file. These tests sample interleavings.
- Multiple slow owners exercise slot reuse, cooldown and the attempt cap.
  Further cases cover expensive requests, slow helpers, per-origin limits,
  changed validators, 429, full fallback and interruption after splitting.
- The [benchmark](BENCHMARKS.md) met the retention threshold with five of
  five wins on uneven connections and correct hashes throughout. Dynamic
  mode remains optional. See [CLI options](DEVELOPMENT.md).

## P03 - Multi-connection download engine

On Windows 11 x64 with Rust 1.91.1 and Node 26.15.0, 34 Rust tests passed
in the workspace and the opt-in large-file test passed separately. Four
TypeScript tests passed. The [verification log](phase-03-checks.txt) records
commands, tool versions, format, lint, type, build and test results and
source hashes. Hosted CI was not run.

- Partition tests cover gap-free u64 intervals. Loopback transfers cover
  uneven lengths, all requested worker settings, the default of eight,
  a seven-byte file and a per-origin permit limit.
- The fixture exercises ignored ranges, malformed 206 replies, 416,
  absent or weak validators and changes to the pinned version. Invalid
  responses and exhausted retries leave no published file.
- Interrupted segments retry only the unqueued suffix. Tests check byte
  totals and SHA-256, version changes on retry, and cancellation of both
  active and waiting workers.
- The release integration test wrote 4,295,032,835 bytes using eight
  workers. An independent read matched the generated source SHA-256
  `547375d0ca351dd6efab60bee7e7d1cbc670e978914fd0e439912f0e3915b40e`.
- The [local benchmark](BENCHMARKS.md) includes all five requested modes
  and retained [trial data](phase-03-workers.jsonl).

One engine admits one transfer at a time. Parallel transfers require a
strong ETag. Dynamic segmentation and persistent recovery remain out of scope.

## P02 - Core download engine

Plan: isolate HTTP policy in http-transport, connect a bounded file writer
to the lifecycle in download-engine, add typed errors to shared-types, then
validate the CLI with loopback fixtures. Scope excludes persistence, retry
scheduling, multiple connections and desktop controls. The [test log](phase-02-checks.txt)
identifies the file set by hash and includes the exact commands and tool versions.

| Criterion        | Windows x64 result                                                                                                                                                                                     |
| ---------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| HTTP and HTTPS   | Redirect, HEAD and Range tests passed. A per-test private trust root worked. Untrusted certificates, wrong hostnames and downgrades failed as expected.                                                |
| Integrity        | Independent fixture and file hashes matched for all four CLI sizes, including 4,294,967,297 bytes. A deliberately wrong digest prevented publication.                                                  |
| Bounded memory   | The [memory check](BENCHMARKS.md) measured a maximum 323,584-byte increase over the small transfer.                                                                                                    |
| Failed transfers | Truncation, malformed framing, cancellation, header/body inactivity, stalled TLS handshakes and HTTP failures left no new final file. Both early and late destination collisions preserved other data. |
| Progress         | Monotonic samples, measured speed, ETA, unknown length and final byte counts passed.                                                                                                                   |
| Regression       | 7 Rust unit tests, 17 Rust integration tests and 4 TypeScript tests passed. Rustfmt, check, Clippy, workspace build, release CLI, TypeScript checks and script lint passed.                            |

Initial static checks caught a nested condition and a deprecated rustls test
builder. The fixture now explicitly selects the client's ring provider and
documents the provider's deprecation locally. A new collision test needed
an explicit channel type. All affected checks were rerun. CI was not
dispatched. The desktop status command is unchanged. See [limitations](KNOWN_ISSUES.md).

## P01 - Workspaces and engine diagnostics

The user assigned P01 to project initialization. The proposed HTTP milestone
and later phases shift by one. This phase covers Cargo and pnpm workspaces,
the domain state machine, the Windows host and its React status view, the
permission-free MV3 popup and Windows CI. The Git working tree was initialized
locally. The file set is the source archive with both lockfiles and no commits.

The [verification log](phase-01-checks.txt) records Windows x64, Rust 1.91.1
MSVC, Node 26.15.0 and pnpm 11.25.0. Reproduce with [Development](DEVELOPMENT.md).

| Criterion        | Observed evidence                                                                           |
| ---------------- | ------------------------------------------------------------------------------------------- |
| Cargo workspace  | Locked default and all-feature builds passed for all three members.                         |
| Domain model     | Four Rust unit tests and five integration tests passed, including all 121 state pairs.      |
| Frontends        | Frozen install and both Vite builds passed. Four Node tests passed.                         |
| Desktop startup  | Tauri debug build started with embedded assets in WebView2.                                 |
| Command response | The smoke test compared rendered version and uptime against Rust JSON traces after refresh. |
| Static checks    | Rustfmt, Clippy with warnings denied, Prettier, ESLint and TypeScript passed.               |
| CI               | Windows workflow configured for pushes and pull requests. No hosted run yet.                |

The first build preceded the Tauri configuration and failed. The completed
config and icon resolved the failure. The first smoke run looked for the port
file at the profile root. Using the EBWebView subdirectory fixed discovery.
No browser installation, file transfer, installer packaging or throughput
test was performed. The executable is a local unsigned diagnostic build.

## P00 - Windows environment

Plan: inventory existing tools, isolate portable additions, configure formatting,
verify Node and Rust execution, then test failures and repeatability. The user
subsequently approved installing MSVC and the Windows SDK. Engine and UI
development remain outside this phase. See
[Development](DEVELOPMENT.md) for commands and repair steps.

Windows 11 23H2 x64 build 22631.6199, PowerShell 7.6.9. No Git revision exists.
The [audit log](phase-00-checks.txt) covers scripts, formatter configuration
and a disposable Cargo binary. No application manifest exists.

- Git, Node LTS and WebView2 were present. Rust and Cargo worked from the
  existing stable toolchain outside PATH. No rustup command was detected.
  pnpm was supplied by the Codex session. A local directory hint enabled reuse
  with the ordinary machine and user PATH.
- Verified portable Rustfmt, Clippy, Tauri CLI 2 and FFmpeg. A separate clean
  fixture exercised local installation. The first pnpm run stalled and was
  stopped. Noninteractive setup with explicit reporting succeeded on retry.
  The initial CRLF smoke source failed Rustfmt. Explicit LF output fixed it.
- Node executed JavaScript. Cargo format, type check and Clippy passed.
  The diagnostic GNU executable printed rust-ok. Neither the default toolchain
  nor the application architecture changed.
- Initially, MSVC linking failed because link.exe was unavailable. After
  approval, WinGet installed Visual Studio Build Tools 2022 with MSVC v143
  and Windows SDK 10.0.26100.0. The installer exited successfully and
  vswhere reported a complete installation with no pending reboot.
- All 16 audit rows passed. The x64 MSVC Rust binary printed rust-ok without
  GNU fallback. An independent C++ program linked kernel32.lib, called
  GetNativeSystemInfo and printed msvc-sdk-ok. All seven unit cases and
  integration checks passed. Repeat setup preserved 166 local tool files.
- WebView2 registration and tool versions do not prove a Tauri build or media workflow.
- No TypeScript project exists for type checking. No application tests,
  downloads or benchmarks were performed.

## Initial documentation verification

Documentation checks cover file presence, Markdown structure, local links
and consistency between the rules, roadmap and status table. Application
formatting, linting, type checking, unit tests and integration tests do not
apply to this documentation-only baseline. No application behavior has been
verified. See [Benchmarks](BENCHMARKS.md) and [Known issues](KNOWN_ISSUES.md).

### Documentation check results

Windows PowerShell checks on the initial seven Markdown files passed.
The checks used Get-Content and regular expressions to verify one top-level
heading per file, final newlines, no tabs or trailing whitespace and sequential
numbering of principles 1 through 20. Test-Path resolved all 22 relative links.
All seven roadmap phase titles matched the status table and each phase had
acceptance, unit test and integration test sections.

## Recording future work

For each requested phase, record the plan, exclusions, acceptance criteria,
changed files and test environment. Map each criterion to the exact command,
revision, result and evidence location. Include failed and skipped checks,
remaining risks and blockers. Mark a phase complete only when all required
tests have passed and the recorded evidence supports every criterion.
