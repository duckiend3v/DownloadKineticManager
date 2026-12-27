# DKM architecture

## Overview

DKM has three processes and four library crates:

- `dkm.exe`, the Tauri 2 desktop app: a React UI over a Rust backend
  (`apps/desktop/src-tauri`) that owns the queue, schedule, settings,
  secrets, media jobs, tray and updater.
- `dkm-native.exe`, the Native Messaging host started by the browser. It
  validates each frame and passes it to the desktop through a user-only
  SQLite mailbox; it never downloads anything.
- The MV3 extension in the browser.
- `download-engine` (segments, workers, adaptive admission, disk writer,
  SQLite job store), `http-transport` (client, proxy, ranges, redirects,
  file names), `media-engine` (HLS/DASH/tracks, FFmpeg) and
  `shared-types`. They depend on no UI and are tested on their own.

A download flows UI or extension → desktop manager → engine job → workers
(HTTP ranges) → bounded write queue → disk writer → committed cursor in
SQLite → verification → no-clobber publication with Mark-of-the-Web. The
sections below record each phase's design in detail, newest first.

This document describes the Windows application. The
[decision record](DECISIONS.md) distinguishes agreed constraints from design
proposals. See [Progress](PROGRESS.md) for implementation evidence.

## Phase 14 advanced features

- `http-transport::Profile` carries a task's proxy (system, direct or manual
  HTTP/HTTPS/SOCKS5), User-Agent, validated extra headers and retry backoff.
  Clients are cached per proxy and User-Agent; headers are added per
  request, and `Authorization`/`Cookie` never follow a redirect to another
  origin. `diagnose` reports DNS, TCP and HTTP stages without a download.
- `download-engine::SpeedLimit` is a GCRA byte-rate limit checked once per
  received chunk: one global limit on the `Engine` and one per task, both
  adjustable while running. `checksum` verifies MD5, SHA-1, SHA-256 or
  SHA-512 on a blocking thread. `RunExtras` passes the per-run profile and
  limit through the store without persisting them.
- The desktop resolves a profile per run from global `NetworkSettings` and
  the download's `TaskOptions` (in `options.sqlite`). Secrets live only in
  Windows Credential Manager (`secrets.rs`). `features.rs` adds checksum
  results, automatic retries, the schedule window, the confirmed shutdown,
  clipboard offers, imports and exports, and opening files with an
  executable guard. The UI never starts a download, opens a program or
  shuts down without an explicit user action.

## Phase 12 desktop integration

The [native adapter](NATIVE-MESSAGING.md) forwards validated frames to one
desktop consumer through a user-only SQLite mailbox. The engine store
atomically binds a generic reservation to a new task and verifies any pinned
representation before disk writes. The adapter owns all Chromium specifics.

## Phase 11 Chromium client

The [MV3 extension](BROWSER-EXTENSION.md) keeps Chromium API calls in
the popup and service worker. The policy module validates input, eligibility
and GET evidence. The handoff module validates a versioned local protocol
and orders durable reservation, cancellation and idempotent commit.
An offline or unverified host leaves browser transfers alone. There is no
new Rust or desktop transport in Phase 11. The native host and a future
Firefox adapter remain separate deliverables.

## Phase 07 durable downloads

The headless Store API and velocitydm-jobs CLI opt into SQLite-backed jobs.
Engine::download retains Phase 06 transient behavior. This section supersedes
earlier deferrals for durable jobs. The same transport, gate, scheduler, disk
budget, bounded FIFO and writer serve both paths. SQLite uses bundled
rusqlite. The [initial migration](../crates/download-engine/src/transfer/schema.sql)
defines tasks, settings, segments, checkpoints, state history and migrations.
The [Store migration](../crates/download-engine/src/transfer/store.rs)
upgrades schema 1 to 2 and binds managed files to their filesystem identity.
See [ADR-011](DECISIONS.md) for upgrade behavior and failure handling.
Reject unsupported schema versions. Each connection uses foreign keys and
FULL synchronous mode. WAL allows committed reads during short transactions.

### Lifecycle and recovery

1. Register an explicit file path and a positive signed-64-bit job ID.
   Store network policy, worker and retry limits, redirect limit and optional
   expected SHA-256. Dynamic and memory policies belong to the supplied Engine.
   A per-database, per-ID OS file lock spans probe through publication and
   database settlement. An interrupted process releases it automatically.
