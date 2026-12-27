# Phase 17 - Production build, installer and auto update

Status: **open** pending MSI install and the first GitHub workflow run;
see Open items.

## Scope

- Release builds of the Rust workspace and the frontend; Tauri bundling.
- NSIS installer per user (no administrator rights) and MSI per machine.
- Portable zip with self-update disabled (marker `dkm-portable.txt`).
- Icon set from `apps/desktop/public/mark.svg`; version metadata
  (product, file version, publisher, copyright).
- WebView2 embedded bootstrapper.
- `dkm-native.exe` shipped as a Tauri external binary
  (`apps/desktop/scripts/sidecar.mjs`).
- The app registers the browser native host in HKCU at every start
  (`install.rs`), keeps existing allowed origins, adds the pinned extension
  ID and leaves registrations owned by another manifest alone.
- `dkm.exe --uninstall [--purge]`, called by the NSIS hook (honours
  "Delete the application data") and the MSI custom action (`DKM_PURGE=1`),
  never during updates.
- Signed updates (`update.rs`): HTTPS package only, 512 MiB cap, signature
  and signed version verified, transfers paused and checkpoints saved before
  install, paused transfers resumed on failure. UI in Settings, Updates.
- CI: extension build and smoke, `cargo deny`. Release workflow on `v*.*.*`
  tags: tests, signed build, portable and extension zips, license reports,
  `latest.json`, `SHA256SUMS`, **draft** release.
- Exclusions: Authenticode signing, store submission of the extension,
  bundled FFmpeg, ARM64.

## Acceptance criteria and evidence (2026-12-27, Windows 11 Pro 22631)

| #   | Criterion                                             | Evidence                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 | Result        |
| --- | ----------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------- |
| 1   | NSIS and MSI build from a clean config                | `pnpm tauri build` with updater signing: 2 bundles, 2 `.sig`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             | Pass          |
| 2   | Version and publisher metadata                        | Installed `dkm.exe` VersionInfo 0.1.0 / duckiend3v; Uninstall key DisplayVersion 0.1.0                                                                                                                                                                                                                                                                                                                                                                                                                                                                   | Pass          |
| 3   | Per-user install without elevation                    | `setup.exe /S` exit 0 into `%LOCALAPPDATA%\DKM - Download Kinetic Manager`, Start menu shortcut                                                                                                                                                                                                                                                                                                                                                                                                                                                          | Pass          |
| 4   | Native host registered by the app                     | E2E build started with an isolated profile: `host.json` points at installed `dkm-native.exe`, allows only `fbimkpaaakkbcfhbibhhfoceenbjmekg`, folder ACL owner-only, 3 browser keys                                                                                                                                                                                                                                                                                                                                                                      | Pass          |
| 5   | Registration logic                                    | `install::tests` (4, real HKCU under a test key): merge origins, idempotent, foreign keys kept, missing host refused, data removal refuses unrelated folders                                                                                                                                                                                                                                                                                                                                                                                             | Pass          |
| 6   | Uninstall removes registration, keeps or deletes data | Isolated profile, release NSIS: `/S` removed 3 keys and host.json, kept data; reinstall then `/S /DELETEAPPDATA` removed keys, host.json and data; install folder and Uninstall entry removed both times; developer registration untouched                                                                                                                                                                                                                                                                                                               | Pass          |
| 7   | Secrets purge                                         | `secrets::tests::delete_all_removes_every_part_and_only_this_service`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    | Pass          |
| 8   | Updater signature and signed version                  | Signature trusted comment carries `version:0.1.0`; `requireSignedVersion: true`                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | Pass (config) |
| 9   | Update keeps checkpoints, failure resumes             | E2E (debug builds, identifier `app.dkm.desktop.e2e`, isolated profile, loopback endpoint, real keys; log `phase-17-update-e2e.log`): 0.1.0 offered 0.1.1; tampered package refused with "signature verification failed" while a 2 MB/s download kept running; genuine package downloaded, transfer paused at 96.3 MB (48 s x 2 MB/s, nothing lost), 0.1.1 installed and relaunched, download shown Paused at 96.3 MB, resumed and completed, SHA-256 `3f8b69ff…44f6` matches; second update 0.1.1 to 0.1.2 installed with no dialog after the P17-R7 fix | Pass          |
| 10  | Release assets                                        | `tests/release-assets.test.mts` (names, https-only signed manifest, SHA256SUMS); workflow not yet run on GitHub                                                                                                                                                                                                                                                                                                                                                                                                                                          | Partial       |
| 11  | Consistent version, pinned ID, safe config            | `tests/release.test.mts`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 | Pass          |
| 12  | Checks (after review)                                 | `cargo fmt --check`, `clippy -D warnings`, `cargo test --workspace` (217 passed), signed bundle rebuild, `cargo deny check`, pnpm format/lint/typecheck, 64 node tests                                                                                                                                                                                                                                                                                                                                                                                   | Pass          |

One `cargo test --workspace` run exited 101 while the E2E debug build ran
in parallel; the rerun passed. Not attributed.

## Open items

- Repeat the install and update checks on a clean VM.
- Relaunch after an update into the default profile was not observed: the
  test profile was isolated and the default profile was locked by another
  running copy (P17-R8).
- First run of the GitHub workflows after the repository is pushed.
- MSI install (needs elevation) not run.
