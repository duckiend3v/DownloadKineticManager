# Download Kinetic Manager known issues

User-facing summary: [Known limitations](LIMITATIONS.md).

## Phase 19 IDM-style capture (2026-12-27)

- Added (ADR-030, user request): save dialog for browser downloads.
  Evidence: `confirm.rs` unit tests; native E2E on Chrome 160, Edge 159
  and Brave 159 drives DKM's window over CDP, checks no file is written
  before the answer, the suggested names and a rename.
- P19-L7: an offer waiting in the dialog is lost if DKM exits before the
  answer (it lives in memory with the cookie); start it again from the
  browser.
- Fixed: `tests/desktop.smoke.mts` left the isolated native host
  registered, which made the next native E2E fail with a foreign
  registration; it now unregisters.

- Fixed (P19-R4, user report): settings changed without pressing Save
  were lost. Settings now autosave (`tests/autosave.test.mts`; desktop
  smoke toggles "Sort new downloads into category folders", leaves the
  page at once and finds it in settings.json; 3 of 3 runs passed).
- Fixed (P19-L6): light background at startup. The theme painted last is
  restored before React renders and `system` uses the window's Windows
  theme instead of WebView2's early colour scheme; the startup check
  passed in 11 of 11 desktop smoke runs.
- Fixed (P19-R5, found by the desktop smoke): two settings saves close
  together could write back stale values (progressHz reverted in 1 of 5
  runs). Writes are now queued and apply only their changed keys to the
  latest settings; 6 of 6 runs passed.
- P19-L8: drag and drop uses HTML5 events (`dragDropEnabled: false` on the
  main window). The smoke checks a dropped link by a synthetic drop; a real
  drag from a browser or Explorer was not automated.
- Fixed: `tests/release.test.mts` failed typecheck after the MSI removal
  (CI Workspace failed on v0.3.2); the type now allows `wix`.

- Fixed in 0.3.1 (P19-R2, reported by the user on Brave and Google Drive):
  captured files took the URL's last segment as their name; they now use
  `Content-Disposition` (desktop test and E2E `Drive Report.bin` on three
  browsers).
- Fixed in 0.3.1 (P19-R3, same report): the Save As dialog appeared
  before capture decided. `onDeterminingFilename` now waits for the
  decision (at most 9 s). Not testable under Playwright, which disables
  the prompt; reviewed against Chromium's order (extensions name the file
  before the prompt) and left for the user to confirm.
- P19-L5: `pnpm extension:smoke` expects no DKM on the machine; with an
  installed, running DKM it finds the desktop connected and fails.

- Fixed (P19-R1, found by the new E2E check): request bodies stayed in the
  native mailbox WAL after they were answered; with cookies in requests
  they would have remained on disk. The mailbox now truncates its WAL
  (`answered_bodies_leave_no_copy_in_the_database_or_wal`, and the E2E
  scans every profile file for the cookie).
