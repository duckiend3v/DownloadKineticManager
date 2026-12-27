# Security policy

## Supported versions

DKM is in beta. Only the latest release receives security fixes.

| Version | Supported |
|---|---|
| Latest release | Yes |
| Older releases | No; update first |

## Reporting a vulnerability

Report vulnerabilities privately. Do not open a public issue.

1. Open the repository's **Security** tab and choose **Report a
   vulnerability** (GitHub private vulnerability reporting).
2. Include the DKM version or commit, Windows and browser versions, the
   steps to reproduce, and whether secrets, files outside the download
   folder or other users are affected.
3. Remove real passwords, cookies, tokens and signed URLs from logs and
   screenshots before sending them.

You should get an acknowledgement within 7 days. Fixes are released as a
new version and described in the [changelog](CHANGELOG.md) once users can
update.

## Scope

In scope: the desktop app, the download, transport and media engines, the
native messaging host, the browser extension, the installers and the
update channel.

Out of scope: software already running as the same Windows user (it can
read that user's Credential Manager and files; see the trust boundaries),
FFmpeg itself, and issues that need a modified build.

## Security model

The assets, trust boundaries, secret handling, update signing and the
checks run before each release are described in
[docs/SECURITY.md](docs/SECURITY.md). The latest audit is the
[Phase 15 security audit](docs/SECURITY-AUDIT-PHASE-15.md).
