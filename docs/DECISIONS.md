# Architecture decisions

## ADR-016 - User-scoped IPC and durable admission

Use a bounded SQLite mailbox under a protected current-user ACL. This keeps
the Rust workspace free of unsafe Windows calls and avoids a network listener.
The trade-off is polling latency and one dedicated blocking consumer.
Scope request IDs to the extension origin. Bind operation and payload before
admission, then atomically attach the receipt to the queued task. Keep the
receipt when users remove a task to prevent replay after restart.
See [verification](phase-12-checks.txt).

The accepted decisions below come from the initial project brief. They define
constraints for future work. Implementation status lives in [Progress](PROGRESS.md).

## ADR-001 - Independent Rust engine

**Accepted.** Use stable Rust, Tokio and Reqwest. Cargo manages Rust packages.
Keep transfer logic independent of Tauri and browser integrations. Exclude
IDM, aria2c and other download managers from the engine.

This makes headless verification possible and leaves VelocityDM responsible
for HTTP behavior, scheduling, recovery and integrity.

## ADR-002 - Windows desktop and persistence

**Accepted.** Use Tauri 2, React, TypeScript, Vite, Tailwind CSS, shadcn/ui,
Zustand, TanStack Query and pnpm. Use SQLite for persistence.

The desktop must reflect actual engine activity. Persistence must support
recovery without requiring the UI to stay open. The SQLite binding, migration
strategy and durability settings require evaluation against recovery tests.

## ADR-003 - Browser and media boundaries

**Accepted.** Use Manifest V3 and Native Messaging for browser integration.
Use FFmpeg for media processing. Keep network transfer ownership in Rust.

This introduces external process boundaries. Validate inputs, handle process
failure and test installation and cancellation on Windows.

## ADR-004 - Evidence before completion

**Accepted.** Require real test evidence for phase completion and matched
benchmark conditions for performance comparisons. Record failures and
limitations alongside successes to make results reproducible.

## ADR-005 - Validate metadata at the response boundary

**Accepted during the Phase 00–05 review.** A HEAD request and a GET
may follow different redirect chains. Use the final resource URL as the
boundary for inherited metadata. Reject ambiguous singleton headers,
signed range totals and Content-Range on a full 200. Do not carry a
suggested filename or entity tag from another URL. This may forgo a
useful HEAD hint for rotating signed URLs. The GET remains authoritative.

## ADR-006 - Isolate long-running file writers

**Accepted during review.** A writer waiting for a bounded channel can
occupy the last Tokio blocking slot needed by other operations. Use one
named OS thread per admitted transfer and return its result by oneshot.
Hold the existing job permit through cleanup. Keep the two-block queue
and ordered boundary checks. Signal a private child token on writer error
so network waits stop without cancelling a caller-owned token. The cost
is a thread stack per admitted transfer. Size the job cap accordingly.

## ADR-007 - Use one admission domain per task

**Accepted during review.** A network monitor carries the request budget,
the controller and its counters. Reject configuration mismatches and
sharing a monitor between independent live notification domains. Each
would otherwise have its own queue and could miss capacity released in
the other. Include the manager's hard host cap when planning ranges.
Do not initiate stealing while the current admission limits leave no
slot. Recheck the actual limits at every request.

The [review evidence](review-checks.txt) records the baseline failures,
regression tests and resulting file hashes for these decisions.

## ADR-008 - Reserve bounded pipelines and retain one file owner

**Accepted for Phase 06.** Reserve whole pipelines with a fair semaphore
before opening a network stream. This avoids holding a response while
waiting for memory or deadlocking on partial reservations. A large job
can delay smaller jobs. Keep a two-slot FIFO, a single writer per admitted
task and the final durability boundary from ADR-006. The one-owner design
preserves split and restart ordering without a shared seek cursor or a
second merge pass. Use safe fs2 calls for volume and allocation operations.
Keep preallocation opt-in because a declared length can be untrusted and
filesystems differ. Default to 256 KiB and reuse assembly vectors. See
[storage measurements](BENCHMARKS.md) for allocation and latency trade-offs.

## ADR-009 - Fence abandoned downloads and release unused payload slots

**Accepted during the Phase 06 review.** A queued Finish could outlive its
caller during a slow write. Use a drop guard and a single atomic claim for
abandonment versus publication. Never cancel a caller-owned token. Keep
the filesystem move on its owner thread. Cancellation after the claim
cannot reliably reverse a Windows rename. Store the result of a claimed
move in a write-once cell. If the future is dropped at this boundary, task
status still follows the actual move. Await completion for the receipt or
detailed error. See the [review log](phase-06-review-checks.txt).

