# Release checklist

Copy this list into the release issue or pull request and tick each item
with its evidence. A release is not published while an item that applies
is open. The steps behind each item are in [Release](RELEASE.md).

## Decide

- [ ] Version chosen: beta (`0.x.y`, GitHub **pre-release**) or stable
      (`1.0.0` and later). Stable needs every item under "Stable only".
- [ ] `CHANGELOG.md`: "Unreleased" renamed to the version and date.
- [ ] Release notes written in `docs/release-notes/v<version>.md`.

## Source

- [ ] Version equal in `Cargo.toml`, `tauri.conf.json` and the extension
      manifest (`tests/release.test.mts` checks it); `Cargo.lock` updated.
- [ ] Working tree clean, `main` pushed, CI green on the release commit.
- [ ] `KNOWN_ISSUES.md`, `LIMITATIONS.md` and `PROGRESS.md` current.
- [ ] `THIRD_PARTY_NOTICES.md` regenerated (`cargo deny list`,
      `pnpm licenses list --prod`).

## Checks (on the release commit)

- [ ] `pnpm format:check`, `lint`, `typecheck`, `test`, `build`,
      `extension:build`.
- [ ] `cargo fmt --check`, `clippy -D warnings`, `cargo test --workspace`.
- [ ] `cargo deny check`, `cargo audit`, `pnpm audit --prod`: no
      vulnerability in the Windows build; any finding is documented, never
      ignored to pass.
- [ ] `pnpm extension:smoke` on Chrome, Edge and Brave.
- [ ] `pnpm desktop build` produces the NSIS and MSI installers.

## Installers and update

- [ ] NSIS install, start, download, uninstall (keep data) and uninstall
      with **Delete the application data**.
- [ ] MSI install and uninstall (needs an administrator).
- [ ] Clean Windows VM: install, WebView2, first start, extension handoff.
- [ ] Update from the previous release through **Settings → Updates**,
      with a download running (paused and resumed, hash verified).

## Publish (maintainer only)

- [ ] `TAURI_SIGNING_PRIVATE_KEY` secret present; keys backed up offline.
- [ ] Tag `v<version>` pushed by the maintainer; the Release workflow
      succeeded and created a draft.
- [ ] Draft assets checked: installers, `.sig` files, portable zip,
      extension zip, `latest.json`, `SHA256SUMS`, license reports;
      a downloaded installer matches `SHA256SUMS`.
- [ ] Draft body replaced by the release notes; **pre-release** set for a
      beta.
- [ ] Published by the maintainer; `releases/latest/download/latest.json`
      answers with the new version.
- [ ] Extension store submission, if any, approved by the maintainer.

## Stable only

- [ ] Reliability evaluation (roadmap P08) done.
- [ ] Benchmarks over real internet servers and TLS.
- [ ] Authenticode-signed installers.
- [ ] MSI and clean-VM tests passed.
