# Phase 10 production desktop UI/UX

## Branding follow-up

Rename the project directory to Download Kinetic Manager. Keep the existing
binary, package identities, data locations, and English and Vietnamese UI.
Use a single D-shaped download mark for the title bars, WebView favicon,
Windows executable, tray, and MV3 icons. Check the packaged assets, launch
the WebView2 smoke test and verify both locales from the renamed path.
Exclude Phase 11 features.

**DKM - Download Kinetic Manager** (formerly VelocityDM) pairs a dark-navy
Raycast/Linear-inspired React interface with the real Rust `download-engine`
via event-driven Tauri 2 IPC. The engine remains completely independent of
Tauri and browser UI code. Full English (`en`) and Vietnamese (`vi`)
localization is persisted in settings and synchronized across windows and
the system tray.

## Scope and exclusions

- **Included**:
  - Engine telemetry extensions in `crates/download-engine`: `SegmentProgress`,
    `Progress::current_bytes_per_second`, `redact_url`, `JobDetails`,
    `Store::list_details`, `Store::remove`, and `Store::run_with_telemetry`.
  - Tauri 2 desktop backend (`apps/desktop/src-tauri/`): `settings.rs`,
    `manager.rs`, `commands.rs`, `tray.rs`, and `main.rs` with zero new Cargo
    crates added to `Cargo.lock` (`features = ["tray-icon"]`).
  - Frontend (`apps/desktop/src/`): custom frameless title bar, sidebar
    navigation, overview dashboard, virtualized compact download table with
    container-query responsive columns, new download dialog, URL renewal
    dialog, docked details panel and standalone details window (`?window=details&id=<id>`),
    ResizeObserver-backed real-time SVG throughput chart, segment visualization
    bar + table, queue view, completed/failed views, settings view, search and
    state filters, command palette (`Ctrl+K`), context menus, system tray
    integration, and in-app completion/failure toast notifications.
  - Unit tests (`tests/desktop-ui.test.mts`), backend unit tests, engine store
    tests, and a real Windows WebView2 E2E smoke test (`tests/desktop.smoke.mts`).
- **Excluded**:
  - Browser extension Native Messaging integration.
  - FFmpeg media processing.
  - Signed installer packaging and auto-updates.
  - Phase 08 reliability and performance evaluation (remains `Not started`).

## Design tokens

| Token | Hex | Purpose |
| --- | --- | --- |
| Background | `#0B0F19` | Primary window and table background |
| Surface | `#111827` | Cards, sidebar, title bar, dialogs |
| Border | `#263244` | Hairline separators and frames |
| Primary | `#3B82F6` | Active indicators, primary actions, chart stroke |
| Text | `#E5E7EB` | Primary foreground text |
| Muted | `#94A3B8` | Secondary labels, metadata, inactive icons |

## IPC and performance architecture

- **Event-driven, zero idle polling**: `DownloadManager::progress_loop` waits
  on a `tokio::sync::Notify` when no transfer is active. No continuous frontend
  polling loop exists.
- **Configurable batching (4–10 Hz)**: Progress snapshots are batched and
  emitted on `downloads:progress` at `DesktopSettings::progress_hz` (default
  6 Hz, validated range `4..=10`), with a capped 120-point history window.
- **No raw chunks over IPC**: Only structured scalar metrics and segment byte
  ranges cross the Tauri IPC boundary.
- **Render efficiency & virtualization**: Normalized Zustand store
  (`byId`, `ids`), `React.memo` rows, and windowed virtualization
  (`computeVirtualRange`) bound DOM nodes for large download lists.
- **No fabricated metrics**: Every speed, ETA, elapsed time, worker count,
  segment bar, and chart point comes directly from live engine telemetry.

## Acceptance mapping

| Criterion | Evidence |
| --- | --- |
| Dark-navy theme, title bar, sidebar, overview, queue, completed, failed, settings | Visually verified in [overview screenshot](phase-10-overview.png) and [details screenshot](phase-10-details.png); body background asserted as `rgb(11, 15, 25)` in `tests/desktop.smoke.mts`. |
| Download details (11 fields including redacted source URL) | `DownloadDetails.tsx` + `redact_url` unit tests + WebView2 E2E assertion rejecting leaked query token `supersecretvalue` in DOM and stdout. |
| Real-time throughput chart & segment visualization | `ThroughputChart.tsx` (`ResizeObserver` 1:1 SVG scaling) and `SegmentBar.tsx` (single-line range table); live 4-segment transfer verified in [details screenshot](phase-10-details.png). |
| Virtualized table, responsive layout, keyboard nav, command palette, context menu | `tests/desktop-ui.test.mts` (10k-row `computeVirtualRange`, filters/sort), `@container` responsive grid verified at 1200x760 with docked details open, `Ctrl+K` open + `Escape` close verified in WebView2. |
| Real Tauri backend + engine integration & SHA-256 integrity | `tests/desktop.smoke.mts` downloads a paced 4 MB 4-worker file from `bench-server.mjs`, verifies SHA-256 on disk, exercises 404 failure flow, saves settings, and validates 2 real Rust `engine_status` responses. |
| System tray & notifications | `apps/desktop/src-tauri/src/tray.rs` (`TrayIconBuilder::with_id("velocitydm-tray")`, close-to-tray option, tooltip speed updates) and `ToastHost.tsx` completion/failure banners triggered by backend `downloads:notification` events. |
| Formatting, lint, typecheck, Rust & Node tests | [phase-10-checks.txt](phase-10-checks.txt): 104 Rust tests passed, 17 Node tests passed, Clippy `-D warnings` clean, ESLint clean, Prettier clean, Vite & Tauri offline builds clean. |

## Retained evidence

- [Phase 10 review log and SHA-256 hashes](phase-10-review-checks.txt)
- [Initial verification log and SHA-256 hashes](phase-10-checks.txt)
- [Details view screenshot (DKM EN live 4-segment transfer)](phase-10-details.png)
- [Overview screenshot (DKM EN KPIs, chart, completed & failed)](phase-10-overview.png)
- [Overview screenshot (DKM VI Vietnamese localization)](phase-10-vi.png)