Move the initial watch send to the writer after disk preparation. A reader
can hold the watch lock, so sending on a current-thread executor can stall
network timers. Reader discipline is still needed on the writer side.

Keep atomic worst-case budget admission. Once the source and initial
pool size are known, split off unused permits before sharing the buffer
pool. This covers serial responses, short files and reduced dynamic pools.
Do not grow a running pool beyond its reservation. Preserve FIFO ordering
and the existing static partition count.

## ADR-010 - SQLite checkpoints and publication intent

**Accepted for Phase 07.** Use bundled SQLite with WAL, FULL synchronous
commits and versioned transactional migrations. WAL permits readers to
observe the previous commit during snapshot replacement. It still serializes
writers and requires writable sidecar files on a local volume. The WAL test
holds an uncommitted update on one connection and verifies a separate reader
sees the old state. Process termination during replacement preserves the
prior cursors. These are correctness results. No speed advantage is assumed.

Keep the journal adjacent to the engine writer. It owns SQL snapshot logic
and can only advance after file sync. No database transaction spans network
waits, hashing or file sync. Use a short transaction for publication intent
before rename because SQLite cannot atomically commit a filesystem move.
Store per-span SHA-256 rather than serialized implementation-specific hasher
state. Recovery rereads durable bytes at the cost of startup I/O.

Protect credentials by omitting query-bearing and fragment-bearing source
URLs from SQLite. Bind reuse to a digest of the resolved URL. Allow a rotated
query on the same resolved path only with an expected SHA-256 and matching
validators. Other changes trigger a clean restart. Do not use weak ETags
or Last-Modified alone to authorize byte reuse. The CLI takes URLs on stdin.

## ADR-011 - Bind durable jobs to local file identity

**Accepted in the Phase 07 review.** A pathname and valid segment digests
alone did not establish ownership for truncation, deletion or publication.
Migration 2 adds a nullable file_key in the same transaction as the migration
record and user_version update. Use the volume serial and file index on
Windows via winapi-util. Require one link and reject reparse points. The
Unix branch uses device and inode. Recheck identity on the writer handle
and around publication. On mismatch, detach the old path and preserve its
contents. A legacy resumable file must pass the prefix checks before adoption.
Legacy publication intents use the recorded digest and length.

Hold the verified file open through publication settlement. Recovery also
checks the committed count and any independent expected SHA-256. Preserve
the prior snapshot on probe failures. Discard unsafe snapshots on rejected
producer data or failed integrity checks. Copy bounded segment metadata out
of SQLite before hashing so that long reads do not pin a WAL snapshot.
See [review evidence](phase-07-review-checks.txt).

## ADR-012 - Phase 09 benchmark harness, CA isolation, and bounded verification reads

**Accepted during the Phase 09 review.** Keep the benchmark suite
independent of IDM automation and keep `unsafe_code = "forbid"` with zero
new Cargo dependencies.

- Restrict `--benchmark-ca` strictly to `https://127.0.0.1`, cap PEM input
  at 64 KiB, and force `max_redirects = 0` whenever a custom benchmark CA
  is supplied so a loopback server cannot redirect trust onto an external
  origin.
- Reuse the job's payload permit budget during final parallel verification:
  `Buffers::take_verify_buffer()` clears remaining idle producer vectors
  before resizing up to `min(block_bytes * 4, 1 MiB, reserved_bytes)`.
- Track the writer's OS file offset with `Option<u64>` instead of assuming
  offset `0` at startup. Durable resume can leave the reopened handle past
  zero after prefix verification; unknown positions must always seek.
- Retain `256 KiB` as the global default block size. `--block-kib 1024`
  achieved 5/5 paired wins on 100 MB (+12.5%) and 1 GB (+23.0%) static
  multi-connection transfers on NTFS, but regressed serial transfers
  (-4.0% / -10.1%), so it remains a workload-specific tuning flag.
- Revert inline Span-0 SHA-256 hashing, `multi_thread(4)`, `Body` chunk
  coalescing, and 50 ms watch throttling after paired A/B trials showed
  regressions on 1 GB total elapsed time.

## ADR-013 - Event-driven desktop IPC, tray integration, and offline dependency boundaries

**Accepted in Phase 10.** Keep `download-engine` independent of Tauri, keep
`unsafe_code = "forbid"`, and avoid adding uncached Cargo dependencies to
`Cargo.lock`.