2. Open reconciles unlocked jobs on a blocking worker. Unfinished Running
   jobs become Paused. A missing or damaged partial cannot supply progress.
   Rehash each recorded segment prefix in the file, check ordered coverage
   and compare the sum of cursor deltas with the committed byte count.
   Release SQLite readers before hashing. Validate the file identity, final
   checkpoint count and any trusted digest when replaying publication.
   Reject missing or altered completed files. Leave conflicting destinations
   untouched. Recovery does not issue requests until an explicit run.
3. Each run probes again even with a one-worker budget. Resume requires a
   verified 206, strong ETag, the same resource key, exact total length and
   unchanged Last-Modified metadata. Recheck local hashes under the writer
   handle and rebuild the incremental hash states. Schedule only nonempty
   [cursor, end) suffixes. Keep the restored layout fixed for that run.
   Fresh layouts can use work stealing. Range requests send both If-Match
   and If-Range. Check identity and exact Content-Range on every response.
   Reject 412 or conflicting validators. A fresh probe detecting changed
   content or missing range support invalidates old cursors before reuse
   of the partial. An ignored worker range forces a fenced full rewrite.
4. The sole disk writer updates prefix hashes after successful writes.
   At the next write after 4 MiB or two seconds, sync the file, then replace
   the segment snapshot and update the checkpoint generation atomically.
   Force a dirty checkpoint on cooperative pause and producer errors.
   Disk failures retain the previous committed snapshot. Queued blocks and
   preallocation never establish coverage. Serial jobs without reliable
   validators must restart. Progress includes prior bytes, rate excludes them.
5. Control::pause stops the attempt, retains the partial and returns Paused.
   Control::cancel selects retention or deletion. The first control request
   wins. Await Store::run for cleanup. A Deleting record makes removal
   restartable. Cancelled jobs are terminal. Expired or rejected authorization
   (401, 403, 410) enters UrlRequired and keeps validated progress.
6. Verify every cursor, file length and ordered SHA-256. Compare the trusted
   digest when supplied. Sync, claim publication, commit Finalizing with
   length and digest, perform the no-clobber move and commit Completed.
   Startup can finish a verified intent from the partial or recognize a
   verified destination after rename. Neither case requires network access.
   See [ADR-010](DECISIONS.md) and the [fault tests](phase-07-checks.txt).

## Phase 06 disk pipeline

This section supersedes the fixed 256 KiB block descriptions below.
Configure an Engine with DiskConfig before sharing it across callers.
The default payload budget is 96 MiB (64 before Phase 16). Divide by the block size (64, 128,
256, 512 or 1024 KiB, default 1024 since Phase 16, when the default
budget became 96 MiB) and round down. Require at least four
slots. Reserve W + 3 slots atomically before HTTP preparation, where W
is the maximum simultaneous producers after network and memory caps.
The extra slots cover two FIFO entries and the writer. A static plan may
have more ranges than W. Only W producers can pump concurrently. A waiting
job holds no request or partial buffer reservation. Cancellation releases
its position. After the initial probe, return excess permits before creating
the pipeline. A full stream needs four slots. A dynamic plan is capped by
the initial pool size. Retain the remaining permits with the shared job
buffers until the last owner exits. Separate engines have separate budgets.

Use one lazily allocated vector per assembling producer. Move it through
the FIFO, write and return it to a per-job free list. Its lock covers
only push or pop. A directly forwarded Bytes block displaces a spare.
Digest rereads reuse a slot after producers finish. A full FIFO suspends
sends before the next HTTP read. The scheduler prices discarded work at
the configured block size. The memory contract covers logical payload
blocks and assembly capacity. Allow extra memory for HTTP/TLS frames
and backing allocations, task metadata, stacks, allocator and OS caches.
Measure process working set separately.

The existing job semaphore bounds writer threads. Each writer exclusively
owns one partial file, cursor, digest and range registry. On Windows, deny
other data opens and allow delete sharing for the final move. Use a trusted
destination directory. Check available volume space before writes. With
preallocation enabled, reserve the known nonzero length via fs2. Unknown
lengths grow on demand. Surface capacity, permission and sharing errors
at the operation that fails. No retry on a disk error. The parent awaits
writer cleanup and reports its original error.

Only the writer publishes watch updates, including the initial zero after
disk preparation. Copy the current sample and drop its borrow promptly.
Keeping a borrow while awaiting the next update or completion can stall
the writer. A progress reader never needs to retain the lock for rendering.

