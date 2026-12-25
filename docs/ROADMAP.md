# DKM - Download Kinetic Manager roadmap

This proposed sequence supports planning. Each phase requires a separate
user request. Phase 03 covers static parallel downloads and Phase 04 adds
optional dynamic segmentation. Phase 07 adds durable downloads.
See [Progress](PROGRESS.md) for actual status.

## Common acceptance requirements

Before implementation, confirm scope and define observable pass conditions.
For every phase, run the checks in [AGENTS.md](../AGENTS.md), retain unit and
integration test evidence and map it to each criterion. The tests below are
minimum proposed scenarios. Add failure cases as implementation details emerge.

## P00 - Development environment setup

- Acceptance: inventory all required tools, document gaps, run Node and a
  native Rust binary and verify the scripts. Full Windows readiness requires
  MSVC, the SDK and successful MSVC linking.
- Unit tests: Node compatibility boundaries and missing command discovery.
- Integration tests: audit exit codes, isolated local setup, repeat setup,
  Rust formatting, checking, linting and execution on Windows.

## P01 - Project initialization and architecture

- Acceptance: build both workspaces, start Tauri and read real engine status
  from React. Require Rust formatting, Clippy, TypeScript checks and CI configuration.
- Unit tests: state pairs, ranges, limits, wire validation and MV3 permissions.
- Integration tests: headless task paths, command serialization and a Windows
  WebView2 launch with an explicit refresh and two observed Rust responses.
- Only introduce new crates alongside executable behavior. Proposed boundaries
  are `crates/http-transport` for Reqwest and connection management in P02,
  `crates/storage` for future SQLite and disk recovery, `crates/native-host`
  for deferred Native Messaging and `crates/media-engine` for media planning
  and local FFmpeg processing in a deferred phase. None exists in P01.

## P02 - Core download engine

- Acceptance: a single Rust HTTP/HTTPS transfer runs without Tauri, matches
  fixture SHA-256, reports measured progress, keeps bounded buffers beyond
  4 GiB and never publishes a detected failure or cancellation.
- Unit tests: request validation, byte accounting and terminal transitions.
- Integration tests: controlled HTTP responses with known and unknown lengths,
  truncation, stalled reads, invalid TLS certificates and cancellation.

## P03 - Multi-connection download engine

- Acceptance: require a validated range probe and stable identity, preserve
  exact coverage with 1 to 64 workers and match independent fixture hashes.
- Unit tests: partition boundaries through u64::MAX and CLI limits.
- Integration tests: uneven and tiny files, server concurrency, interrupted
  ranges, version changes, 200/206/416 handling, cancellation and a real file
  larger than 4 GiB. Benchmark 1, 4, 8, 16 and 32 workers on loopback.

## P04 - Dynamic segmentation and work stealing

- Acceptance: redistribute remaining work without losing or duplicating bytes.
  Honor host and global limits when workers complete at different speeds.
- Property tests cover ownership boundaries, gap-free coverage, byte
  conservation, progress and cancellation around concurrent handoffs.
- Exercise split budget, cooldown, retry, validator changes and throttling.
  Compare static and adaptive modes with uneven and uniform connections.

## P07 - Pause, resume, persistence and crash recovery

- Acceptance: restart and pause/resume preserve verified bytes. Changed content
  cannot be combined with old data. Existing unrelated files remain intact.
- Unit tests: validator handling, checkpoint reconciliation and path conflicts.
- Integration tests: process interruption, SQLite restart, disk write failure,
  changed validators, ignored ranges and finalization interrupted by a crash.

## P05 - Advanced connection management

- Verify pooling, isolated trust configurations, TLS HTTP/2 multiplexing
  and HTTP/1.1 reuse with server-side TCP counts.
- Bound requests globally, per host and per download through body release.
  Test throughput control, cooldown, errors, shared Retry-After and cancellation.
- Benchmark idle expiry and fixed versus adaptive admission under different
  server limits. Assess HTTP/3 separately under the stable build constraint.

## P06 - Disk I/O and memory optimization

- Bound payload buffers across tasks. Test backpressure, cancellation,
  exclusive file ownership, disk failures and preallocation.
- Compare five block sizes, allocation and copy behavior, direct versus
  queued writes, concurrent transfers and slow storage. Independently hash
  outputs. See the [plan](PHASE-06.md) and [results](BENCHMARKS.md).

## Deferred - Windows desktop

- Acceptance: users can submit, pause, resume and cancel real transfers.
  Displayed state agrees with engine snapshots after UI reconnection.
- Unit tests: command validation, snapshot mapping and indeterminate progress.
- Integration tests: Windows Tauri 2 host and React client driving the engine
  against a controlled server, including restart and error reporting.

## P11 - Browser extension development

- Chromium MV3 service worker, popup, consent, filtering, link collection,
  browser fallback, connection checks and Native Messaging client are
  implemented. The client validates and journals a durable reservation before
  cancelling an existing browser download, then retries commit idempotently
  with the same transaction ID and reservation.
- Acceptance evidence: filter and protocol tests, unpacked Chrome, Edge,
  Brave and Chromium-for-Testing smoke checks, worker restart, link scans,
  browser fallback and fixture integrity. See
  [Phase 11 review checks](phase-11-review-checks.txt).
- Phase 12 adds Windows registration and live desktop handoff.

## P12 - Native Messaging host and end-to-end browser integration

[Windows verification](phase-12-checks.txt) covers the direct GET scope.

- Acceptance: an authorized Manifest V3 extension submits an approved request
  exactly once. Invalid or unauthorized input starts no transfer.
- Unit tests: message decoding, size limits, caller and URL validation.
- Integration tests: installed extension and Native Messaging host on Windows,
  duplicate delivery, malformed input and unavailable desktop host.

## P13 - Video and audio download engine

[Phase 13 plan](PHASE-13.md) and [Windows checks](phase-13-checks.txt).

- Acceptance: non-DRM HLS, static DASH and direct media download with
  quality selection, ordered segments, retries, resume, FFmpeg stream copy
  and FFprobe verification. Protected and live streams are refused.
- Unit tests: playlist and MPD parsing, URL rules, selection, extension
  candidate rules and protocol validation.
- Integration tests: local HLS/DASH fixtures served over HTTP with failures,
  cancel and resume, verified against source packet hashes.

## Deferred - Media processing

- Acceptance: supported local media operations produce validated output.
  Cancellation and failure preserve source files and expose actionable errors.
- Unit tests: argument validation, path handling and exit status mapping.
- Integration tests: real FFmpeg with permitted local fixtures, missing binary,
  invalid input, cancellation and output collision.

## P08 - Reliability and performance evaluation

- Acceptance: repeatable Windows runs document resource use, integrity,
  failures and recovery under defined workloads. Evaluate predeclared targets.
  Any IDM comparison must follow [Benchmarks](BENCHMARKS.md).
- Unit tests: metric calculations, sample classification and summary statistics.
- Integration tests: sustained load, resource limits, injected disconnects,
  recovery and repeated controlled benchmark runs with retained raw results.
