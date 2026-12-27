# Phase 15 security audit report

Date: 2026-12-27. Revision: `b4a1efb` plus the Phase 15 changes.
Environment: Windows 11 Pro 10.0.22631 x64, Rust 1.91.1 MSVC, Node 26.15.0,
FFmpeg from `.dev-tools`, Chrome 160.0.8195.44.

Scope: the whole repository (download, transport and media engines, native
host, Tauri desktop, browser extension, scripts and CI) against the
checklist in [PHASE-15.md](PHASE-15.md). Method: code review of every
listed area, targeted experiments (FFmpeg, alternate data streams), the
dependency tools and new property, fault injection, stress and soak tests.

Severity: **High** – exploitable remotely without user action, or loss of
user files or secrets. **Medium** – exploitable with a plausible user action
or a weakened platform protection. **Low** – defense in depth, or needs an
unlikely precondition. **Info** – accepted design or no defect.

## Findings

| ID | Severity | Area | Finding | Status |
|---|---|---|---|---|
| S15-01 | Medium | Downloaded content | Files were published without Mark-of-the-Web, so SmartScreen, Office Protected View and script hosts treated downloaded programs and documents as local and trusted | Fixed |
| S15-02 | Medium | FFmpeg | A downloaded "track" that is really an `ffconcat` or HLS playlist made FFmpeg open files named inside it (verified: it tried to open a file next to the input). Local media could be pulled into the output | Fixed |
| S15-03 | Low | Retry storms | Automatic job retries used a fixed delay, so many downloads failing on one server retried together at a constant rate | Fixed |
| S15-04 | Low | Tauri CSP | `object-src`, `base-uri`, `form-action` and `frame-ancestors` were not restricted (`base-uri` and `form-action` do not fall back to `default-src`) | Fixed |
| S15-05 | Low | File names | Zero-width and directional marks (U+200B–U+200F, U+061C, U+FEFF) were accepted in names and can disguise an extension | Fixed |
| S15-06 | Low | Supply chain | No dependency policy was enforced: no license, source or advisory gate existed | Fixed: `deny.toml`, tools and procedure in [SECURITY.md](SECURITY.md) |
| S15-07 | Low | Dependencies | `chrono` 0.4.46 (direct dependency of the desktop, schedule clock only) is flagged unmaintained, RUSTSEC-2026-0543. No known vulnerability. `cargo deny check advisories` failed on it | Fixed: replaced by `jiff` (user decision) |
| S15-08 | Info | Dependencies | `glib` (unsound, RUSTSEC-2024-0429), `zvariant`, `zvariant_derive`, `zbus_names`, `proc-macro-error` (unmaintained) are Linux/macOS-only Tauri dependencies, absent from the Windows build graph | Not applicable to the shipped target |
| S15-09 | Info | Same-user boundary | The native mailbox and Credential Manager protect against other users, not against software running as the same user | Accepted Windows model |
| S15-10 | Info | Extension permissions | `http(s)://*/*`, `cookies`, `webRequest` and `scripting` are broad. They are needed for link capture and page media; cookies are read only for URLs the tab itself requested and go to the desktop in memory | Accepted, documented |
| S15-11 | Low | Desktop IPC | Commands trust the bundled webview: import and export commands take paths chosen in system dialogs but cannot prove that origin. Exploitation needs script injection into the UI; no HTML injection sinks exist and the CSP allows only bundled scripts | Open, accepted |
| S15-12 | Low | Headers | Custom headers other than `Authorization` and `Cookie` follow cross-origin redirects and are stored in `options.sqlite` (carried from P14-R14) | Open |

### Fixes

- **S15-01:** `shared_types::zone::mark_downloaded` writes
  `:Zone.Identifier` (ZoneId=3, `HostUrl` = origin only, never path or
  query). The engine marks the partial file before the no-clobber move,
  so a published file is never unmarked; crash recovery marks the partial
  before its own move (added in the Phase 15 review). Media outputs are marked before
  their move. A volume without alternate streams logs a warning and the
  download still completes.
  Tests: `zone::tests`, and every successful download in
  `download-engine/tests/transfer.rs` now asserts the mark.
- **S15-02:** FFprobe and FFmpeg receive, before every input,
  `-protocol_whitelist file -format_whitelist mov,mp4,…,flv`.
  Test: `ffmpeg_refuses_playlists_disguised_as_media` (real FFmpeg; a
  valid file still works through the same guard).
- **S15-03:** the automatic retry delay doubles per attempt from the
  configured value up to one hour (`automatic_retries_back_off_up_to_an_hour`).
  Request-level retries already used jittered backoff and `Retry-After`.
- **S15-04:** CSP extended with `object-src 'none'; base-uri 'none';
  form-action 'none'; frame-ancestors 'none'`.
- **S15-05:** the characters are refused by `safe_component`
  (`rejects_paths_devices_and_spoofing`, plus property tests).
- **S15-06:** [deny.toml](../deny.toml) targets the Windows build, fails on
  vulnerabilities, unmaintained, unsound and yanked crates, allows only
  permissive licenses plus MPL-2.0, and accepts crates.io only.