The caller and writer share a single atomic flag. Dropping a polled download
future cancels its child token. If abandonment claims the flag first, the
task becomes Cancelled and the writer cannot publish. If the writer claims
it after validation and sync, the no-clobber move may settle independently.
To get the final status and ensure cleanup, cancel via the token and await
the future. An abandoned future cannot deliver the final receipt. If the
move already owns the outcome, the detached task reads the terminal status
from a write-once cell set by the writer and rejects manual transitions.

### Durability boundary

Queued cursors are retry hints. Written cursors support progress. Neither
is durable. Preallocated file length never proves coverage. A pinned full
restart rewinds, discards range cursors and must overwrite the entire
object. After complete coverage and digest validation, sync the file once,
check cancellation and publish with no replacement. There is no per-block
sync or persisted intermediate checkpoint. A future recovery layer must
first fence the writer FIFO, snapshot written ranges and validators, sync
file data, then commit only that snapshot transactionally. Never infer
durability from a queue send, file length or progress. A crash during
publication can require directory reconciliation.

## Review amendments for phases 00–05

The [review decisions](DECISIONS.md) supersede earlier implementation
details about writer placement, metadata inheritance and admission.
The file writer uses a dedicated job-bounded thread. A failed writer
signals a private cancellation token. The producer forwards aligned
blocks or a known final chunk by reference and lazily allocates a
bounded assembly buffer for fragmented bodies. Progress still counts
successful writes. The caller must await completion after cancellation.

## Phase 05 connection management

Connection admission is independent of the Phase 04 range layout. The CLI
and DownloadConfig default to adaptive admission with a ceiling of eight.
The initial byte ranges still provide stable ownership and retry cursors.

### Client lifetime and capacity

An Engine keeps a ConnectionManager across downloads. To share a global
limit, give every participating engine a clone of the same manager. The
default Engine still accepts one job at a time. The manager caches up to
eight Reqwest clients in least-recently-used order, keyed by NetworkConfig
and exact extra trust root bytes. Eviction leaves in-flight clones usable.
Reqwest pools idle connections per origin. TLS negotiates HTTP/2 or
HTTP/1.1. Plain HTTP uses HTTP/1.1. The locked Reqwest 0.12.28 source
requires reqwest_unstable for HTTP/3. The stable build excludes it.

Every HEAD, probe, redirect hop, payload and retry reserves manager-wide,
hostname and task capacity together. The hostname key includes neither
scheme nor port. A single short critical section updates counters. No lock
is held across an await. Cancellation interrupts queueing. A guard releases
admission at EOF, error or drop. Active requests can drain after a reduction.
The host table holds up to 1024 names. Active and throttled hosts are
protected from eviction. A full protected table returns Busy.

### Controller and recovery

Start at up to two active workers. Compute EWMA on payload samples at
least 200 ms apart with weight 0.4 on the new rate. While saturated,
try one more slot after a positive baseline. Wait at least 400 ms. An
improvement above 10% supports another increase. Two inconclusive samples
during a trial or two substantial drops at the ceiling remove a slot.
Two transient failures within a sampling interval halve the adaptive limit.
A 429 or 503 reduces admission immediately, including in fixed mode.
Reductions impose a two-second cooldown. The minimum is one. New requests
are gated without cutting existing validated streams short.

The retry budget spans preparation, redirects, headers and interrupted
range bodies. Disable implicit Reqwest retries. Retry eligible transport
failures, 408, 429, 500, 502, 503 and 504 with exponential backoff and
uniform jitter between half and all of a 100 ms base doubling up to 3.2 s.
Use a shared host pause for 429 and 503, defaulting to one second without
a usable Retry-After. Accept seconds or HTTP dates. Keep the longest
outstanding host pause. If more than 30 seconds remain, return the status
and preserve the host deadline. Redirects also honor Retry-After.
Authentication, TLS validation, malformed responses and validator conflicts
fail without a retry. A partially consumed serial stream cannot be safely
resumed. Only validated ranges retry body reads from their queued cursor.

### Telemetry boundaries

- A worker is active during an admitted payload request. Requests also
  include metadata operations and may wait inside the HTTP stack. Active
  HTTP/2 streams count responses observed from headers through body release.
  Peer stream limits are enforced by the HTTP stack.
- Hyper HttpInfo identifies observed TCP endpoint pairs. Reuse means a
  repeated pair in a bounded history of 1024 entries across the manager.
  Endpoint recycling and proxies can affect this signal. The test server
  independently counts accepted TCP sockets. No addresses are logged.