- Use `tauri = { version = "2", features = ["tray-icon"] }` with
  `app.default_window_icon()` for the system tray instead of enabling
  `image-ico` or `image-png` (which require uncached crates offline).
- Keep `progress_loop` idle on `tokio::sync::Notify` and drive queue
  replenishment from the same loop instead of recursive async calls between
  `pump_queue` and `settle_run`.
- Emit batched scalar snapshots and segment offsets at a user-configurable
  4–10 Hz rate (`downloads:progress`). Never forward raw payload chunks or
  poll continuously from the frontend.
- Keep `Progress::eta_seconds` computed from cumulative average rate for
  compatibility with Phase 02 monotonic progress contracts while exposing
  `current_bytes_per_second` for live UI readouts.
- Surface completion and failure notices via in-app toast banners
  (`downloads:notification`) and tray tooltip state until an OS notification
  plugin is approved and cached in `Cargo.lock`.

## ADR-014 - Rebrand to DKM, bilingual EN/VI localization, and Phase 10 review fixes

**Accepted during the Phase 10 review.** Keep `unsafe_code = "forbid"`,
keep `download-engine` independent of Tauri, and leave `Cargo.lock`
unchanged offline.

- **Brand rename**: Rename the user-facing product, tray icon ID
  (`dkm-tray`), app identifier (`app.dkm.desktop`), window titles, HTML
  titles, MV3 popup metadata, and default executable (`[[bin]] name = "dkm"`,
  `default-run = "dkm"`) to **DKM - Download Kinetic Manager**. Retain the
  internal Cargo package name `velocitydm` and legacy `VELOCITYDM_DATA_DIR` /
  `VELOCITYDM_DOWNLOAD_DIR` env fallbacks (plus fallback to existing
  `velocitydm.sqlite` when `dkm.sqlite` does not yet exist) so `Cargo.lock`
  remains locked offline and existing user data continues working.
- **EN/VI localization**: Persist `language` (`"en"` default, validated
  `"en" | "vi"`, backward-compatible via `#[serde(default)]`) in
  `DesktopSettings`. Keep `apps/desktop/src/lib/i18n.ts` dependency-free so
  Node tests enforce key parity. Broadcast `settings:changed` to keep main
  and standalone details windows synchronized, and rebuild tray menus and
  tooltips live on language change.
- **Shared `Engine` budget & graceful shutdown**: Derive `Clone` on
  `Budget` and `Engine` so concurrent downloads share one payload memory
  budget, connection pool, and admission semaphore. Run graceful pause +
  bounded wait (`3 s`) on `quit_app`, tray quit, and main window close
  (when `close_to_tray` is disabled), and read `settings` before locking
  `inner` in `progress_loop`.

## ADR-015 - Browser ownership before a durable handoff

**Accepted for the Phase 11 client.** Use DKM branding and keep automatic
capture off until the user opts in. Chromium DownloadItem has no reliable
HTTP method. Use optional per-site access and a short-lived attachment
observation to gate offers. Never infer GET from the filename alone.
Require desktop validation of the strong ETag and length before cancelling
an existing browser download. Manual links require explicit review.

Persist opaque recovery information before cancellation. A lost commit
reply must be retried using the original ID and durable reservation. Prepare
must return an opaque, restart-safe reservation; commit must bind to it and be
idempotent. The client stores the reservation before cancelling a browser
download, and only a confirmed USER_CANCELED state authorizes commit. Client
protocol behavior is tested with injected host responses. End-to-end
ownership guarantees require a separately implemented and registered Native
Messaging host.

## ADR-016 - Native host stdio handles are not inherited by the desktop

**Accepted 2026-12-25 with user approval.** Chromium starts `dkm-native.exe`
with inheritable stdio pipe handles. Rust's `Command` on Windows creates
children with handle inheritance enabled, so a cold-launched `dkm.exe` kept
the browser's pipes open for its whole lifetime after the host exited.

Before launching the desktop, the host clears `HANDLE_FLAG_INHERIT` on its
own stdin, stdout and stderr with `SetHandleInformation` from `windows-sys`
0.61, which was already in the lockfile. This is the workspace's only
`unsafe` block. `crates/native-host` sets `unsafe_code = "deny"` instead of
the workspace `forbid`, and only `src/inherit.rs` allows it. The safety
argument is in that file. Safe alternatives are insufficient: std has no
stable API for handle inheritance, and `raw_attribute` is nightly-only.
A failure leaves the old behavior and does not block admission.

`crates/native-host/tests/handles.rs` launches a fake desktop that outlives
the host. It failed at 15.5 s without the change and passes at 4.8 s.