## Checklist results

| Area | Result |
|---|---|
| Path traversal | No finding. Remote names must be one portable component; folders come from settings or dialogs and must be absolute; imports re-validated by the backend. Property test `accepted_names_stay_in_their_folder` (4000 cases) |
| Unsafe and reserved names | No finding beyond S15-05. `CON`, `PRN`, `AUX`, `NUL`, `COM0-9`, `LPT0-9` (also superscripts), `CONIN$`, `CONOUT$` with any extension refused |
| NTFS alternate streams | No finding: `:` is refused in every name, so no download can target a stream. DKM writes only its own `Zone.Identifier` |
| Symlinks and reparse points | No finding. Partials are created with `create_new` and a share mode denying other writers; resume and recovery check `symlink_metadata`, a regular file and the volume file ID before reuse (`replaced_partial_is_not_deleted_or_overwritten`, `hard_link_cannot_redirect_partial_writes`) |
| File overwrite | No finding. Publication uses `persist_noclobber`; the "Replace" policy needs explicit confirmation and runs after validation (P14-R4) |
| Temporary file permissions | No finding. Partials inherit the destination folder ACL and deny other readers and writers while open; the native mailbox has a current-user ACL with inheritance disabled |
| Malicious Content-Disposition | No finding. RFC 6266 parsing with `filename*` precedence; unsafe values fall back to the URL name or are refused. Property test `server_names_are_always_safe` |
| Malformed responses and Content-Range | No finding. Exact `Content-Range` match per segment, strong ETag pinning, length checks, refusal of encoded bodies, overlong segments and `200` with `Content-Range` (`bad_ranges_and_versions_never_publish`, `rejects_bad_http_without_publishing`) |
| Integer overflow | No finding. Lengths are parsed as decimal digits only into `u64`; offsets use checked or saturating arithmetic; files above 4 GiB pass (`large_real_file`) |
| Race conditions and deadlocks | No new finding. Publication is claimed atomically; Phase 14 review fixed the shutdown and import races. Desktop locks are released before awaiting other work in the reviewed paths |
| Resource leaks | No finding. Soak test: see results below |
| Unbounded channels and concurrency | No finding. Writer channels are bounded (depth 2); engine admission refuses work beyond its job limit with `Busy`; per-host and per-task connection caps; media concurrency 16 at most, segment counts and manifest sizes capped |
| Retry storms | S15-03 fixed. Request retries have a shared budget, jittered backoff and honor `Retry-After` (capped) |
| TLS | No finding. rustls with platform roots; no `danger_*` call anywhere; verified through proxies (`https_trust_and_hostname_verification`, `direct_mode_ignores_proxies_and_tls_stays_verified_through_proxies`) |
| Redirects | No finding. Manual redirect loop with per-hop URL validation, HTTPS downgrade refusal, hop limit, credentials dropped across origins (S15-12 for other headers) |
| Credential leakage | No new finding. Log redaction test with an authenticated proxy and signed URLs; Mark-of-the-Web stores the origin only |
| Extension permissions | S15-10 (accepted) |
| Native messaging | No finding. Origin allowlist checked twice, framing and schema strict (`arbitrary_input_is_framed_or_refused`, `arbitrary_requests_are_validated`, protocol tests) |
| IPC authentication and authorization | S15-11 (accepted). Desktop IPC has no network listener |
| FFmpeg command injection | No command injection: no shell, arguments are separate, paths absolute and generated. S15-02 fixed content-level inclusion |
| Tauri capabilities and CSP | S15-04 fixed. Capabilities limited to window control and dialogs |
| Dependency vulnerabilities | `cargo audit`: 0 vulnerabilities, 6 warnings, all in non-Windows crates after S15-07 (S15-08). `cargo deny check`: all pass. `pnpm audit`: none |
| License compliance | Rust: MIT, Apache-2.0, BSD-3-Clause, ISC, Zlib, BSL-1.0, Unicode-3.0, CDLA-Permissive-2.0, 0BSD, CC0/MIT-0, Unlicense, and MPL-2.0 (5 crates from Tauri's HTML parser; file-level copyleft, used unmodified). JS production: MIT, ISC, Apache-2.0/MIT. Dev-only MPL-2.0 and BlueOak tools are not shipped. FFmpeg is not bundled; users supply it, so its LGPL/GPL terms do not attach to DKM |

## S15-07 resolution

The user chose on 2026-12-27 to replace `chrono` with `jiff` 0.2. `jiff`
was in `Cargo.lock` only for other platforms; on Windows it adds `jiff`,
`jiff-core`, `jiff-tzdb-platform` and `jiff-tzdb` (MIT/Unlicense, bundled
time zone data used only as a fallback to the Windows time zone). `chrono`
is no longer in the Windows build graph; it remains in `Cargo.lock` for
Linux/macOS-only Tauri crates, so `cargo audit` (which scans every
platform) still lists it while `cargo deny` (Windows graph) passes.
Tests: `times_parse_and_the_local_clock_is_read` and the schedule
property test.

## Test evidence

See [phase-15-checks.txt](phase-15-checks.txt) for commands and outputs.