- Worker, host and task rates count received payload bytes, including
  discarded or retried data. Progress counts only successful file writes.
  Short transfers use observed bytes over elapsed time before the first
  full EWMA window. Retry rate divides budget reservations by requests.
- Header latency is an EWMA with weight 0.2. First byte measures admission
  to the first nonempty payload chunk on the first delivering request.
  Admission wait sums request queue time. Worker idle time measures the
  scheduler's unassigned slots described below.

## Phase 04 adaptive range scheduling

The default remains static. `Engine::with_dynamic(DynamicConfig)` opts into
work stealing after the same strong-validator probe as Phase 03. The pool
starts up to the effective connection limit, capped at floor(length / minimum)
with a lower bound of one. A worker is a logical slot. Each assignment runs
as a Tokio task, reusing the shared client and semaphore. Finished slots
become idle and can be reassigned. Neither retries nor splits raise the cap.

### Registry and ownership

The scheduler is the sole registry writer. Each entry stores a half-open
u64 span, logical owner, state (running, stopping or done), start time,
baseline and measured throughput. A lease publishes its next queued offset
and observed request setup time atomically. The disk writer has a separate
cursor for each span. Only successful writes count toward global progress.

1. Request a cooperative stop of one producer. A stop interrupts a body
   read, while a block already being queued may finish. Whole-task
   cancellation also interrupts backpressure. Drop the old response and
   join its producer before issuing either replacement.
2. Recheck the final queued offset and benefit. A completed producer needs
   no replacement. If the remaining work no longer qualifies, resume the
   original suffix alone. Never reassign the already queued prefix.
3. For a split, send a boundary change through the same bounded FIFO as
   data. The writer checks the exact old cursor and bounds before shortening
   the parent and appending the new span. The two successor tasks can only
   enqueue after this message. Each pins its own request to the original
   representation. Unqueued bytes may travel twice but are written once.
4. Writer rejection, invalid responses and cancellation prevent publication.
   A 200 fallback still joins the pool before discarding partial output.
   Final coverage, digest and publication follow Phase 03.

### Work stealing policy

On completion and every 50 ms while capacity remains idle, sample queued
bytes per elapsed second since each assignment. Wait for at least 50 ms
of observation, validated headers and positive rates. For each eligible
suffix compare its current ETA with the larger of the two half-range ETAs
using the donor and fastest idle slot. Charge two request setup times
(at least the configured floor each) and one block at the donor rate.
Choose the greatest positive predicted saving, breaking ties by bytes left.
Both halves must meet the minimum. A global cooldown and attempt budget
include abandoned handoffs. At most one handoff is pending.

The receipt records accepted splits, total time across idle slots, elapsed
time from first to last completion in the pool and peak remaining-byte
spread sampled with an idle slot (zero remaining). This excludes final
hashing and publication. A full restart retains the discarded pool's
metrics. See [measurements](BENCHMARKS.md) for the limits of this heuristic.

## Phase 03 fixed-range downloads

One Engine still admits one task. A task can now use 1 through 64 static
segments, with 8 by default. A shared Reqwest client handles the probe,
workers and retries. No desktop or database dependency is required.

### Admission and version checks

- For parallel mode, even an advertised Accept-Ranges value requires a
  one-byte GET. Require 206, exact Content-Range, a one-byte body, a known
  total greater than one, identity encoding and a strong ETag from that GET.
  Explicitly unsupported ranges, weak or missing validators and unknown totals
  stay serial. A 200 probe is the full stream. Invalid probes fail closed.
- Pin the resolved URL, strong ETag and length. Send If-Match on every
  segment and retry. No worker follows a new redirect. Require the same
  ETag, identity encoding, exact inclusive endpoints and total, matching
  Content-Length when present, and exactly the requested number of bytes.
- A worker receiving 200 discards the response, stops sibling tasks, resets
  the temporary file and progress, then requests a full pinned GET. The reset
  follows all previously queued writes. No full response is appended at an
  offset. Conflicting validators and 412 fail the task. For 416, compare
  bytes */N with the known total. A mismatched size fails. A consistent
  rejection of the initial probe allows a full GET. A rejection of a valid
  worker interval fails without publishing.

### Scheduling, writes and verification