## ADR-017 - External FFmpeg, not bundled

Status: approved by the user for Phase 13.

Media merging and verification need FFmpeg and FFprobe. The Windows builds
used in development (gyan.dev "essentials" 9.1) are GPLv3 because they
enable GPL components such as libx264 and libx265. Bundling them would make
the DKM distribution subject to GPLv3 terms. An LGPL-only build would need
its own build and audit.

DKM does not ship FFmpeg. The desktop looks for `ffmpeg` and `ffprobe` in
the folder set in Settings (`ffmpegDir`, which must be absolute), or else on
PATH. It runs them as separate processes, so DKM is not linked to them. A
missing tool is reported as `ffmpegMissing`. Only stream copy is used, so no
encoder is needed.

New Rust dependencies are permissive: quick-xml (MIT), rusqlite and bundled
SQLite (MIT and public domain), and windows-sys (MIT or Apache-2.0).
Revisit before packaging an installer.

## ADR-018 - Query strings are allowed for media requests only

Status: approved by the user for Phase 13.

Streaming CDNs sign manifest and segment URLs in the query. Without a query
almost no real HLS or DASH source works. `captureMedia`, `inspectMedia` and
`addMedia` accept a query. Fragments, credentials and non-HTTP schemes are
still refused. Ordinary downloads keep the Phase 12 rule of no query.

- The desktop stores the full URL in `media.sqlite` so a job can resume.
- Logs, snapshots and the UI show it through `redact`, which replaces the
  query with `?…`.
- The extension sends no cookies or headers.
- Redirects may not leave HTTPS and must pass the same URL check.

A token that has expired fails a resume with `status`. The user must start
the job again from the page.

## ADR-019 - Media detection asks for all-site access once

Status: superseded by ADR-021.

Showing a button on any video page requires seeing that page's media
responses and injecting a content script. Detection is off by default. The
popup switch calls `chrome.permissions.request` for `http://*/*` and
`https://*/*` inside the click. Only then does the worker register the
`dkm-media` content script.

- The worker keeps at most 20 candidates per tab, in session storage, for
  30 minutes. A candidate is only a URL, its kind and a time.
- Candidates are only GET responses with an HLS, DASH or whole audio/video
  content type. Segments, pages and other requests are ignored.
- Candidates are cleared when the tab navigates or closes.
- Content scripts refer to candidates by an opaque key. A page cannot make
  DKM fetch a URL of its choosing.
- Turning detection off unregisters the script and clears candidates.
  Revoking the permission does the same.

## ADR-020 - Phase 13 review corrections

Status: implemented. These are corrections within the approved
architecture; no stack change.

- Media state changes use `Notify::notify_one`, so a change is never lost.
- `MediaJobs::add` claims the request key before planning and removes its
  work folder on any later failure. A concurrent retry gets `busy`.
- Content-script checks are throttled, not debounced.
- In the extension worker, native media calls run outside the queue that
  records candidates. Inspect results are kept per tab.

- The worker closes every native port after its reply (P13-R9, found in the
  live Brave test). The empty `.dkm-media` folder is removed (P13-R10).

- The extension reads the start of each HLS playlist it detects, without
  cookies, to hide variants of a known master (P13-R11). This is the only
  request the extension makes on its own; it fetches a URL the page already
  loaded.

- A direct media file counts only when a media element loads it (P13-R14).
- The extension UI is available in English and Vietnamese, chosen in the
  popup. It follows the browser language until the user picks one. Code,
  logs and documentation stay English (AGENTS rule 16 covers code, not UI
  text).

Findings and evidence are in [Known issues](KNOWN_ISSUES.md) (P13-R1 to R15).

## ADR-021 - Install-time site access and media detection on by default

Status: approved by the user on 2026-12-26. Supersedes ADR-019 and the
optional-host-permission model of Phase 11.

Users expect the "Download Video" button on every video page right after
installing, as with other download managers, without enabling anything. The
manifest therefore declares `host_permissions` for `http://*/*` and
`https://*/*`. The browser shows its all-sites warning once, at install.
`optional_host_permissions` is removed. Media detection defaults to on, and
stored settings without the field are treated as on. An explicit off is kept.

What stays the same:

- The `dkm-media` content script is still registered at runtime, so the popup
  switch can stop it without an extension update.
- Only HLS, DASH and whole audio/video GET responses are recorded, at most 20
  per tab, and a page refers to them only by opaque key.
