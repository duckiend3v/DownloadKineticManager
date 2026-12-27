# Releasing DKM on Windows

This guide covers building, signing and publishing DKM for Windows 10/11 x64.
Phase 17 introduced it; see [Phase 17](PHASE-17.md) for the plan and
evidence.

## What ships

| Asset                                                   | Install scope                         | Updates                                                      |
| ------------------------------------------------------- | ------------------------------------- | ------------------------------------------------------------ |
| `DKM.Download.Kinetic.Manager_<v>_x64-setup.exe` (NSIS) | Current user, no administrator rights | Automatic, signed (`windows-x86_64-nsis`)                    |
| `DKM.Download.Kinetic.Manager_<v>_x64_en-US.msi` (WiX)  | All users, administrator rights       | Automatic, signed (`windows-x86_64-msi`), asks for elevation |
| `DKM_<v>_x64-portable.zip`                              | None (unzip and run)                  | Manual: replace the folder                                   |
| `DKM_<v>_browser-extension.zip`                         | Load unpacked or submit to a store    | Through the browser                                          |
| `latest.json`                                           | Updater manifest                      | Only when updater signatures were made                       |
| `SHA256SUMS`                                            | Checksums of every asset              | -                                                            |
| `licenses-rust.json`, `licenses-npm.json`               | Third-party license report            | -                                                            |

All installers contain `dkm.exe` and the browser native host
`dkm-native.exe`. WebView2 is installed by an embedded bootstrapper when it
is missing (Windows 11 ships it; Windows 10 may download it once, which
needs internet access during install).

## Two different signatures

**Updater signing (minisign, required for auto update).** `tauri build`
signs each installer with a private key and writes `<installer>.sig`. The
app trusts only the public key in `apps/desktop/src-tauri/tauri.conf.json`
(`plugins.updater.pubkey`) and refuses any package whose signature, or
signed version, does not match. This proves that an update came from
whoever holds the key. It costs nothing and is set up.

**Authenticode code signing (Windows trust, optional, not set up).** A
code-signing certificate from a certificate authority signs the `.exe` and
`.msi` so Windows shows the publisher and SmartScreen builds reputation.
Without it, Windows shows "Unknown publisher" and SmartScreen may warn
"Windows protected your PC" on download and first run. It does not affect
the updater's security, which rests on the minisign signature.

## Keys

Keys are generated outside the repository, in `%USERPROFILE%\.dkm-release-keys`
(readable only by the owner):

| File                | Purpose                                 | Where it goes                                             |
| ------------------- | --------------------------------------- | --------------------------------------------------------- |
| `updater.key`       | Updater private key (minisign)          | GitHub secret `TAURI_SIGNING_PRIVATE_KEY` (file contents) |
| `updater.key.pub`   | Updater public key                      | Committed in `tauri.conf.json`                            |
| `extension-key.pem` | Private key that fixes the extension ID | Keep offline; needed only to package a `.crx` yourself    |
| `extension-pub.b64` | Public key                              | Committed as `key` in the extension manifest              |
| `extension-id.txt`  | `fbimkpaaakkbcfhbibhhfoceenbjmekg`      | Committed as `EXTENSION_ID` in `install.rs`               |

Back up the folder somewhere safe and offline. **If `updater.key` is lost,
installed copies can never be updated automatically again**; users would
have to reinstall a build with a new public key. If it leaks, anyone can
sign updates the app will install: rotate it (new key pair, new build) and
tell users to reinstall.

The updater key was generated without a password. To add one, generate a
new pair with `pnpm --dir apps/desktop tauri signer generate -w <path>`,
enter a password, update `pubkey` in `tauri.conf.json`, and set the
`TAURI_SIGNING_PRIVATE_KEY_PASSWORD` secret. Do this before the first
public release, because changing the key later strands installed copies.

## One-time GitHub setup

1. In the repository, open Settings, then Secrets and variables, then
   Actions, then New repository secret.
2. Name `TAURI_SIGNING_PRIVATE_KEY`, value: the full contents of
   `updater.key` (one line of base64).
3. If the key has a password, add `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`.

Never commit these values or paste them into issues or logs. The workflow
reads them only from secrets. Without the secret, the release builds
installers without `.sig` files and writes no `latest.json`, so that
release cannot be installed by the updater.

## Making a release

1. Set the same version in `Cargo.toml` (`[workspace.package]`),
   `apps/desktop/src-tauri/tauri.conf.json` and
   `apps/browser-extension/public/manifest.json`. `pnpm test` checks they
   match.
2. Commit, then tag and push: `git tag v0.1.1` and
   `git push origin main v0.1.1`.
3. The `Release` workflow checks that the tag equals the version, runs the
   tests and `cargo deny` in parallel with the build, signs for the
   updater, collects assets and, when both jobs pass, **publishes** the
   release as the latest one (ADR-028), with notes from
   `docs/release-notes/vX.Y.Z.md`. There is no draft step.
4. Installed copies look at
   `https://github.com/duckiend3v/DownloadKineticManager/releases/latest/download/latest.json`,
   which only resolves to a published, non-prerelease release.

## How an update runs

1. Settings, then Updates, then Check: the app fetches `latest.json` over
   HTTPS and compares versions (only newer versions are offered).
2. Download and install: the package downloads while transfers keep
   running, and its signature and signed version are verified.
3. DKM pauses every transfer and waits for each to save its checkpoint,
   then starts the installer and exits. NSIS updates in place without
   running the uninstaller, so settings, history and partial downloads in
   `%LOCALAPPDATA%\DKM` are kept.
4. If anything fails (network, signature, installer), the error is shown,
   the transfers that were paused resume, and the user can retry.

## Uninstall

- **NSIS:** Windows Settings, Apps, or the Start menu entry. The
  uninstaller runs `dkm.exe --uninstall`, which removes the browser
  native-host registration and the autostart entry. Ticking "Delete the
  application data" also removes `%LOCALAPPDATA%\DKM` and DKM's saved
  credentials in Windows Credential Manager (`--purge`). Downloaded files
  are never removed.
- **MSI:** the same cleanup for the user who uninstalls. Data is kept
  unless the uninstall is run with `msiexec /x <package> DKM_PURGE=1`.
  Other Windows users of a per-machine install keep their HKCU browser
  registration until they run `dkm.exe --uninstall` themselves (it points
  to a removed file and does nothing).
- **Portable:** run `dkm.exe --uninstall` (add `--purge` to delete data),
  then delete the folder.

## Current limitations

- No Authenticode signature: SmartScreen and "Unknown publisher" warnings.
- The extension is not in the Chrome Web Store or Edge Add-ons. It is
  loaded unpacked from the zip; its fixed ID comes from the manifest key.
  A store listing gets a store-assigned ID, which must then be added to
  `install.rs`.
- The portable build stores data in `%LOCALAPPDATA%\DKM`, not beside the
  executable, needs WebView2 to be present, and does not update itself.
- FFmpeg is not bundled; media merging needs a user-provided FFmpeg.
- Installers are tested on the development machine only; no clean Windows
  VM or Windows Sandbox was available (see [Phase 17](PHASE-17.md)).