For size S and N = min(S, requested segments), split into N consecutive
half-open intervals. Each receives floor(S/N) bytes and the first S mod N
intervals receive one extra byte. All offsets and lengths are u64. Each
interval has a fixed end. A JoinSet owns its tasks. A semaphore caps in-flight
requests at the minimum of requested, global and per-origin limits.

Each producer fills at most a 256 KiB block and queues indexed writes via a
shared two-slot channel. One blocking writer owns the .part file. It validates
the next contiguous offset per interval, seeks, writes and increments the
aggregate only on successful writes. Workers advance their retry cursor only
after enqueue succeeds. An unqueued tail can be requested again without
double-counting. Retry waits release the permit. The shared budget defaults
to two retries, with cancellable exponential backoff from 100 ms to 1.6 s.
HTTP status errors, including 429, are not automatically retried.

The task remains Downloading while individual workers retry. Cancellation
interrupts semaphore waits, requests, reads, channel sends and backoff.
On failure, abort and join siblings before finishing the writer. Complete
only after every cursor reaches its end and total coverage matches. Hash
the assembled file in order using one reusable block, compare any expected
SHA-256, sync and publish with the same no-clobber rule as serial transfers.
Neither file size nor an individual segment determines buffer capacity.

## Phase 02 serial transfer path

Cargo now has four members. The headless CLI and desktop depend on
`download-engine`, which uses `http-transport` and `shared-types`. Only
the CLI invokes downloads. No Tauri types or runtime are required by the CLI.

1. Each Engine admits one task via a non-waiting semaphore. A concurrent call
   returns Busy without changing its task. The caller supplies a CancellationToken,
   transfer options and a bounded watch sender for progress. No retry or multi-range
   scheduler runs in this phase.
2. Reqwest uses rustls with certificate and hostname checks. The test API can
   add a private CA to one client. The CLI uses the built-in roots. Requests
   advertise identity encoding and all automatic content decoders are disabled.
   The connect deadline covers the handshake. The read deadline covers the wait
   for response headers and inactivity between body reads.
3. HEAD provides provisional length, media type, Content-Disposition, ETag,
   Last-Modified and range support. If HEAD returns 405/501, support is unknown
   or the size is missing without an explicit refusal of ranges, try bytes=0-0.
   Validate a 206 and consume exactly one byte before a separate full GET.
   Reuse an ignored probe (200). A 416 with bytes */0 requires a full empty
   response. Advertised support is distinct from confirmed support.
4. Each request follows at most the caller's redirect budget. Validate schemes
   and credentials on every hop. Reject HTTPS downgrades. No URL is logged.
   Reject conflicting lengths or ETags and unsolicited partial content. A
   valid final 200 with no size may stream until the HTTP body ends.
5. A single producer batches at most 256 KiB per block with a 200 ms flush
   deadline. A two-slot Tokio channel backpressures it. A blocking worker owns
   the same-directory random .part file and hashes bytes after each write.
   No payload-sized allocation is required. A watch channel retains one
   snapshot. Speed is written bytes divided by monotonic elapsed worker time.
   ETA requires a known total and positive observed rate.
6. The producer requests verification only after clean EOF. The worker checks
   length, optional trusted SHA-256 and syncs the file. Cancellation wins up
   to the final check before no-clobber publication. On Windows tempfile uses
   a same-directory non-replacing move. A successful move commits the result.
   Earlier errors return Failed or Cancelled after the writer settles. Partial
   files are removed on normal unwinding. Crash recovery is deferred.

## Phase 01 implementation

Phase 01 introduced three members. The original dependency direction was
`apps/desktop/src-tauri` -> `crates/download-engine` -> `crates/shared-types`.
The two libraries can be tested without building Tauri. The pnpm workspace
includes the desktop frontend and the Manifest V3 popup. The popup reads its
own manifest and has no browser permissions or native bridge.

The Tauri host owns one Engine and registers only `engine_status`. React uses
TanStack Query to request a snapshot at startup and on explicit refresh.
The snapshot contains the crate version, platform, architecture and uptimeMs
from a monotonic clock. The client validates the wire shape before rendering
and indicates failed checks. A response confirms IPC connectivity only.
The frontend cannot create or change a task. There is no global client state
requiring Zustand yet. No network client or persistence runs in this phase.

### Domain invariants

- DownloadTask in download-engine owns the nonzero ID, HTTP(S) source,
  destination, immutable configuration, status and retry counter. Source
  validation rejects embedded credentials. An explicit file path takes priority.
  An existing directory selects a safe UTF-8 filename* or filename parameter,
  then the decoded last URL component. Reject traversal, separators, device
  names, alternate streams, control characters and trailing dots or spaces.