- Users can still restrict site access in the browser. Download capture
  checks the exact origin with `chrome.permissions.contains`. Media detection
  needs no all-sites check: the browser runs the content script and
  `webRequest` events only on sites the extension may still access. `extension:smoke` covers this by
  removing `host_permissions` from the unpacked copy.

Trade-offs accepted:

- An all-sites warning at install.
- Existing installs of the older version are disabled on update until the user
  accepts the new permission.
- Stricter store review.
- The extension sees media responses from the moment it is installed.

## ADR-022 - Page tracks: script-fetched media files with site cookies

Status: accepted by the user on 2026-12-26 ("Bắt request chung").

Problem: Facebook, TikTok and similar players feed MediaSource from whole
MP4 files that they fetch by script in byte ranges, often one file per video
and audio track. ADR-020 (P13-R14) stopped listing those chunks as files, so
such sites showed no button. TikTok's CDN also expects the site's cookies.

Options considered:

1. Generic request capture (chosen). Record script-fetched video and audio
   responses, collapse byte-range parameters to one file URL, let the
   desktop identify each file from its first bytes and pair video with audio.
2. Record MediaSource buffers in the page. Works with any player but needs
   the whole video played, holds it in memory and must detect EME.
3. Site-specific parsers of page data. Breaks whenever a site changes.

Decision:

- Extension: responses of resource type `xmlhttprequest` or `other` with a
  video or audio content type become `track` candidates. `bytestart`,
  `byteend` and `range` query parameters are removed. Tracks are hidden when
  the tab has an HLS or DASH manifest. They are offered as one item, "Page
  video · N files", up to 8 newest files.
- New `cookies` permission. When the user opens that item, the worker reads
  the browser's cookies for each file URL (`chrome.cookies.getAll`) and
  sends them with the tab origin as referrer in `inspectMedia`/`addMedia`
  `tracks`. Session storage keeps only URLs.
- Native protocol: `tracks` (1-8 entries of url, cookie, referer) replaces
  `url` for those two operations. Cookies are limited to 8 KiB without
  control characters; referrers must be plain HTTP(S) URLs.
- Media engine: `tracks::inspect` reads 1 MiB from each file with a Range
  request, refuses encrypted tracks (`encv`, `enca` or `pssh` before `mdat`),
  identifies kind and size with FFprobe and pairs each video-only file with
  the audio file of the closest duration (within 1.5 s), or none.
  Choices report their duration. The extension lists choices whose duration
  matches the playing video first.
- `fetch::Auth` holds the cookie as a sensitive header value. It is attached
  per track, never serialised into the plan, never logged, and kept in
  memory by the desktop job. reqwest removes it on cross-origin redirects;
  a test covers this.

- File names: the content script reads, only when the user picks a quality,
  the Media Session title or the caption-like text around the playing
  element (no site-specific selectors), then og:title or the page title.
- Identification runs within the reply deadline; late files are skipped,
  and results are cached by URL for 10 minutes (no cookies cached).

Consequences: no site data format is read, so a site changing
its layout does not break detection. A job that needs cookies and is resumed
after a desktop restart fails with the server's status and must be added
again. The native mailbox briefly stores the request, including cookies, in
the local profile database (secure_delete is on, and the row is removed
after delivery). DRM and encrypted streams remain refused.

## ADR-023 - Phase 14 dependencies and delivery

