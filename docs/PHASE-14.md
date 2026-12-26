# Phase 14 - Advanced download manager features

Status: complete. Automated criteria pass and manual Windows checks W1, W2
and S2 were recorded on 2026-12-26, including toast delivery and cancelling
a running shutdown countdown. Dependencies approved in ADR-023, additions
confirmed by the user.

## Scope

Network, download, desktop and security features listed by the user on
2026-12-26. Every feature uses the real engine, validates input, handles
errors and has tests. The download engine's measured throughput must not
regress (see "Performance guard").

## Delivery order

The phase is large. It is delivered in four slices. Each slice is complete,
tested and committed before the next starts. The phase closes only when all
four meet their criteria.

| Slice | Content |
|---|---|
| 14A Network | HTTP/HTTPS and SOCKS5 proxy, proxy auth, global and per-download proxy, custom User-Agent, controlled custom headers, proxy test, network diagnostics, secure credential storage |
| 14B Download | Speed limits (global, per task), retry policies, configurable max workers, checksum verification, duplicate handling, categories and folder rules, scheduled downloads, batch import TXT/CSV, history export, opt-in clipboard detection |
| 14C Desktop | Opt-in Windows startup, minimize to tray, notification settings, open file and folder, keyboard shortcuts, command palette actions, settings import/export, light and dark theme, complete English and Vietnamese UI |
| 14D Hardening | Log redaction audit, confirmation of high-impact actions (shutdown after queue), no auto-run of executables, performance regression run |

## Design

- Proxy and headers live in `http-transport` as a `Profile`
  (proxy URL, credential reference, User-Agent, extra headers). The engine
  receives a resolved profile per task; the global profile is the default and
  a task may override it. Clients are cached per profile so connection reuse is
  kept.
- SOCKS5 uses reqwest's `socks` feature (socks5h by default so DNS goes
  through the proxy). TLS verification stays on for all proxied traffic.
- Proxy passwords are stored in Windows Credential Manager through the
  `keyring` crate. Settings store only a credential ID. Nothing secret is
  written to `settings.json`, SQLite, exports or logs.
- Custom headers: allow-list by rule. Refused: `Host`, `Content-Length`,
  `Transfer-Encoding`, `Connection`, `Range`, `Accept-Encoding`, `Proxy-*`,
  and any name or value with control characters. `Authorization` and
  `Cookie` are allowed only per download, stored like credentials, and never
  logged.
- Speed limit: a shared token bucket in the engine's body read path (global)
  plus a per-task bucket. With no limit set the path is the current one.
- Checksum: optional expected MD5, SHA-1, SHA-256 or SHA-512 per task,
  computed on a blocking thread after completion. Mismatch marks the task
  failed and keeps the file.
- Duplicates: per-setting policy `rename` (default), `overwrite` (with
  confirmation) or `skip`, applied before any byte is written.
- Categories: extension-to-folder rules with defaults (Video, Music,
  Documents, Compressed, Programs, Pictures), user-editable and validated.
- Scheduler: start/stop windows by local time and weekday, persisted, driven
  by a Tokio task. Optional "shut down when queue completes" requires an
  explicit confirmation dialog with a cancelable countdown.
- Clipboard: off by default; when on, watches text for HTTP(S) URLs matching
  the category extensions and offers (never starts) a download.
- Import: TXT (one URL per line) and CSV (url, optional filename, folder,
  checksum), bounded to 10 000 rows, preview before adding.
- Export: history as CSV or JSON with query values always redacted (see
  ADR-023 additions: the store keeps no full URL for display).
- Settings import/export: JSON with schema version, validated on import,
  never containing secrets.

## Acceptance criteria

| ID | Criterion | Evidence (planned) |
|---|---|---|
| N1 | Downloads work through an HTTP proxy, an HTTPS (CONNECT) proxy and a SOCKS5 proxy, with and without auth | Integration tests with local proxy servers |
| N2 | Per-download proxy overrides the global one; "no proxy" works | Integration test |
| N3 | Proxy credentials are in Credential Manager only; settings, DB and exports contain no secret | Unit + file scan test; Windows manual check |
| N4 | Proxy test reports reachability, auth failure and timeout distinctly | Integration tests |
| N5 | Custom User-Agent and allowed headers are sent; forbidden headers are refused with a clear error | Unit + integration tests |
| N6 | Diagnostics report DNS, TCP, TLS, HTTP status, range support and timing for a URL without downloading it | Integration test |
| D1 | Global and per-task speed limits hold within 10 % over 10 s; unlimited path unchanged | Integration test with local server |
| D2 | Retry policy (count, backoff, which errors) is applied and bounded | Integration tests |
| D3 | Max workers setting bounds connections per task and running tasks | Integration test |
| D4 | Checksum match passes, mismatch fails clearly, large files hashed off the runtime | Integration test |
| D5 | Duplicate policy rename/skip/overwrite behaves as set | Integration tests |
| D6 | Category rules choose the folder; invalid rules refused | Unit tests |
| D7 | Scheduled start and stop windows start and pause tasks; state survives restart | Unit tests with a test clock |
| D8 | TXT/CSV import validates, previews and adds; errors list line numbers | Unit tests |
| D9 | History export redacts URLs by default | Unit test |
| D10 | Clipboard detection is off by default and only offers | Unit test + manual check |
| W1 | Startup with Windows is opt-in and removable | Manual Windows check |
| W2 | Minimize/close to tray, notifications per event as configured | Manual check |
| W3 | Open file and open folder work; executables are never run automatically | Manual check + unit test of the guard |
| W4 | Shortcuts and command palette actions cover the main commands | Frontend tests |
| W5 | Settings export/import round-trips and rejects invalid files | Unit tests |
| W6 | Light and dark themes, English and Vietnamese complete | Frontend tests (key parity) + screenshots |
| S1 | Logs never contain Authorization, Cookie, proxy passwords or full signed URLs | Log capture test |
| S2 | Shutdown after queue requires confirmation and can be cancelled | Frontend test + manual check |
| P1 | Throughput on the P08 local benchmark is within noise of the previous result | Benchmark run recorded in BENCHMARKS.md |

