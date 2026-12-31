# Changelog

All notable changes to DKM are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and versions
follow [Semantic Versioning](https://semver.org/). Versions below 1.0 are
beta releases: settings and data formats may still change, with a
migration when they do.

## [Unreleased]

## [0.3.12] - 2026-12-31 (beta)

### Added

- Large files (8 MiB and up) from servers with no ETag or Last-Modified
  are downloaded over several connections too, checking that every part
  reports the same size. Settings: *Split large files from servers
  without validators* (on by default, ADR-034).

### Fixed

- Servers that send Last-Modified but no ETag (such as some file hosts)
  are now downloaded over several connections instead of one, when the
  date is a strong validator under RFC 9110; a part from a changed file
  stops the download (ADR-033).

## [0.3.11] - 2026-12-30 (beta)

### Changed

- The main window scales up on large screens (x1.1 from about 1440 px
  wide, x1.2 from 1700 px, x1.35 from 2200 px), so a maximised window
  shows larger text and controls. Dialog windows keep their size.

## [0.3.10] - 2026-12-30 (beta)

### Changed

- The title bar shows the full name, Download Kinetic Manager.
- Setting hints no longer compare DKM with other download managers.

## [0.3.9] - 2026-12-30 (beta)

### Changed

- A redesigned, wider extension popup: a header with the DKM logo, the
  connection status in its own card, grouped sections and larger text.

### Fixed

- A download from a server without ETag or Last-Modified no longer fails
  at the first stall ("timeout during body"): within the retry budget it
  starts over with a fresh request, which must promise the same size.
  It is never spliced, since nothing proves the file is the same.

### Added

- After **Start** in the Download file dialog, a progress window for that
  download opens (speed, progress, Pause, Cancel); it gives way
  to "Download complete" when done. Settings: *Show the progress window
  after Start*.

## [0.3.8] - 2026-12-29 (beta)

### Added

- **Download complete window**, like IDM: when a download (file or
  video) finishes, a small window offers Open file, Open folder and
  Close; DKM stays in the tray. Turn it off in Settings: *Show a window
  when a download completes* (ADR-032).

### Fixed

- Videos (Download video) now announce when they finish or fail, like
  other downloads: a Windows notification when DKM is not in front, a
  toast in the window and a taskbar flash. Settings → notifications apply.

- Facebook reels in the feed were named "Facebook": a Media Session title
  that is only the site's name is ignored, and a reel's own link label
  (when unique on the page) names it.

## [0.3.7] - 2026-12-29 (beta)

### Changed

- The Download file dialog opens in its own small window; DKM's main
  window stays in the tray. When the browser has to start DKM, it starts
  in the tray too.

### Fixed

- Clicking the same download again within a minute was left to the
  browser (taken for a duplicate); it is now captured again.
- A download kept in the browser with Alt+click could still be taken
  over when the browser later reported its size or name.

- Gzip-compressed downloads from a fast server (the TFTAcademy and
  Overwolf installers) were still left to the browser: the browser counts
  them in expanded bytes, which looked like a different file. Their size
  is no longer compared.

## [0.3.6] - 2026-12-29 (beta)

### Fixed

- Downloads that a server sends gzip-compressed (such as the Overwolf
  installer) are now taken over from the browser and saved expanded, as
  the browser would save them. Before, the browser kept them, and the
  same link added to DKM directly was saved as compressed bytes. Other
  compressions are refused instead of saved wrongly (ADR-031).

## [0.3.5] - 2026-12-28 (beta)

### Changed

- **Download video** now opens the Download file dialog too: the name
  comes from the post (as `.mp4`, or `.m4a` for sound only), so the
  suggested folder is the Video category; the download starts after you
  confirm. Assembled videos start at once on Download later too.

### Fixed

- **Open in folder** opened Documents instead of the download's folder.

## [0.3.4] - 2026-12-28 (beta)

### Fixed

- **Download Video** on Facebook could send another video of the feed
  (one the page had preloaded) and name it after the site. It now offers
  only files whose length matches the video being watched, looks through
  older fetched files when the newest do not match, and says so instead
  of sending a different video. The name comes from the post's text,
  else the site and the time.

### Added

- File-type icons (video, audio, archive, document, program, image) in
  the download list.
- A sort menu (newest, oldest, name, largest, smallest, fastest) next to
  the state filter; the file column can be resized by dragging its edge
  (double-click resets) and keeps its width.
- Drag and drop onto the window: one link opens New download prefilled,
  several links or a TXT/CSV list open the import preview.
- Five colour themes (Ocean, Forest, Sunset, Violet, Graphite) next to
  System, Light and Dark, chosen from swatches in Settings.
- The sidebar shows the app version and checks for updates when DKM
  opens; **Update to vX** installs it in one click.

## [0.3.3] - 2026-12-28 (beta)

### Added

- A **Download file** dialog for downloads taken from the browser, like
  IDM: check or change the file name and folder (with **Browse**), then
  **Start download**, **Download later** or **Cancel** (ADR-030). Turn it
  off with *Ask for the name and folder of browser downloads* in
  Settings.

### Changed

- The last theme is painted before the window loads its settings, and
  the System theme follows Windows' own setting, so DKM no longer flashes
  light at startup.
- Settings save themselves half a second after each change, and at once
  when you leave the page; the Save settings button is gone. An option
  changed without pressing Save was lost before, e.g. after an update.
  All settings writes are queued and apply only their changes to the
  latest saved settings, so quick changes no longer undo each other.

## [0.3.2] - 2026-12-28 (beta)

### Removed

- The MSI installer (ADR-029). Releases ship the NSIS installer and the
  portable zip. Copies installed from an MSI do not update themselves:
  uninstall and install the NSIS build.

## [0.3.1] - 2026-12-28 (beta)

### Fixed

- Captured browser downloads were saved under the URL's last segment
  (for Google Drive a random id) instead of the name the server sends in
  `Content-Disposition`; DKM now uses the same name the browser would.
- With "Ask where to save each file" on, the browser showed its Save As
  dialog before DKM could take the download. The extension now holds the
  browser's file naming (at most 9 seconds) until DKM has decided.

## [0.3.0] - 2026-12-27 (beta)

IDM-style browser capture (ADR-027).

### Changed

- Automatic capture is on by default; settings from older versions are
  switched to capture on once.
- Browser downloads with signed links (query tokens), redirects, unknown
  sizes and no ETag or attachment header are now taken over, e.g. Google
  Drive. The extension sends the site's cookies, the referrer without its
  query and the User-Agent; DKM keeps the cookie in Windows Credential
  Manager.
- Hold Alt while clicking to leave a download to the browser.

### Security

- The browser download is cancelled only after DKM fetched the response
  with the same cookies and found a file, not an HTML page.
- The native messaging mailbox truncates its WAL after each answer so
  request bodies, which can now hold cookies, do not remain on disk.

## [0.2.0] - 2026-12-27 (beta)

Release preparation and documentation (Phase 18). No change to download
behavior.

### Added

- MIT license, README, contributing guide, security policy, user guide,
  browser extension installation guide, troubleshooting guide, benchmark
  report, known limitations, third-party notices, release checklist and
  release notes.
- License metadata in every Cargo and npm manifest.

### Changed

- CI and release builds use the Rust toolchain pinned in
  `rust-toolchain.toml` (1.91.1), check out text files with LF and build
  the native host before the Cargo steps.

## [0.1.0] - 2026-12-27

First public build, published as a GitHub release with signed updater
artifacts.

### Added

- Download engine (Rust, Tokio, Reqwest): single and multi-connection HTTP
  and HTTPS downloads, dynamic segmentation with work stealing, adaptive
  connection count with `429`/`503` and `Retry-After` handling, bounded
  retries, timeouts on every network stage, strict range and length checks.
- Disk path with bounded buffers, 1 MiB blocks, preallocation and a
  pipelined SHA-256 of multi-connection downloads.
- Durable jobs in SQLite: pause, resume, crash recovery from the last
  committed byte, link renewal, no-clobber publication and
  Mark-of-the-Web.
- Desktop app (Tauri 2, React): overview, list, queue and details views,
  live speed and segment progress, tray, single instance, English and
  Vietnamese, light and dark themes, command palette and shortcuts.
- Chromium MV3 extension and Native Messaging host for Chrome, Edge and
  Brave, with durable handoff and fallback to the browser.
- Media downloads: HLS and DASH VOD and page media tracks, merged with
  FFmpeg stream copy; DRM and live streams are refused.
- Advanced features: system, HTTP/HTTPS and SOCKS5 proxies with
  authentication, custom User-Agent and headers, network diagnostics,
  global and per-download speed limits, automatic retries, checksums,
  duplicate handling, categories, daily schedule, TXT/CSV import, history
  export, clipboard offers, confirmed shutdown after the queue, start with
  Windows, settings import and export.
- Security: secrets in Windows Credential Manager, log redaction, file name
  sanitizing, no automatic execution of downloads, security audit and
  supply-chain checks (`cargo audit`, `cargo deny`, `pnpm audit`).
- Release: per-user NSIS installer, MSI, portable zip, signed auto update
  through GitHub Releases, native host registration and clean uninstall,
  GitHub Actions for CI and releases.

[Unreleased]: https://github.com/duckiend3v/DownloadKineticManager/compare/v0.3.3...HEAD
[0.3.3]: https://github.com/duckiend3v/DownloadKineticManager/releases/tag/v0.3.3
[0.3.2]: https://github.com/duckiend3v/DownloadKineticManager/releases/tag/v0.3.2
[0.3.1]: https://github.com/duckiend3v/DownloadKineticManager/releases/tag/v0.3.1
[0.3.0]: https://github.com/duckiend3v/DownloadKineticManager/releases/tag/v0.3.0
[0.2.0]: https://github.com/duckiend3v/DownloadKineticManager/releases/tag/v0.2.0
[0.1.0]: https://github.com/duckiend3v/DownloadKineticManager/releases/tag/v0.1.0