Status: accepted by the user on 2026-12-26 ("Duyệt tất cả", "Làm liên tục cả
4 phần").

New dependencies:

- `keyring` for proxy and header secrets in Windows Credential Manager. The
  crate wraps the Win32 calls, so DKM keeps `unsafe_code = "forbid"`.
- reqwest feature `socks` for SOCKS5 (socks5h by default).
- `md-5` and `sha1` next to the existing `sha2` for user checksums.
- Official Tauri plugins: `autostart`, `notification`, `clipboard-manager`,
  `opener` and `dialog`.

Delivery: slices 14A Network, 14B Download, 14C Desktop and 14D Hardening
are implemented one after another, each tested and committed, with one
report at the end of the phase. See [Phase 14](PHASE-14.md).

Additions made during implementation, confirmed by the user on 2026-12-26:

- `chrono` (already in the dependency tree through Tauri) is a direct
  desktop dependency for the schedule's local time and weekday.
- Tokio's `process` feature in the desktop runs `shutdown.exe` from the
  Windows system folder after the confirmed "shut down when done".
- npm `@tauri-apps/plugin-dialog` is the JavaScript side of the approved
  dialog plugin.
- No CSV crate: imports use a small RFC 4180 line parser with tests.
- `tauri-plugin-single-instance` (approved 2026-12-26): a second launch
  shows the running app's window instead of exiting silently. The data
  directory lock stays as a guard for other copies of the program.

Design points that differ from the plan:

- History export always redacts query values; the store keeps no full
  source URL for display, so a "full URL" export option is not offered.
- Global headers refuse `Authorization` and `Cookie`, which would go to
  every site; those are accepted per download and kept in Credential
  Manager.
- Per-download options live in the desktop's own `options.sqlite`, keyed
  by download ID, and never contain secret values.
- Review on 2026-12-27 (no stack or architecture change): secrets longer
  than one Credential Manager entry allows (1024 UTF-16 characters) are
  split over entries named `<account>#1` … `#7`, up to 8 KiB, so a full
  `Cookie` header can still be kept out of plaintext. "Shut down when
  done" waits for downloads paused by the schedule and for pending
  automatic retries, because neither has finished.

## ADR-024 - Phase 15 security tooling and hardening

Status: accepted under the Phase 15 request of 2026-12-27 (no stack change).

- `cargo-audit` and `cargo-deny` 0.21.0 run locally from
  `.dev-tools/cargo-tools`; 0.21.0 is the newest cargo-deny for the
  workspace's Rust 1.91. Upgrading Rust is a stack change and was not made.
  Policy in `deny.toml`: Windows target graph, vulnerabilities,
  unmaintained, unsound and yanked crates fail, permissive licenses plus
  MPL-2.0, crates.io only. Exceptions need a reason and a review date.
- `proptest`, already a dev dependency of the engine, is also used by
  `http-transport`, `dkm-native` and the desktop tests. No new crate.
- `media-engine` depends on the workspace's `shared-types` for the
  Mark-of-the-Web helper.
- Downloads carry Mark-of-the-Web (ZoneId=3) with the origin only, written
  before publication.
- FFmpeg and FFprobe inputs are limited to the `file` protocol and plain
  media demuxers.
- `chrono` replaced by `jiff` 0.2 for the schedule's local clock (S15-07),
  approved by the user on 2026-12-27 ("Thay bằng jiff"). This amends
  ADR-023, which had approved `chrono`.
- Review on 2026-12-27: crash recovery also writes Mark-of-the-Web before
  publishing a recovered file; no stack or architecture change.

## ADR-025 - Phase 16 performance defaults

Status: accepted under the Phase 16 request of 2026-12-27 (no stack or
architecture change). Evidence in [Benchmarks](BENCHMARKS.md).

- Adaptive admission keeps its start of two requests and now grows by
  doubling until its first reduction (slow start), then by one. Rejected:
  starting at four, which drew a 429 from a three-request origin on every
  download.
- The post-transfer SHA-256 reads on one thread while hashing on another,
  within the job's existing buffer budget.
- Default disk block 1 MiB (was 256 KiB). The default payload budget is
  96 MiB (was 64) in both the engine and the desktop, so eight jobs of
  eight connections, or one job of 64, fit. Peak memory per job rises by
  3-8 MiB (review of 2026-12-27).
  Existing saved settings are kept.
- Bytes received before a broken response body are written before the
  error is reported, so retries resume exactly after them.
- Release profile unchanged: fat LTO with one codegen unit showed no
  measurable benefit and a much longer build.
- Default worker count stays 8 (IDM's default observed on the test machine
  is also 8).
- Benchmarks may drive IDM through its documented command line
  (`IDMan.exe /d /p /f /n`) without changing its settings, approved by the
  user on 2026-12-27. This supersedes the manual-only rule in
  [the IDM guide](IDM-BENCHMARK-GUIDE.md).

## ADR-026 - Phase 17 packaging and updates

Status: accepted under the Phase 17 request and the user's answers of
2026-12-27.

- NSIS per user (updates automatically) plus MSI per machine.
- `tauri-plugin-updater` (Tauri ecosystem, no stack change); endpoint
  `https://github.com/duckiend3v/DownloadKineticManager/releases/latest/download/latest.json`;
  minisign public key in config, private key only in GitHub secrets.
- Extension ID pinned with the manifest `key`; private key outside the repo.
- Direct dependencies `windows-registry` (already in the graph through
  auto-launch) and `tempfile` (moved from dev) for HKCU registration.
- Credential Manager access is serialized in-process (fixes P16-L8).
- Releases are created as drafts; a maintainer publishes.
- An update installs only after every transfer has stopped; on timeout it
  is abandoned (review of 2026-12-27).
- `--purge` never deletes a data folder holding a configured download
  folder.
- CI and release builds use the toolchain pinned in `rust-toolchain.toml`
  (1.91.1, the verified one) instead of floating `stable`, whose new
  clippy lints failed `-D warnings` on the first GitHub run.
- CI does not run the Playwright extension smoke test (no browser on the
  runner); it stays a local check.

## Changing a decision

Document the problem, options, trade-offs, test plan and impact on existing
work. Mark proposals as proposed until the user approves a change to the
agreed architecture or stack. Preserve earlier entries and link superseding
decisions. Update [Architecture](ARCHITECTURE.md) and affected plans together.

## ADR-027 - IDM-style browser capture

Status: approved by the user on 2026-12-27 ("Duyệt, bắt đầu code") to make
browser capture match IDM. Supersedes the capture parts of ADR-015 (opt-in
automatic capture, strong ETag and attachment evidence) and ADR-018 (query
strings for media only).

- Automatic capture is on by default. Settings saved by older versions are
  migrated once to capture on; the user can turn it off again.
- A browser download is offered to DKM when the extension saw its response
  as a `GET` with status 200 that is not an HTML page or an encoded body.
  An ETag and `Content-Disposition: attachment` are no longer required; a
  strong ETag, when present, is still pinned. Unknown sizes are allowed.
- URLs may carry a query (signed links). The final URL after the browser's
  redirects is the one handed over.
- The extension sends the cookies the browser holds for that URL, the
  User-Agent and the referrer without its query or fragment. The desktop
  uses them to validate the response before the browser download is
  cancelled, keeps them in memory between prepare and commit (bounded, 10
  minutes) and stores the cookie only in Windows Credential Manager with
  the task. Cookies are never logged or written to SQLite; the request
  binding stores a SHA-256 of them. Cookies are not sent after a
  cross-origin redirect (reqwest and the engine both drop them).
- Holding Alt while clicking leaves that download to the browser, as in
  IDM. Downloads in incognito windows, POST responses, blob and data URLs
  are still left to the browser.
- The browser download is cancelled only after the desktop has fetched the
  response headers with the same cookies and found a file (status 200, not
  HTML, size equal when both are known), so a failed handoff never loses
  the download.

Risks accepted: signed URLs are stored in the task database as before for
manually added links (shown redacted); a desktop restart between prepare
and commit drops the cookies, and the download may then need a fresh link.

## ADR-028 - Automatic release publishing

Status: accepted (2026-12-28, requested by the maintainer).

Pushing a `vX.Y.Z` tag publishes the GitHub release directly, as the
latest release, with notes from `docs/release-notes/vX.Y.Z.md` when
present. This replaces the draft-and-review step of the release workflow.
Tests run in a parallel job and the publish job needs both the tests and
the build, so a failing commit is never published. Rust builds are cached
to shorten the run. Pushing a tag therefore requires the maintainer's
approval, as publishing did before.

## ADR-029 - NSIS installer only

Status: accepted (2026-12-28, requested by the maintainer).

Releases ship the per-user NSIS installer and the portable zip; the WiX
MSI is no longer built. The MSI only served administrators deploying to
all users (Group Policy, Intune), was never install-tested, and slowed
every release. `latest.json` lists `windows-x86_64-nsis` only, so a copy
installed from an earlier MSI does not update itself: uninstall it and
install the NSIS build. `windows/cleanup.wxs` stays in the tree, unused,
in case the MSI returns.

## ADR-030 - Confirm the name and folder of browser downloads

Status: accepted (2026-12-28, requested by the user).

Like IDM, a single download taken over from the browser (capture commit
or **Download with DKM**) does not start at once: DKM comes forward with
a dialog showing the suggested file name (from `Content-Disposition`)
and folder (category folder when sorting is on), with **Start download**,
**Download later** and **Cancel**. Batches from the popup start as
before. The setting `confirmBrowserDownloads` (on by default) turns the
dialog off.

The request, including the browser cookie, waits in desktop memory
(`confirm.rs`, at most 16, 30 minutes); the window receives only the
URL, name, folder and the reservation token. The extension still gets
`accepted` once DKM holds the download, so the browser download is
cancelled as before; a commit replayed while the dialog is open does not
start the task. If DKM exits before the answer, the download is lost and
must be started again from the browser. When 16 offers already wait, a
new one starts without asking so none is lost.

Amended 2026-12-29 (requested by the user): the dialog has its own small
window (`confirm`, always on top, centered); DKM's main window stays
where it is, usually hidden in the tray. The window hides itself when
nothing waits and is reused, so an offer never races a closing window.
If it cannot be created, the offer starts without asking. A DKM started
by the native host runs `--minimized`. Clicking the same link again is a
new browser download and is captured again; only the same browser
download (or a link still in flight) counts as a duplicate.

## ADR-031 - Download gzip-coded files and expand them

Status: accepted (2026-12-28, approved by the user).

Some servers (Overwolf's installer CDN, for one) send a file with
`Content-Encoding: gzip` even when the request asks for `identity`. A
browser expands the body before saving, so the user expects the
installer, not a gzip stream. Before this decision the extension and the
desktop left such downloads to the browser, and a link added to DKM
directly was saved as the coded bytes without any error.

Now `http-transport` reads the coding into `Metadata::coding`:
`identity` (or none) and `gzip`/`x-gzip` are accepted, any other coding
is refused (`unsupported content coding`) instead of being saved as the
wrong bytes. Lengths, ranges, ETags and resume all count the coded bytes,
as HTTP defines them, so a coded file still downloads in parallel and
resumes; every range must carry the probe's coding. Once the coded body
is complete and its digest verified, the writer expands it
(`transfer/decode.rs`, `flate2`, already a transitive dependency) into a
temporary file on the writer thread. It checks the gzip CRC-32 and length
trailer itself, since `flate2` accepts a truncated trailer, and rejects
trailing bytes. A corrupt stream fails with `Integrity` and leaves no
file. The receipt's SHA-256 and a user-supplied checksum refer to the
decoded file. A journaled job records the decoded digest and size as its
publication intent, then copies the decoded bytes into its own partial
file, so the partial file stays the same one. A crash during that copy
fails recovery's digest check; it does not publish a half-written file.

Costs: the file is written twice and, for journaled jobs, three times
(coded, decoded, copied back). The progress shows coded bytes.
Expanding needs free space for both copies at once.

## ADR-032 - A "Download complete" window, as IDM shows

Status: accepted (2026-12-29, requested by the user).

When any download finishes (a file or a media job), DKM shows a small
window of its own (`complete`, always on top, like the ADR-030 dialog)
with the file name, size and folder, and **Open file**, **Open folder**
and **Close**. The main window stays where it is. Several finished
downloads queue (at most 16, newest first); Close shows the next, and
the window hides when none is left. Nothing is opened unless the user
presses a button; executables still ask first. The setting
`showCompleteDialog` (on by default) turns it off. Media jobs, which
settle outside the engine path, are detected by comparing job states
and also send the completion notification they used to miss.

Amendment (2026-12-30): after **Start** in the Download file dialog, DKM
opens that download's own window (the existing details window: speed,
progress, Pause, Cancel), as IDM shows its progress dialog; the main
window stays in the tray. When the download completes, that window gives
way to "Download complete". The setting `showProgressWindow` (on by
default) turns it off.

## ADR-033 - Last-Modified as a range validator when no ETag is sent

Status: accepted (2026-12-31, requested by the user after a 5.3 GB file
from a server without ETag downloaded over one connection).

Ranges used to require a strong ETag, so every server that sends only
Last-Modified was downloaded serially. RFC 9110 section 8.8.2.2 lets a
client treat Last-Modified as strong when it is at least 60 seconds older
than the response's Date. When the probe has no ETag but such a date, the
pin uses it: each part sends `If-Unmodified-Since` and `If-Range` with the
date and must return the same Last-Modified, or the transfer stops with
RepresentationChanged and nothing is published. A missing or unparsable
Date, or a file changed within the last minute, keeps the single
connection. A weak or malformed ETag still disables ranges.

## ADR-034 - Split large files from servers without validators (opt-out)

Status: accepted (2026-12-31, approved by the user).

Servers that send neither a strong ETag nor a strong Last-Modified (see
ADR-033) were downloaded over one connection. DKM now splits such files
when the setting `splitWithoutValidators` is on (the default) and the
file is at least 8 MiB. The pin then holds only the length: parts are
sent without If-Match or If-Range, and each 206 must report exactly the
probed total in Content-Range, carry the probe's ETag (even a weak one)
and Last-Modified unchanged, and the requested interval; anything else
stops the download with nothing published.

Trade-off, stated in the setting's hint: a file replaced on the server by
another of the same size between parts cannot be detected, so the result
may mix two versions. The SHA-256 of the whole output is still reported,
and an expected hash still rejects such a file. Turning the setting off
restores the single connection for these servers. A resumed job reuses
its parts only when the length and the probe's ETag and Last-Modified
are unchanged.
