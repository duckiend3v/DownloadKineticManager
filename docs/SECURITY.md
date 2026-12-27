# DKM security

This document states what DKM protects, where its trust boundaries are and
how its security checks are run. The findings of each audit are kept in
their own report; the latest is
[Phase 15 security audit](SECURITY-AUDIT-PHASE-15.md).

## Reporting a problem

DKM is not published yet. Report security problems privately to the
maintainer, not in a public issue. Include the DKM revision, the steps and
whether secrets or files outside the download folder are affected.

## Assets

- Files on disk: the user's existing files must never be overwritten,
  deleted or written outside the chosen download folder without the user's
  explicit choice.
- Secrets: proxy passwords and per-download `Authorization` and `Cookie`
  values, plus cookies the browser extension forwards for page media.
- Integrity: a download is reported complete only when its bytes match the
  server's representation (and the user's checksum when given).
- The machine: no downloaded file is executed automatically, and high-impact
  actions (shutdown) need confirmation.

## Trust boundaries

| Boundary | Untrusted side | Controls |
|---|---|---|
| Network | Every server, redirect, proxy and response | TLS always verified (rustls, no bypass); redirects re-validated per hop, HTTPS-to-HTTP downgrade refused, credentials dropped on cross-origin hops; strict `Content-Range` and length checks; bounded retries honoring `Retry-After`; timeouts on connect, headers, body and retry waits |
| File names | `Content-Disposition`, URL paths, imports | One portable component only: no separators, drive or stream (`:`), device names, trailing dot or space, control, bidi or invisible characters; published with no-clobber moves |
| Downloaded content | The file itself | Never executed; Mark-of-the-Web (`Zone.Identifier`, ZoneId=3, origin only) written before publication; opening programs or scripts requires confirmation; FFmpeg inputs restricted to local plain media containers |
| Browser | Web pages and other extensions | MV3 worker accepts messages only from its own content scripts (top frame, non-incognito) and popup; no `externally_connectable`; pages never reach native messaging |
| Native messaging | The browser and the host process | Exact extension origin allowlist checked by host and desktop; 64 KiB frames; strict JSON schema with unknown fields refused; canonical HTTP(S) URLs only; no caller-supplied paths, names or headers |
| Desktop IPC | The webview | Bundled UI only (no remote content); CSP `default-src 'self'` with `object-src`, `base-uri`, `form-action` and `frame-ancestors` closed; minimal Tauri capabilities (no `fs`, `shell` or `http` plugin permissions) |
| Same Windows user | Other software running as the user | Inside the trust boundary. The native mailbox uses a current-user ACL and Credential Manager is per user, but software running as the same user can read them. This is the Windows model and is accepted |

## Secrets

- Stored only in Windows Credential Manager under the service
  "DKM - Download Kinetic Manager". Values longer than one entry allows are
  split over numbered entries. Settings, SQLite stores and exports record
  only that a secret exists.
- Never logged: `Authorization`, `Cookie`, proxy credentials, query values
  and signed URL parameters are redacted (`secrets_never_reach_the_logs`).
- Sent only to the origin the download started at.

## Running the security checks

From the workspace root in PowerShell 7:

```powershell
. ./scripts/environment.ps1
$env:Path = (Get-DevPath) + ";$PWD\.dev-tools\cargo-tools\bin"
cargo audit
cargo deny check
pnpm audit
cargo test --workspace --locked
```

`cargo-audit` and `cargo-deny` are installed into `.dev-tools/cargo-tools`
with `cargo install --locked --root .dev-tools\cargo-tools cargo-audit` and
`cargo-deny --version 0.21.0` (the newest release that supports the
workspace's Rust 1.91). The policy is in [deny.toml](../deny.toml):
vulnerabilities, unmaintained, unsound and yanked crates fail; licenses
must be on the allowlist; crates come from crates.io only. An exception is
added only with a written reason and review date, never to make a build
pass.

The long checks are opt-in:

```powershell
$env:DKM_SOAK_SECS = '600'
cargo test -p download-engine --test stress -- --ignored --nocapture
cargo test --release -p download-engine --test ranges large_real_file -- --ignored --nocapture
$env:DKM_REQUIRE_FFMPEG = '1'   # fail instead of skipping FFmpeg tests
```