- shared-types defines DownloadStatus, DownloadError, DownloadSegment,
  DownloadProgress, NetworkConfig and DownloadConfig. A segment is a nonempty
  half-open byte interval. Written bytes cannot exceed a known total. Unknown
  length differs from zero. These are value objects with no simulated data.
- The caller supplies nonzero segment and connection limits and positive
  connect and idle timeouts. The per-origin limit cannot exceed the global
  limit. Entering Retrying consumes one retry. A zero budget disables retries.
- Invalid transitions and exhausted budgets return typed errors without
  changing state. Structured tracing records status requests and successful
  transitions. URLs, local paths and credentials stay out of trace events.

### Task state machine

Every new task starts Pending. Each row lists all permitted direct successors.
Both transfer paths request Completed only after verification and
publication. Other transitions describe the domain model for future workers.

| From                         | Allowed next states                             |
| ---------------------------- | ----------------------------------------------- |
| Pending                      | Probing, Cancelled                              |
| Probing                      | Queued, Retrying, Failed, Cancelled             |
| Queued                       | Downloading, Paused, Cancelled                  |
| Downloading                  | Pausing, Retrying, Verifying, Failed, Cancelled |
| Pausing                      | Paused, Failed, Cancelled                       |
| Paused                       | Probing, Cancelled                              |
| Retrying                     | Probing, Failed, Cancelled                      |
| Verifying                    | Completed, Failed, Cancelled                    |
| Completed, Failed, Cancelled | None                                            |

Task-level resume and retry require a fresh probe. In-flight segment retries
reuse the pinned validator. A queued task has no writes to
settle and may pause directly. Active writes require the Pausing state.
The unit suite covers the 121 possible ordered pairs.

## Target dependency boundaries

The Rust engine owns transfer behavior. It must build and run headlessly.
Desktop and browser adapters depend on the engine contract. The engine must
never import UI, browser or Tauri types. Start with modules and introduce
separate crates only when a build or dependency boundary requires them.

| Component       | Responsibility                                                                                                   |
| --------------- | ---------------------------------------------------------------------------------------------------------------- |
| Engine          | Validate requests, schedule work, handle HTTP, track bytes and enforce state transitions.                        |
| Storage         | Manage partial files, checkpoints, SQLite transactions and recovery.                                             |
| Desktop host    | Validate Tauri 2 commands, invoke the engine and forward snapshots and events.                                   |
| React client    | Render observed state and collect user actions. Use TanStack Query for snapshots and Zustand for local UI state. |
| Browser adapter | Pass approved requests from a Manifest V3 extension through Native Messaging.                                    |
| Media adapter   | Run FFmpeg on local inputs for explicitly supported media operations.                                            |

The Phase 11 Chromium extension client uses a prepare/commit handoff. A
prepare response must contain a durable reservation bound to the transaction
ID; the extension journals that token before cancelling an existing browser
download. A commit carries the same token and transaction ID and must be
idempotent in the native host. This client-side contract does not claim host
installation or live desktop integration.

## Proposed transfer flow

1. Validate the URL, destination and policy before scheduling. Resolve Windows
   paths at runtime. Treat remote filenames as untrusted input and prevent
   directory traversal, reserved names and unintended overwrites.
2. Admit work under global and per-origin limits. Use bounded channels and
   backpressure. Keep controls responsive when progress consumers are slow.
3. Stream the response through bounded buffers into a partial file. Keep
   blocking file operations, SQLite work and heavy computation off Tokio
   workers. Limit outstanding work even when using blocking workers.
4. Track unique written bytes. Derive transfer speed from observed byte
   deltas and monotonic elapsed time. Show unknown totals as indeterminate.
   Allow clients to refresh snapshots after missed events.
5. Verify coverage, expected length when known and any trusted expected
   digest before publishing the file. Finalize without silently replacing
   another file. Report success only after finalization succeeds.

## HTTP and cancellation

Use Reqwest with TLS verification. Bound connection setup, waits for headers,
body inactivity, redirects and retry attempts. Propagate cancellation through
queued work, active requests, body reads and backoff. Stop new writes and
settle outstanding writes before reporting that a transfer has stopped.