- P19-L1: real Google Drive, OneDrive and other signed-in sites were not
  tested automatically (they need the user's account); a local Drive-like
  site (redirect, signed query, cookie-only file, no ETag) passed on
  Chrome, Edge and Brave.
- P19-L2: the HTTPS-to-HTTP redirect refusal in validation is reviewed,
  not tested (no local TLS origin in that test).
- P19-L3: cookies held between prepare and commit are lost if the desktop
  restarts in between; the task then runs without them.
- P19-L4: `tests/native.smoke.mjs` needs `DKM_TEST_BIN` pointing to a
  build with another identifier when an installed DKM is running (single
  instance is per identifier).
- S15-14 is resolved for testing: the E2E registers only the isolated host
  name and removes it afterwards; it was rerun on all three browsers.

## Phase 18 (2026-12-27)

- Fixed (P18-R1): `persistence` tests failed in 3 of 5 workspace runs
  because the download could finish before the helper paused it (1 MiB
  blocks and an unpaced origin). The test origin paces `durable`
  responses; 0/40 failures, 5 clean workspace runs. Engine unchanged.
- S18-01: `cargo audit` reports RUSTSEC-2026-0724 (`zbus` 5.19.0, medium),
  used only by Linux builds of Tauri plugins; not in the Windows build.
  Revisit when the plugins move to zbus 6.9.
- P18-L1: the roadmap's P08 reliability evaluation has not started; the
  release is labelled beta (0.2.0) for this and P17-L1/L2.

## Phase 17 review (2026-12-27)

- Fixed (P17-R1): when transfers did not stop within the shutdown timeout,
  the update installed anyway and could lose unsaved progress. The update
  now aborts and resumes what it paused.
- Fixed (P17-R2): running media jobs were paused for an update but not
  resumed when it failed.
- Fixed (P17-R3): `--purge` deleted the data folder even when a configured
  download or category folder was inside it (the default when Windows has
  no Downloads folder). It now keeps the folder and reports why; tested.
- Fixed (P17-R4): CI ran `extension:smoke`, which needs a Playwright
  Chromium the runner does not have. CI now builds the extension only.
- Fixed (P17-R7): found in the E2E update: `displayLanguageSelector` made
  the passive update installer stop on a language dialog. Removed; the
  0.1.1 to 0.1.2 update then installed without interaction;
  `tests/release.test.mts` guards it.
- P17-R8: the installer relaunches the app through Explorer's environment,
  so a copy started with `DKM_DATA_DIR` comes back on the default profile.
  Production does not set it. Relaunch into a free default profile was not
  observed.
- P17-R5 (exercised by the E2E update, still no automated test): `quiesce_for_update` and `resume_after_update` need a Tauri
  `AppHandle` and have no automated test; covered by review only until the
  interactive update run (P17-L3).
- P17-R6: the autostart entry name is assumed equal to `productName`
  (tauri-plugin-autostart default); a rename must update `install.rs`.

## Phase 17 (2026-12-27)

- P17-L1: no Authenticode certificate; SmartScreen warns (v0.1.0 installer
  confirmed `NotSigned`).
- P17-L6: the first GitHub runs failed on CRLF checkout and on the missing
  `dkm-native` external binary; fixed by `.gitattributes` and a sidecar
  build step before cargo. GitHub Actions still warns that
  `actions/checkout@v4`, `actions/setup-node@v4` and `pnpm/action-setup@v4`
  target the deprecated Node.js 20.
- P17-L2: no clean VM; installers tested on the development machine only.
- P17-L3: closed; interactive update verified end to end (Phase 17 criterion 9).
- P17-L4: MSI uninstall cleans HKCU only for the uninstalling user.
- P17-L5: portable data lives in `%LOCALAPPDATA%\DKM`; no self-update.
- Fixed: P16-L8. Concurrent Credential Manager calls lost writes (5/30
  runs); serialized, 0/30.

## Phase 16 review (2026-12-27)

- Fixed (P16-R1): 1 MiB blocks with the engine's 64 MiB default budget let
  a job reserve only 61 of the 64 allowed workers. The engine default is
  now 96 MiB (`default_budget_admits_the_maximum_worker_count`, which
  reports 61 against 64 with the old value).
- Fixed (P16-R2): the digest buffer split kept the first half's full
  capacity, using 1.5 MiB instead of 1 MiB. `halves` releases it; tested.
- Fixed (P16-R3): no test covered a read failure on the digest reader
  thread; one now checks it is reported as a disk error.
- P16-R4 (accepted): peak working set rose with 1 MiB blocks: single
  8.5 to 11.5 MiB, static 8 17.2 to 25.5, adaptive 12.2 to 18.4 (1 GB,
  `phase-16/final-ab.jsonl`), for +3 % to +50 % median throughput.
- P16-R5: when IDM times out, `idm-compare.ps1` cannot stop that IDM
  download, which may still run during the next trial. The four timeouts
  were consecutive and are excluded from medians.

## Phase 16 performance (2026-12-27)

- P16-L1: every IDM comparison is loopback HTTP/1.1 on one machine with a
  DRAM-less NVMe SSD (HFS512GEJ9X125N). WAN, TLS, real CDNs and HDDs were
  not measured; no claim beyond these profiles.
- P16-L2: multi-connection writes are still 2-5x slower than a single
  stream on this SSD (1 GB static `write_ms` about 1.0-1.9 s against
  0.3 s). The cause is not established: repeated runs of the same write
  pattern varied 0.4-2.1 s. A sparse-file experiment looked promising but
  inconclusive and needs an unsafe-free way to set the flag.
- P16-L3: the full-file SHA-256 after a multi-connection download still
  costs about 0.48 s/GB (hash-bound with SHA-NI).
- P16-L4: adaptive admission reaches 25.6 MB/s on 4 MB/s-per-connection
  origins against 30.4 MB/s for a fixed 8, because it ramps up; starting
  higher costs a 429 on limited origins.
- P16-L5: 4 of 28 IDM runs in the final comparison timed out at 180 s
  (IDM showed no progress; the cause, possibly a dialog, was not visible to
  the harness). They count as failures and are excluded from medians.
- P16-L6: the per-burst disconnect profile cannot be repeated in serve
  mode (the server cuts only its first connections), so retry savings are
  shown by `interrupted_segment_requests_only_uncommitted_suffix` only.
- P16-L7: each progress event carries the full 120-point speed history
  (5.7 KB per download against 0.93 KB for the newest point). Measured
  serialization is 5.2 us per download, so it was left as is.
- P16-L8 (pre-existing, seen during Phase 16): the Windows Credential
  Manager tests failed once in seven runs (a deleted secret was still
  readable right after deletion). Not reproduced in isolation.

## Phase 15 review (2026-12-27)

- Fixed (P15-R1): a crash after the finalize intent but before the writer
  marked the file let recovery publish it without Mark-of-the-Web. The
  recovery path now marks the partial before moving it
  (`kill_and_recover`, which fails without the fix).
- Fixed (P15-R2): the clock test compared `jiff` with itself and could fail
  at a minute boundary. `local_time_matches_windows` now compares with the
  time Windows reports.
- Fixed (P15-R3): the stress test did not prove downloads were segmented;
  it now requires more than one worker.
- Fixed (P15-R4): the "Wait before retrying" setting still described a fixed
  delay; its English and Vietnamese labels now say it doubles up to 1 h.
- P15-R5: if Windows reports a time zone `jiff` cannot map, `jiff` uses UTC
  and the schedule runs at UTC times. Verified correct on the test machine
  only.
- P15-R6: the Mark-of-the-Web stream is not flushed to disk; a power loss
  right after publication can leave a completed file without it.

## Phase 15 security audit (open)

See [the audit report](SECURITY-AUDIT-PHASE-15.md) for details.

- Fixed (S15-07): `chrono` (unmaintained, RUSTSEC-2026-0543) was replaced
  by `jiff` for the schedule clock. `cargo audit` still lists it from
  non-Windows Tauri crates; it is not in the Windows build.
- S15-11 (Low, accepted): desktop IPC commands trust the bundled webview.
  Import and export paths come from system dialogs but the backend cannot
  prove it. Exploitation needs script injection into the UI, which the CSP
  and the absence of HTML injection sinks prevent.
- S15-12 (Low): custom headers other than `Authorization` and `Cookie`
  follow cross-origin redirects and are stored in plain `options.sqlite`
  (same as P14-R14).
- S15-13: Mark-of-the-Web cannot be written on volumes without alternate
  data streams (FAT32, exFAT, some network shares). The download completes
  and a warning is logged.
- S15-14: the native messaging end-to-end smoke test was not rerun: it
  replaces the host registration of the DKM the user has installed. The
  offline extension smoke test passed on Chrome 160.
- S15-15 (partly fixed in Phase 17: CI runs `cargo deny check`): CI does
  not run `cargo audit` yet; it is run locally as described in
  [SECURITY.md](SECURITY.md) (see S18-01 for its current finding).

## Phase 14 limits

- P14-L1: Proxies are configured manually or taken from the system; PAC and
  WPAD scripts are not evaluated.
- P14-L2: Media (HLS/DASH/page track) jobs do not use the proxy, speed
  limit or schedule; they keep their Phase 13 network path.
- P14-L3: The schedule pauses running HTTP downloads when its window
  closes and resumes those it paused when it opens; downloads paused by
  the user stay paused. It is checked every 20 s.
- P14-L4: Automatic retries cover transient failures (timeouts, network
  errors, HTTP 408/425/429/5xx). Their counter lives in memory and resets
  when the app restarts.
- P14-L5: History export always hides query values. Full signed URLs are
  never exported.
- P14-L6: "Shut down when done" uses Windows `shutdown /s /t 60`; Windows
  shows its own notice and `shutdown /a` (or Cancel in DKM) aborts it.
- P14-L7: Clipboard offers only cover links whose file extension is in a
  category; text already on the clipboard when watching starts is ignored.
- P14-L8: The light theme maps the existing palette; chart grid lines and
  accent colors are shared by both themes.
- P14-L9: The P1 A/B shows static and adaptive 1 GB medians 6–7 % below
  the baseline within overlapping ranges (see Benchmarks). A longer
  isolated run (RAM disk or fixed CPU clocks) is needed to resolve a cost
  below run-to-run noise.
- P14-L10: In an unpackaged build, Windows lists DKM's toasts under
  "Windows PowerShell", the notification plugin's fallback sender. An
  installed build registers its own AppUserModelID.
- Fixed (P14-L11): starting DKM again while it sat in the tray exited
  silently. The second launch now shows the running app's window.
- Fixed during manual checks: arming "shut down when done" while idle used
  to start the 60 s Windows shutdown at once. Arming now requires pending
  work and only completion of that work triggers it.

### Phase 14 review (2026-12-27)

Fixed, with tests where the logic is testable without a running app:

- Fixed (P14-R1): an armed shutdown started while a failed download waited
  for its automatic retry. Pending retries now count as pending work
  (`pending_work_covers_retries_and_schedule_holds`).
- Fixed (P14-R2): an armed shutdown started when the schedule window closed
  and paused the running downloads. Downloads held by the schedule now
  count as pending work until they finish or are removed (same test).
- Fixed (P14-R3): importing a list "without starting" queued the rows, so
  the first ones started before they were paused, and it also paused the
  user's other queued downloads. Rows are now added paused directly; other
  downloads are untouched.
- Fixed (P14-R4): the "Replace" duplicate policy deleted the existing file
  before the folder and worker settings were validated, so a rejected
  request could still delete a file. Replacing is now the last check
  before the destination is reserved.
- Fixed (P14-R5): secrets longer than 1024 characters (large `Cookie`
  headers, valid up to 8 KiB) could not be saved and the download was
  refused. They are now split over numbered Credential Manager entries,
  and a shorter value removes the old tail (real Credential Manager test).
- Fixed (P14-R6): when saving a download's options failed after its
  secrets were written, the secrets stayed in Credential Manager. They are
  now removed on failure.
- Fixed (P14-R7): a custom header with an empty value was read back as
  "stored securely" and every run of that download failed. Empty values
  are refused when the download is added (unit test).
- Fixed (P14-R8): a read error while verifying an MD5/SHA-1/SHA-512
  checksum was reported as a checksum mismatch. It is now reported as a
  verification error.
- Fixed (P14-R9): settings and history exports were renamed into place
  without flushing, and a failed write left the `.dkm-tmp` file behind.
  The file is now synced before the rename and removed on failure.
- Fixed (P14-R10): the clipboard watcher read the clipboard on a Tokio
  worker; the read can block while another program holds the clipboard.
  It now runs on a blocking thread.
- Fixed (P14-R11): the "Windows will shut down" countdown banner appeared
  even if `shutdown.exe` failed. It is shown only after Windows accepted
  the command.

Still open:

- P14-R12: Verifying an MD5/SHA-1/SHA-512 checksum is not cancelled when
  DKM quits, and the download keeps its slot while the file is hashed.
- P14-R13: Per-download options are read, changed and written without a
  lock. Changing a download's speed limit while its checksum is being
  verified can lose one of the two updates (a narrow window).
- P14-R14: Only `Authorization` and `Cookie` are treated as sensitive.
  Other custom headers (for example `X-Api-Key`) follow cross-origin
  redirects and are stored in `options.sqlite`, not Credential Manager.
- P14-R15: A secret split over several Credential Manager entries is not
  written atomically; a crash during the write can leave a value that
  differs from the one the user entered until it is saved again.
- P14-R16: The fixes to retry timers, schedule holds and paused import run
  inside the desktop manager, which needs a Tauri app to construct. Their
  decision logic is unit-tested; the end-to-end paths were not repeated
  on the release app after the review.

## Phase 13 review

| ID | Severity | Finding and impact | Fix and regression evidence |
| --- | --- | --- | --- |
| P13-R1 | Medium | `MediaJobs` woke the desktop with `notify_waiters`. A state change during an emit was lost, so the list could show a stale state. | `notify_one` keeps a permit. Test `media::tests::a_change_while_nobody_listens_is_not_lost`. |
| P13-R2 | Medium | A retried `addMedia` while the first was still planning could create a second job. The UNIQUE failure left an orphan `.dkm-media/<id>` folder. Failed plan writes also left folders. | In-flight key guard released on drop; the work folder is removed on every failure after creation. Test `a_request_being_planned_cannot_be_added_twice`. |
| P13-R3 | Low | "Clear completed" and "Resume all" ignored media jobs. | Routed to `MediaJobs::clear_completed` and `resume_all`. Not covered by an automated test: `DownloadManager` needs a Tauri `AppHandle`. |
| P13-R4 | Low | FFmpeg lookup on PATH ran file-system checks on a Tokio worker (rule 10). | `locate` runs on `spawn_blocking`. |
| P13-R5 | Medium | The content script debounced DOM mutations. A page that mutates constantly, such as a player UI, never got checked, so no button appeared. | Changed to an 800 ms throttle. Manual check only. |
| P13-R6 | Medium | Media inspection and add went through the same queue that records candidates. During a 30 s add, new media responses were dropped. | Native calls no longer use that queue. |
| P13-R7 | Low | The inspected options were stored in one global slot, so inspecting in tab B made tab A's selection fail. Entries were never cleared. | Stored per tab, removed when the tab closes or navigates, and cleared when detection is turned off. |
| P13-R8 | Low | `label()` indexed `chosen[0]`. | Uses `first()`. |
| P13-R9 | High | Found in the live Brave test: the worker's `native()` did not close its port after a reply, so every media call left a `dkm-native.exe` running. Six had built up after one session. | `controller.abort()` in `finally` disconnects the port. After the Brave re-test, no host process remained. |
| P13-R10 | Low | The shared `D:\Downloads\.dkm-media` folder was left empty after jobs finished. | `settle` removes it when empty. The Brave re-test shows the folder is gone. |

## Phase 13 media limits

- Since ADR-021, `extension:smoke` checks that the button appears by default
  only where media was detected. Choosing a quality and running the desktop job
  was verified by hand on Brave. The popup switch has no automated test.
- Upgrading from a build with optional host access disables the extension
  until the user accepts the new site-access warning.
- DASH `$Number$` templates follow the declared segment duration. The last
  audio segment may extend a few milliseconds past the declared end, as the
  specification allows.
- Unsupported: multi-period MPDs, SegmentBase index parsing, live streams,
  encrypted streams, subtitles and re-encoding. If stream copy fails for
  every container, the job fails and keeps its segments.
- `addMedia` plans the selected streams before it replies. A very large
  playlist on a slow server can exceed the 6.5 s reply deadline. The client
  then sees `timeout`, and the job may still have been created.
- A media URL's signed query can expire. A resume after expiry fails with
  `status`, and the user must start again from the page.
- Merging uses about three times the media size on disk at its peak:
  segments, one concatenated file per track, and the output. Deleting
  segments early would lose resume after a failed merge.
- Several rules are covered only by review and the manual Brave run, with no
  automated test: the content script, the worker's per-tab storage, and the routing of
  `DownloadManager` commands for media. These need a Tauri `AppHandle` or a
  real permission prompt.
- P13-R11 (fixed): the panel listed variant playlists next to their master,
  and long labels overflowed sideways. The worker now reads the first 256 KiB
  of each HLS playlist, without cookies and with a 5 s timeout, and hides the
  playlists a master references. A master is labelled with its number of
  qualities, and labels wrap. Covered by `tests/media.test.mts`.
- P13-R12 (not reproduced): twice, the first click on the button did not open
  the panel. A later run logged pointerdown, mousedown, mouseup and click, all
  trusted, reaching the button, and the panel opened on the first click. The
  likely cause is the automation: in one run the window was resized, the
  coordinate frame changed from 1561x784 to 1512x809, and the click landed
  beside the moved button. No code change was made.
- P13-R13 (fixed): after the extension was reloaded, the content scripts left
  in open tabs kept calling `chrome.runtime.sendMessage`. The browser logged
  "Extension context invalidated" as an uncaught error. The script now detects
  this, removes its button and stops observing the page.
- P13-R14 (fixed): on Facebook the panel listed "Media file" entries. These
  were partial video-only or audio-only DASH chunks that the player fetched by
  script, not whole files. A direct file now counts only when a media element
  loads it itself (webRequest type `media`). Facebook, whose DASH manifest is
  embedded in the page rather than fetched, therefore shows no button.
  Supporting it would mean reading page data, which is a separate feature.
- P13-R16 (fixed): orphaned content scripts still threw "Extension context
  invalidated" because reading `chrome.runtime.id` throws once the context is
  gone, and that check was outside the try block. All runtime access is now
  inside it, and panel promises stop the script on failure.
- Facebook and TikTok (ADR-022, implemented 2026-12-26): page tracks are
  detected from script-fetched files and downloaded with site cookies.
  Limits:
  - Only files the player has already fetched are known: a video appears
    after it starts playing.
  - A feed can hold several videos. Choices whose length matches the
    playing video come first, are marked with ▶, and every choice shows its
    length.
- P13-R17 (fixed): on Facebook reels the button could attach to the next,
  preloaded reel: it is a same-size video element off screen, and the
  button picked the largest element regardless of visibility. The wrong
  length then put another video first. Now only the visible area counts and
  a playing element is preferred. Verified live: a 43 s reel listed
  "▶ 720p · 0:43" first and downloaded as 43.0 s av1 720p + aac.
  - Cookies live in memory only. A cookie-dependent job resumed after a
    desktop restart fails and must be added again.
  - File names follow the post: the Media Session title, else the caption
    near the playing video (a line cut with "see more" or carrying hashtags
    is preferred, otherwise the longest line), else og:title or the page
    title without the site name. A page with no caption may still get a
    generic name.
  - Identification has a time budget of the 6.5 s reply deadline minus
    0.9 s. Files not identified in time are left out; results are cached in
    memory for 10 minutes so that adding the download does not read them
    again.
- P13-R15 (fixed): "Remove https://www.youtube.com/*" in the popup did
  nothing. The browser refuses to remove a site grant that install-time access
  already covers. Such grants are no longer listed.
- Re-verified on Brave with hls.js demo and the Mux stream: only the master
  is listed, so the panel goes straight to its six quality options.
- YouTube and other sites with proprietary, signed or DRM delivery get no
  button, by design (no circumvention of access controls).
- The desktop counts media progress in segments. The live count is kept in
  memory and `media.sqlite` stores it only on state changes. The byte total is unknown
  until all segments are downloaded.

## Phase 12 integration boundaries

- [Windows integration](NATIVE-MESSAGING.md) covers direct anonymous downloads.
  Browser cancellation and task admission cannot share a transaction.
  Chromium cannot distinguish every simultaneous user cancellation. A deleted
  ticket or missing browser record can require manual reconciliation. The
  1024 outstanding reservation limit can be reached after abandoned offers.
- No automatic cleanup of orphaned reservations or request fingerprints.
  Same-user processes share the IPC trust boundary. Other Windows accounts
  were not exercised. Playwright can wait for a cold-launched desktop during
  profile shutdown. The smoke test closes the isolated desktop first.
- No Firefox, login replay, query URLs, redirects or segmented media support.
  The tested executables are unsigned development builds.
- Fixed 2026-12-25: a desktop cold-launched by the host inherited the
  browser's stdio pipes and held them open. See ADR-016.
- The downloads and webRequest APIs expose different identifiers. URL,
  timing and size correlation is conservative but cannot establish identity
  by itself. Overlapping requests, late metadata, missing permissions,
  unsupported methods and short downloads can stay with the browser.
- Review batches are bounded to 100 eligible links.
  Closing the UI stops unsent items. The automation used a test-only local
  grant for page scans. Browser-owned permission prompts, context menu
  clicks and Firefox support are outside automated coverage.

## Phase 10 review

The Phase 10 senior engineering review identified and closed ten defects
(`VDM-21` through `VDM-30`) on Windows x64. See
[review checks](phase-10-review-checks.txt) for exact test runs and hashes.

| ID     | Severity | Finding and impact                                                                                                                                                                                                                                                                             | Fix and regression evidence                                                                                                                                                                                                                                                                                                                                                                      |
| ------ | -------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| VDM-21 | High     | `DownloadManager::pump_queue` constructed a brand-new `Engine` per job, giving each concurrent download an isolated disk `Budget` and `active` semaphore instead of sharing one engine-wide memory budget.                                                                                     | Derived `Clone` on `Budget` and `Engine`; stored one shared `Arc<RwLock<Engine>>` in `DownloadManager` and cloned per job. See `engine_clone_shares_disk_budget_and_active_semaphore`.                                                                                                                                                                                                           |
| VDM-22 | High     | `init`, `add_download`, and `reveal_in_folder` performed synchronous filesystem calls (`create_dir_all`, `exists`, `canonicalize`, `explorer.exe` spawn) directly on Tokio async runtime workers.                                                                                              | Moved all blocking filesystem and process spawn calls onto `tokio::task::spawn_blocking`.                                                                                                                                                                                                                                                                                                        |
| VDM-23 | High     | Concurrent `add_download` calls could pick the same filename before `store.insert` completed, racing to a destination collision error.                                                                                                                                                         | Tracked `reserved_destinations` inside `Inner` (case-insensitive on Windows), checked both disk and reservations, and rolled back on failure. See `unique_destination_avoiding_existing_and_reserved_paths`.                                                                                                                                                                                     |
| VDM-24 | High     | `quit_app` and tray `quit` called `app.exit(0)` immediately without pausing active downloads or flushing durable checkpoints; `progress_loop` held `inner` lock while awaiting `settings.read()` and slept without waking on `Notify`.                                                         | Added `shutdown_gracefully()` (pause + bounded 3 s wait via `Notify`), acquired `settings` before `inner`, and wrapped `sleep` in `tokio::select!` with `notify.notified()`.                                                                                                                                                                                                                     |
| VDM-25 | Medium   | Cancelling an active download with `delete_partial = true` did not clear `written` and `segments` in the UI snapshot on settlement, leaving stale progress displayed.                                                                                                                          | Recorded `delete_on_cancel` on `ActiveRun` and cleared `written`, `segments`, and destination reservation on `DownloadError::Cancelled`.                                                                                                                                                                                                                                                         |
| VDM-26 | Medium   | `write_stream` divided by `elapsed.as_secs_f64().max(f64::EPSILON)` on zero elapsed time, and unknown-length transfers completing in `< 100 ms` could skip their final `segments_tx` update.                                                                                                   | Guarded instantaneous rate with `written > baseline && !elapsed.is_zero()` and emitted one final segment snapshot after the write loop. See `progress_zero_elapsed_and_unknown_length_segments`.                                                                                                                                                                                                 |
| VDM-27 | Medium   | `save_settings` did not `sync_all()` before atomic rename; `add_download` skipped validating `max_retries <= 20`; `progress_loop` cloned all `DownloadSnapshot` entries every tick solely to update the tray tooltip.                                                                          | Added `file.sync_all()` before rename, `validate_max_retries()`, and scalar `update_tray_tooltip(lang, active, bps)`. See `validates_max_retries_bounds` and `legacy_settings_default_language_and_roundtrip`.                                                                                                                                                                                   |
| VDM-28 | Medium   | `getAggregateHistory` and `onNotification` lacked strict runtime validation; standalone details windows lacked dark `background_color` and live `settings:changed` sync; `settings.language` did not exist.                                                                                    | Added `parseSpeedPoints`, `parseDownloadNotification`, `ipcParsers.ts`, `settings:changed` listener in both windows, `Color(11, 15, 25, 255)`, and bilingual `en`/`vi` sync. See `tests/desktop-ui.test.mts`.                                                                                                                                                                                    |
| VDM-29 | Low      | `ToastHost` reset all toast timers on every list change and could select `id = 0`; `DownloadTable` could stay scrolled past filtered list bounds; `ThroughputChart` showed last active speed as `Now` when idle; `ContextMenu` lacked min-edge clamping; dead `ui/button.tsx` remained unused. | Switched to per-key timer `Map`, guarded `item.id > 0`, clamped `scrollTop`, added `liveBps` to `ThroughputChart`, clamped context menu to `>= 8px`, and deleted `ui/button.tsx`.                                                                                                                                                                                                                |
| VDM-30 | Low      | Tests covered happy-path formatting/filtering only without validating `ipc` parsers, `i18n` key parity, `settings.json` persistence, destination reservation, or tray localization.                                                                                                            | Added Rust unit tests (`engine_clone_shares_disk_budget_and_active_semaphore`, `progress_zero_elapsed_and_unknown_length_segments`, `validates_max_retries_bounds`, `unique_destination_avoids_existing_and_reserved_paths`, `legacy_settings_default_language_and_roundtrip`, `formats_bilingual_tray_tooltips`), Node tests (`i18n`, `ipcParsers`), and WebView2 E2E EN/VI persistence checks. |

## Phase 10 desktop UI limits

- The desktop binary is a local unsigned debug build (`target/debug/dkm.exe`);
  installer packaging, code signing, and auto-update flows are deferred.
- `Cargo.toml` retains internal crate name `velocitydm` (with
  `[[bin]] name = "dkm"` and `default-run = "dkm"`) and fallback env/SQLite
  compatibility to avoid mutating the offline `Cargo.lock` or stranding
  earlier data directories.
- `reveal_in_folder` targets Windows (`explorer.exe /select,`). Non-Windows
  desktop hosts are untested.
- System tray integration uses `app.default_window_icon()` under Tauri's
  `tray-icon` feature without `image-ico`/`image-png`, keeping `Cargo.lock`
  unchanged offline.
- Completion and error notifications render as in-app toasts and tray status
  updates because `tauri-plugin-notification` is not in the offline lockfile.
  Already-emitted toast banners retain the locale active when they fired.
- Browser extension Native Messaging, FFmpeg media processing, and Phase 08
  evaluation remain outside Phase 10.

## Phase 09 review

The Phase 09 engineering review identified and closed seven defects
(`VDM-14` through `VDM-20`) on Windows x64. See
[review checks](phase-09-review-checks.txt) for exact test runs and file
hashes.

| ID     | Severity | Finding and impact                                                                                                                                                                                                                                                                             | Fix and regression evidence                                                                                                                                                                                                                 |
| ------ | -------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| VDM-14 | High     | `write_stream` initialized `file_pos = 0` instead of `None`. Resuming a durable multi-range job after prefix hashing could leave the OS handle past offset `0`, causing Span 0 to skip `seek` and write at the wrong offset.                                                                   | Track `file_pos: Option<u64>`, reset to `Some(0)` only after `rewind()`, and guard durable serial starts. See `resume_with_span0_at_zero_and_nonzero_other_span_seeks_correctly`.                                                           |
| VDM-15 | Medium   | The 1 MiB verify buffer resized one vector without releasing idle producer spares, briefly exceeding `reserved_bytes` on tight budgets.                                                                                                                                                        | Added `Buffers::take_verify_buffer()` to clear spares and clamp to `min(block_bytes * 4, 1 MiB, reserved_bytes)`. See `verify_buffer_respects_reserved_budget_and_drops_spares`.                                                            |
| VDM-16 | Medium   | `--benchmark-ca` accepted plain `http://127.0.0.1`, unbounded PEM files, and allowed redirects while trusting the custom CA.                                                                                                                                                                   | Require `https://127.0.0.1`, cap PEM at 64 KiB, and force `max_redirects = 0`. See `benchmark_ca_enforces_loopback_https_size_and_no_redirects`.                                                                                            |
| VDM-17 | Medium   | `bench-server.mjs` allowed arbitrary `filename` in `Content-Disposition`, unbounded control bodies, non-constant-time token checks, untracked HTTP/2 sessions on `close()`, missing `res.on('error')`, silent disconnect skips on small segments, and cumulative burst stats.                  | Added strict filename regex, 64 KiB body cap (`413`), `timingSafeEqual`, tracked HTTP/2 session teardown, error handlers, adaptive disconnect trigger, validated `--serve` args, and per-burst reset. See `tests/benchmark-suite.test.mts`. |
| VDM-18 | Medium   | `run-benchmark.ps1` and `profile-windows.ps1` did not drain child stderr asynchronously (pipe deadlock risk), lacked profiler timeouts, picked the first physical disk instead of the destination volume's disk, silently allowed `peakRam = 0`, and had 21 `PSScriptAnalyzer` warnings.       | Drained stderr asynchronously, added profiler timeouts, resolved disk via `Get-Partition \| Get-Disk`, enforced `peakRam > 0`, and achieved 0 `PSScriptAnalyzer` warnings.                                                                  |
| VDM-19 | Low      | `summarize-benchmark.mjs` merged `baseline`/`candidate` variants into one group and omitted effective `connections`; `idm-import.mjs` did not validate required CSV headers, extra columns, placeholder IDs/drives, or missing flag values, and assumed 8 connections for `range-unsupported`. | Keyed groups by `experiment`, `variant`, `scenario`, `size_bytes`, `mode`; exported `connections` from `workers_effective`; tightened CSV/CLI validation in `idm-import.mjs`. See `tests/benchmark-suite.test.mts`.                         |
| VDM-20 | Low      | `tls-cert.mjs` always emitted X.509 `UTCTime`, which is invalid for years >= 2050 per RFC 5280.                                                                                                                                                                                                | Emit `UTCTime` for `1950..=2049` and `GeneralizedTime` otherwise.                                                                                                                                                                           |

## Phase 09 benchmark and profiling limits

- Loopback benchmarks exclude real WAN latency, packet loss, DNS, and TLS
  proxy behavior. Windows page caching affects NVMe read/write timing and
  increases variance across repeated 100 MB–10 GB runs.
- Multi-connection downloads (>= 1 GB) show a 6–9x slower NTFS write phase
  than single-connection sequential writes (`28,160 ms` vs `3,113 ms` on
  10 GB) due to interleaved multi-offset writes inside one file handle.
  `--preallocate` did not eliminate this penalty; `--block-kib 1024`
  improved 100 MB/1 GB static throughput by 12.5–23.0% (5/5 pairs each)
  while slightly regressing serial mode.
- WPR/ETW kernel trace capture requires an elevated Administrator shell;
  non-elevated runs record Rust tracing phase timings and Windows `.NET`
  process CPU/memory counters only.
- Short transfers (<= 40 ms) can report `0.00%` process CPU due to Windows
  scheduler tick resolution.
- IDM is installed locally, but automated UI benchmarking is out of scope;
  matched comparison requires manual execution per
  [IDM-BENCHMARK-GUIDE.md](IDM-BENCHMARK-GUIDE.md). No IDM performance
  claim is made without imported verified measurements.
- `disconnects / single` fails (0/3) as designed because a partially
  consumed serial HTTP stream cannot be safely resumed mid-body.

## Phase 07 boundaries

- Schema 2 requires an updated client. Stop older processes before opening
  the database and back it up with SQLite backup tooling. Schema 1 clients
  reject the new version. Unverified legacy partials and files that change
  identity or acquire additional links may remain on disk for manual review.
- File identity checks cover replacements observed at the tested boundaries.
  Publication and deletion still use pathname operations. A process able to
  modify the private directory during the final check and filesystem call
  remains a risk. Keep the directory private. The Unix branch was not tested.
- The local RustSec snapshot dated 2026-12-24 raised maintenance warnings
  for chrono and proc-macro-error and an unsoundness warning for glib.
  None appeared in the Windows x64 all-features dependency tree. Recheck
  the advisories before targeting other platforms.

- Use a private, trusted directory on local storage for the database,
  lock files and downloads. Database paths and ordinary source URLs are
  plaintext. Do not use URLs containing secrets in the path. Query URLs
  require fresh input on restart. Treat the database and its WAL as a unit.
- Opening the store hashes completed files and resumable prefixes. A run
  revalidates prefixes under the reopened handle. Large libraries can
  incur substantial startup reads. A locked or inaccessible file may
  require resolving the OS error before reopening.
- Full restart is required without a strong validator or reliable ranges.
  Without a trusted digest, remote integrity depends on correct HTTP
  validators. Supply the source SHA-256 when available. A changed signed
  query also requires a trusted digest to preserve progress.
- A conflicting file during publication is never overwritten. Move the
  conflicting destination away and reopen to retry a valid Finalizing
  intent. File locks and sync calls can delay a stop. A kill before the
  initial partial path commit can leave an empty unreferenced partial.
- Process termination was exercised on Windows x64 NTFS. No physical
  power cut, real reboot or volume exhaustion was induced. Disk full was
  injected in the writer. The headless CLI and Store perform recovery.
  Desktop download controls are deferred.

## Phase 06 review

The [review log](phase-06-review-checks.txt) identifies the delivered
baseline, reproductions and corrected file set. The following items
are closed in the tested Windows x64 scope.

| ID     | Severity | Reproduction and impact                                                                                                                    | Fix and evidence                                                                                                                                          |
| ------ | -------- | ------------------------------------------------------------------------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------- |
| VDM-09 | High     | Drop a transfer after EOF while a delayed write holds a queued Finish. A completed file appeared after abandonment.                        | The drop guard and writer arbitrate publication. See review_drop_before_commit_stops_writer.                                                              |
| VDM-10 | High     | A progress read lock blocked the initial synchronous watch update on the single Tokio thread. A 150 ms timer missed a one-second deadline. | Only the writer sends progress. See review_initial_progress_does_not_block_tokio.                                                                         |
| VDM-11 | Medium   | An eight-slot reservation for a serial fallback held four unused slots. A second serial transfer timed out.                                | Return excess slots after probing. See review_serial_fallback_returns_surplus_slots and review_dynamic_budget_uses_actual_pool_size.                      |
| VDM-12 | Medium   | The summary accepted warm-up alone and printed nonfinite results. An equally truncated set could pass group-size checks.                   | Record planned rounds, verify exact coverage and metrics before output. See disk-summary.test.mts. The driver also bounds child execution to 120 seconds. |
| VDM-13 | Medium   | When the writer published before the last poll, dropping the future left the task Verifying.                                               | A detached task observes the actual move outcome. See review_drop_after_commit_preserves_status and review_drop_after_collision_preserves_failure.        |

Drop watch borrows before awaiting the writer. Dropping the transfer future
requests shutdown but does not wait for cleanup. Once publication has been
claimed, status remains Verifying only until the move settles. Use the
cancellation token and await the result to receive the receipt or error.

## Phase 06 storage limits

- In the [review comparison](phase-06-review-cli.jsonl) against the original
  P06 executable, single-worker median throughput was 667.21 versus 795.84
  MiB/s. The wide ranges overlap. Recheck on an isolated host before drawing
  performance conclusions.

- The [CLI comparison](BENCHMARKS.md) recorded lower single-worker median
  rates than the reviewed CLI in both batches. P06 won 4 of 10 serial
  pairs and 9 of 10 eight-worker pairs. Repeat serial profiles with longer
  transfers and controlled background activity. Short-run CPU tick
  resolution also limits resource comparisons.

- A free-space check races external writers and quotas. Preallocation is
  optional. A failed reservation aborts the job. Unknown lengths can exhaust
  space during streaming. Tests cover real insufficient capacity at admission
  and injected failure after a successful write. No volume was filled.
- Synchronous writes and sync can delay cancellation until the OS returns.
  Use a trusted directory. Delete sharing is required for the Windows move.
  A privileged or hostile directory writer can rename files externally.
- The budget limits application payload buffers across one engine. Process
  memory includes transport frames, stacks and metadata. Fair, whole-job
  admission can leave a fraction of the budget unused.
- Only local NVMe/NTFS was available. Delayed writes model backpressure.
  HDD, SATA SSD, removable and network storage performance is unknown.

## Phase 00–05 review

The baseline is the Phase 05 archive. The [review log](review-checks.txt)
identifies the corrected revision by source hashes and includes failing
observations before the fixes. All rows below are closed on Windows x64.

| ID     | Severity | Reproduction and impact                                                                                                              | Correction and regression evidence                                                                                                       |
| ------ | -------- | ------------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------- |
| VDM-01 | High     | HEAD supplied an unrelated executable name when GET redirected to a different file.                                                  | Inherit metadata only for matching final URLs. See review_no_cross_resource_filename.                                                    |
| VDM-02 | High     | Duplicate ETags, signed 206 and 416 lengths or a 200 HEAD with Content-Range allowed publication.                                    | Reject these responses before publication. See review_ambiguous_metadata_fails_closed.                                                   |
| VDM-03 | High     | With one Tokio blocking slot, a waiting disk writer prevented a second blocking job from running within 500 ms.                      | Isolate writers under the job limit. See review_writer_leaves_blocking_capacity_for_resolver.                                            |
| VDM-04 | High     | The public transport constructor accepted a monitor with a higher limit than the supplied network configuration.                     | Bind the monitor to its configuration and wake-up domain. See review_monitor_cannot_raise_network_limits.                                |
| VDM-05 | Medium   | A one-slot manager planned six ranges for a file of 6 MiB plus seven bytes. The old request gate still serialized them.              | Use the manager cap before probing and splitting. See review_dynamic_planning_respects_manager_capacity.                                 |
| VDM-06 | Medium   | The environment check accepted Node 20 and tested an edition 2021 crate despite the newer workspace requirements.                    | Check x64 Node LTS 24 or newer, compare Rust and Cargo against the manifest and compile an edition 2024 probe. See scripts/test-env.ps1. |
| VDM-07 | Medium   | After Phase 05, spreading CLI fields into a benchmark row replaced the server payload count with the total including HEAD and probe. | Record payloadRequests separately and assert the two counts reconcile on every trial. See [corrected rows](review-split.jsonl).          |
| VDM-08 | Low      | A successful memory run left an empty GUID directory in work.                                                                        | Delete only the empty directory created by that run. Keep nonempty failure evidence.                                                     |

## Scope and remaining risks

The [paired release benchmarks](BENCHMARKS.md) showed lower single-worker
median throughput in both batches. Paired differences were inconsistent.
Repeat on an isolated host with longer transfers before claiming parity.

The lockfile advisory check reported unmaintained chrono and
proc-macro-error plus an unsoundness warning for glib. None occurs in
the Windows x64 all-features dependency tree checked here. Recheck the
dependency graph before enabling other targets. The scan is a point-in-time
check of known advisories and cannot rule out application-level issues.

No unresolved defect was observed in the Phase 01 checks. The desktop smoke
test targets x64 WebView2 on Windows. The MV3 popup has build and manifest
coverage only. The hosted CI runner and browser installation remain unverified.

### Risks to verify

- Phase 02 cannot distinguish an intentional EOF from a clean premature
  connection close when neither a length, chunk framing nor a trusted hash
  establishes the expected end. Supply a trusted SHA-256 for such sources.
- Unexpected process termination or OS cleanup failure can leave a random
  .part file in transient mode. Durable jobs use Phase 07 recovery.
- Multi-connection mode depends on a truthful strong ETag and validated
  intervals. A server that reuses an ETag for different content can defeat
  validator checks. Provide a trusted SHA-256 for independent verification.
- A full restart after ignored ranges resets progress. A partially consumed
  serial response fails on interruption. Long server pauses can end the
  current task. Retry-After deadlines live only in the shared manager.
  Persistent resume is opt-in. UI download control remains deferred.
- Adaptive admission trades initial throughput for a lower overload risk.
  Short, unconstrained transfers can finish faster at a known fixed cap.
  Rate history is per transfer. Admission is not a TCP socket quota.
  HTTP/3 requires an experimental build of the locked transport.
- Dynamic scheduling estimates future rates from earlier assignments.
  A replacement can use a different connection. Extra requests and discarded
  in-flight data can offset the benefit on metered or high-latency networks.
  A segment with no measured progress cannot be stolen until a rate is
  available. Normal read timeouts and retry limits still apply.

These are design risks. They are not confirmed defects.

| Risk                                        | Verification                                                                         |
| ------------------------------------------- | ------------------------------------------------------------------------------------ |
| Remote representation changes during resume | Change the validator and content between requests and check the final digest.        |
| SQLite and partial files diverge            | Interrupt the process around each durability boundary and restart.                   |
| Disk exhaustion or Windows file locks       | Force write and rename failures and check that existing files survive.               |
| Resource growth under load                  | Saturate queues, slow consumers and measure peak resources and cancellation latency. |
| Untrusted IPC or media arguments            | Reject malformed, oversized or unauthorized requests before side effects.            |

## Issue lifecycle

Assign a stable ID to each reproduced issue. Record affected revision,
environment, severity, impact, reproduction steps, expected and observed
behavior, sanitized evidence and any verified workaround. Link the affected
phase in [Progress](PROGRESS.md). Close an issue only after recording the fix
revision and a passing regression test that exercises the original failure.
