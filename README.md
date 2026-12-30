# DKM - Download Kinetic Manager

DKM is a Windows download manager with its own download engine, written in
Rust. It splits files into segments, downloads them over several
connections, adapts the number of connections to the server, resumes after
pauses and crashes, and checks every finished file. A Chromium extension
hands browser downloads and page media over to the desktop app.

> **Status: beta** (latest release on the
> [releases page](https://github.com/duckiend3v/DownloadKineticManager/releases/latest)).
> Not everything on the roadmap is finished or measured; see
> [Known limitations](docs/LIMITATIONS.md) before relying on DKM.

![DKM overview window](docs/overview.png)

_The overview window of v0.3.11 after three browser downloads from a local
test server, each verified by SHA-256._

## Key features

- **Multi-connection downloads** with dynamic segmentation: idle workers
  split the largest remaining range, so a slow segment does not hold up
  the end of a download.
- **Adaptive concurrency**: the number of connections ramps up while it
  improves throughput and backs off on `429`, `503` and connection limits.
  `Retry-After` is honored and retries are bounded.
- **Pause, resume and crash recovery**: progress is committed to SQLite
  only after the bytes are on disk; a crash or power loss resumes from the
  last committed byte. Expired links can be renewed without losing data.
  A server without ETag or Last-Modified cannot be resumed safely, so a
  stalled transfer from it starts over within the retry budget.
- **Integrity**: SHA-256 of every multi-connection download, optional
  MD5/SHA-1/SHA-256/SHA-512 checks against a value you supply, strict
  `Content-Range` and length checks, no-clobber publication.
- **Queue and scheduling**: queue order, maximum parallel downloads,
  global and per-download speed limits, a daily schedule window, optional
  confirmed shutdown after the queue.
- **Browser integration**: Manifest V3 extension for Chrome, Edge and Brave
  with Native Messaging. Downloads started in the browser go to DKM
  automatically, including signed links and signed-in sites such as
  Google Drive (cookies are handed over and kept in Credential Manager).
  Alt+click keeps a download in the browser; if DKM cannot take it, the
  browser download continues untouched. Gzip-coded files are taken too
  and saved expanded.
- **Download windows**: a small _Download file_ window asks for the name
  and folder before a browser download starts (DKM suggests a folder by
  file type), a progress window follows **Start**, and a
  _Download complete_ window offers Open file and Open folder. The main
  window stays in the tray; each window can be turned off in Settings.
- **Media**: HLS and DASH (VOD, unencrypted) downloads with FFmpeg stream
  copy, plus page media detected by the extension. DRM and live streams are
  refused.
- **Network**: system, HTTP/HTTPS and SOCKS5 proxies with authentication,
  custom User-Agent and headers, network diagnostics. Passwords live in
  Windows Credential Manager.
- **Safety**: TLS is always verified, downloaded files are never run
  automatically, Mark-of-the-Web is written, and sensitive values are
  redacted from logs.
- **Desktop**: tray, single instance, eight colour themes, English and
  Vietnamese, keyboard shortcuts and command palette, a layout that scales
  up on large screens, notifications, signed auto update.

## Architecture

```text
 Chrome / Edge / Brave                 Windows desktop
┌──────────────────────┐   Native    ┌──────────────────────────────────┐
│ MV3 extension        │  Messaging  │ dkm-native (host)                │
│  service worker,     ├────────────►│  validates frames, user-only     │
│  popup, media detect │   (JSON)    │  SQLite mailbox                  │
└──────────────────────┘             └───────────────┬──────────────────┘
                                                     │
                                     ┌───────────────▼──────────────────┐
                                     │ dkm (Tauri 2 + React UI)         │
                                     │  manager, queue, schedule,       │
                                     │  settings, secrets, updater      │
                                     └───────────────┬──────────────────┘
                                                     │ Rust API
              ┌──────────────────────┬───────────────┴───────┬───────────────┐
              │ download-engine      │ http-transport        │ media-engine  │
              │ segments, workers,   │ reqwest client, proxy,│ HLS / DASH,   │
              │ adaptive control,    │ ranges, redirects,    │ FFmpeg merge  │
              │ SQLite store, disk   │ file names, diagnose  │               │
              └──────────────────────┴───────────────────────┴───────────────┘
```

The engine crates have no UI dependency and are tested on their own. See
[Architecture](docs/ARCHITECTURE.md) and [Decisions](docs/DECISIONS.md).

## Tech stack

| Area    | Technology                                                |
| ------- | --------------------------------------------------------- |
| Engine  | Rust (stable, pinned 1.91.1), Tokio, Reqwest with rustls  |
| Desktop | Tauri 2, React, TypeScript, Vite, Tailwind CSS, shadcn/ui |
| State   | Zustand, TanStack Query                                   |
| Storage | SQLite                                                    |
| Browser | Manifest V3, Native Messaging                             |
| Media   | FFmpeg and FFprobe (installed separately)                 |
| Build   | Cargo, pnpm, GitHub Actions, NSIS installer               |

## Installation

Requirements: Windows 10 or 11, x64. The installer adds WebView2 if it is
missing.

1. Download from the
   [latest release](https://github.com/duckiend3v/DownloadKineticManager/releases/latest):
   - `..._x64-setup.exe`: per-user installer, no administrator rights
     (recommended);
   - `DKM_..._x64-portable.zip`: no installation and no auto update.
2. Check the file against `SHA256SUMS`:
   `Get-FileHash .\<file> -Algorithm SHA256`.
3. Run the installer. The builds are not Authenticode signed yet, so
   Windows SmartScreen shows "Windows protected your PC"; choose
   **More info → Run anyway** only for a file whose hash you checked.
4. Install the browser extension: see the
   [extension installation guide](docs/EXTENSION-INSTALL.md).
5. For media downloads, install FFmpeg and FFprobe and put them on `PATH`
   or set **FFmpeg folder** in **Settings**.

Uninstalling from **Windows Settings → Apps** removes the browser
registration; tick **Delete the application data** to remove downloads
history and settings too. Downloaded files are never deleted.

## Usage

- **Add a download**: **New download** (`Ctrl+N`), paste one or more URLs,
  choose a folder and start. DKM also offers URLs copied to the clipboard
  when that option is on.
- **From the browser**: with the extension, downloads you start in the
  browser go to DKM; the toolbar menu lets you send links or the page's
  media.
- **Control**: pause, resume, retry, cancel, reorder the queue and set
  limits from the list or the details panel.
- **Import**: TXT or CSV lists of URLs from **Settings → Import and
  export → Import download list**.

The [user guide](docs/USER-GUIDE.md) covers every setting, and
[Troubleshooting](docs/TROUBLESHOOTING.md) the common problems.

## Build from source

Requirements: Windows 10/11 x64, Visual Studio Build Tools with the C++
workload, Rust 1.91.1 (picked up from `rust-toolchain.toml`), Node.js 24+
and pnpm 11 (`corepack enable`).

```powershell
git clone https://github.com/duckiend3v/DownloadKineticManager.git
cd DownloadKineticManager
pnpm install --frozen-lockfile
pnpm desktop dev                            # run the desktop app
pnpm desktop build                          # NSIS installer
pnpm extension:build                        # unpacked extension in apps/browser-extension/dist
cargo test --workspace --locked             # engine and desktop tests
pnpm test                                   # TypeScript tests
```

The [development guide](docs/DEVELOPMENT.md) lists every check, the
environment script and the test tools. Release builds and signing are
in [Release](docs/RELEASE.md).

## Roadmap

Done: core and multi-connection engine, dynamic segmentation, adaptive
connections, disk I/O, pause/resume/recovery, desktop UI,
browser extension, Native Messaging, media, advanced features, security
audit, performance work, installers and signed updates.

Next, before 1.0:

- Reliability evaluation (roadmap P08): long runs, resource limits and
  injected failures on real networks.
- Authenticode signing and a clean-machine test.
- Chrome Web Store publication of the extension.

See [Roadmap](docs/ROADMAP.md), [Progress](docs/PROGRESS.md) and the
[changelog](CHANGELOG.md).

## Contributing and security

Read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request.
Report vulnerabilities privately as described in [SECURITY.md](SECURITY.md).

## License

DKM is released under the [MIT License](LICENSE). Third-party components
keep their own licenses; see [Third-party notices](THIRD_PARTY_NOTICES.md).