## Exclusions

- No PAC/WPAD auto-proxy discovery in this phase.
- No cloud sync of settings.
- No YouTube or DRM support (unchanged).

## Risks

- SOCKS5 and proxy auth must keep TLS verification and connection reuse.
- The speed limiter must not add overhead when off.
- Credential Manager behaviour differs for service accounts; tests use a
  dedicated target name and clean up.

## Results

Evidence: [checks](phase-14-checks.txt), [benchmark](BENCHMARKS.md#phase-14-performance-guard-p1).
Test files: `crates/download-engine/tests/{proxy,limits,redaction}.rs`,
`crates/http-transport/src/{profile,diagnose}.rs`, desktop modules
`secrets`, `network`, `organize`, `batch`, `schedule`, `settings`,
`features`, and `tests/desktop-phase14.test.mts`.

| ID | Status | Evidence |
|---|---|---|
| N1 | Pass | `http_proxy_carries_plain_and_tls_downloads_with_auth` (HTTP and CONNECT, 407 then auth), `socks5_proxy_carries_downloads_and_resolves_names_remotely` |
| N2 | Pass | `direct_mode_ignores_proxies_and_tls_stays_verified_through_proxies`; desktop `resolves_overrides_and_reads_secrets_from_secure_storage` |
| N3 | Pass (automated) | `round_trips_through_the_os_store_and_cleans_up` (real Credential Manager), `requests_split_secrets_from_persisted_options`, `global_settings_refuse_credentials_and_bad_values`, settings export test clears the saved flag |
| N4 | Pass | `diagnostics_report_each_stage_and_proxy_failures` (reachable, 407, unreachable proxy, timeout) |
| N5 | Pass | `headers_are_controlled`, `user_agent_and_headers_are_sent_but_credentials_stay_on_the_origin` |
| N6 | Pass | `diagnostics_report_each_stage_and_proxy_failures` (DNS, TCP, status, ranges, timings; TLS errors classified) |
| D1 | Pass | `ten_second_transfer_holds_the_limit_within_ten_percent`: 512 KiB/s limit, 535 441 B/s over 9.79 s (2.1 %); `per_task_limit_holds_within_ten_percent`, `global_limit_applies_and_unlimited_is_fast`, live change in `holds_the_rate_and_can_change_or_lift_it` |
| D2 | Pass | `retry_delays_grow_and_are_capped`, `only_transient_errors_are_retried`, existing Retry-After tests in `transfer.rs` |
| D3 | Pass | Workers and concurrent downloads validated in `validates_progress_hz_language_and_limits`; existing bound tests in `connections.rs` |
| D4 | Pass | `verifies_files_with_every_algorithm`, `parses_and_rejects`; frontend `normalizeChecksum` test |
| D5 | Pass | `duplicate_policy_decides_before_any_byte_is_written` |
| D6 | Pass | `defaults_are_valid_and_route_by_extension`, `rejects_invalid_rules` |
| D7 | Pass | `windows_in_one_day_and_over_midnight`, `rejects_bad_times`; schedule persisted in `settings_round_trip_and_old_files_load` |
| D8 | Pass | `txt_import_validates_with_line_numbers`, `csv_import_reads_columns_and_quotes`, `import_is_bounded` |
| D9 | Pass | `history_export_quotes_and_defuses_formulas` (query values hidden, formulas defused) |
| D10 | Pass (automated) | `clipboard_detection_only_offers_downloadable_links`; default off in settings tests |
| W1 | Pass | Manual: enabling adds HKCU `Run` value `"…\\dkm.exe" --minimized`; disabling removes it |
| W2 | Pass | Manual: minimize hides the window to the tray, tray click and a second launch restore it; a failed download produced a Windows toast (see checks) |
| W3 | Pass (automated) | `executables_are_recognized`, frontend `isExecutableName`; open asks first, never auto-runs |
| W4 | Pass | `shortcuts map keys to actions…` frontend test |
| W5 | Pass | settings export/import tests reject wrong format, version and invalid values |
| W6 | Pass (automated) | key parity and theme variable tests in `desktop-phase14.test.mts` |
| S1 | Pass | `secrets_never_reach_the_logs` (TRACE level, proxy password, Authorization, Cookie, signed query) |
| S2 | Pass | Manual: palette command shows a warning confirmation; confirming while idle is refused ("Nothing is downloading; shutdown was not scheduled"); armed during a download, Windows logged event 1074 from `shutdown.exe` on completion and DKM's Cancel aborted it (`shutdown /a` then reported 1116, nothing pending). Unit: `shutdown_uses_the_system_program_with_a_grace_period` |
| P1 | Pass within noise | Two paired A/B runs, see Benchmarks and P14-L9 |