Respect server throttling across concurrent workers. Honor Retry-After when
applicable. Revalidate redirect destinations and prevent sensitive headers
from crossing trust boundaries. Redact credentials and signed URL parameters.

For resumed or segmented transfers, require evidence that the representation
is unchanged. Validate each partial response, Content-Range, byte count and
encoding before accepting bytes. Never append a full 200 response at a
nonzero offset. Reconcile a 416 response against local coverage and remote
metadata. Restart safely or fail when identity or coverage is uncertain.

## Phase 10 production desktop UI

The desktop host (`apps/desktop/src-tauri/`, binary `dkm.exe`, product name
**DKM - Download Kinetic Manager**) wraps `download-engine::Store` and a
single shared `Engine` (cloned per job when toggling dynamic segmentation so
all transfers share one payload budget and connection pool) inside
`DownloadManager` without coupling the engine crate to Tauri.

- **Event-driven telemetry and shutdown**: `Store::run_with_telemetry` emits
  throttled `SegmentProgress` updates and `Progress::current_bytes_per_second`
  on bounded watch channels. `DownloadManager::progress_loop` reads
  settings before locking `inner`, sleeps on `tokio::sync::Notify` when idle
  (waking immediately via `tokio::select!` on queue/settings/shutdown events),
  pumps queued jobs when slots free up, and emits batched
  `downloads:progress` payloads at `4–10 Hz` (configurable via
  `DesktopSettings::progress_hz`, capped 120-point history). Raw network
  chunks never cross IPC. `shutdown_gracefully()` pauses active jobs and
  waits up to 3 seconds for checkpoints before exiting.
- **Windowing, localization, and tray**: `tauri.conf.json` configures a
  frameless dark-navy main window (`decorations: false`, `#0B0F19`,
  `identifier: "app.dkm.desktop"`) and supports independent details windows
  (`?window=details&id=<id>`, dark background color). `tray.rs` registers
  `dkm-tray` with live English (`en`) / Vietnamese (`vi`) menus and tooltips
  synchronized via `settings:changed`.
- **Frontend state and rendering**: A normalized Zustand store (`byId`,
  `ids`, `locale`), pure `i18n.ts` and `ipcParsers.ts` modules, `React.memo`
  table rows, CSS container-query columns (`@container`), windowed
  virtualization (`computeVirtualRange` with scroll-clamp), and a
  `ResizeObserver`-backed SVG `ThroughputChart` (honest `liveBps` readout)
  keep UI rendering responsive under concurrent transfers. TanStack Query
  loads initial snapshots and settings; ongoing updates arrive strictly via
  Tauri events.

## Recovery and integration

Checkpoint only byte ranges whose writes have reached the required durability
boundary. SQLite and the filesystem can disagree after a crash. On startup,
reconcile both with remote validators before resuming. Test crashes before and
after checkpoint commits and final file publication. Preserve unrelated files.

Validate command schemas and bound message sizes at both IPC boundaries.
Restrict browser callers to authorized extensions. Do not expose arbitrary
shell commands. Pass validated arguments to FFmpeg, handle cancellation and
exit failures, and retain source files until output validation succeeds.

FFmpeg distribution remains open.

## Phase 13 media engine

`crates/media-engine` is independent of Tauri and `download-engine`. It
depends on Tokio, Reqwest with rustls, quick-xml and url.

- `hls` and `dash` turn a manifest into a `Catalog` of choices.
- `tracks` turns whole files that a page player fetched by script into a
  `Catalog` (ADR-022): it reads each file's start with a site `fetch::Auth`
  (cookie and referrer, memory only), refuses encryption, identifies it with
  FFprobe and pairs video with audio by duration.
- `job::plan` resolves the selected choices into tracks of ordered segments.
- `job::run` downloads segments with a bounded `JoinSet` and writes each one
  through `.part` and rename. It concatenates them on a blocking thread and
  calls external `ffmpeg`/`ffprobe` through `tools`.
- Progress uses a `watch` channel and cancellation a `CancellationToken`.

Ownership direction: `apps/desktop/src-tauri` -> `crates/media-engine`. The
desktop's `MediaJobs` owns persistence in `media.sqlite` and a two-slot
semaphore. `DownloadManager` merges media snapshots into its list and
progress batches, and routes commands by ID. One ID allocator serves both
kinds, so IDs never collide. The extension reaches media through
`inspectMedia` and `addMedia` (see [Native Messaging](NATIVE-MESSAGING.md),
ADR-017 to ADR-022).
