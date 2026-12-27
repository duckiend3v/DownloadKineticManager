# Phase 19: IDM-style browser capture

Status: **complete** for the automated scope; a real Google Drive check
with the maintainer's account is still open (P19-L1).

Approved by the user on 2026-12-27; decision in
[ADR-027](DECISIONS.md#adr-027---idm-style-browser-capture).

## Acceptance criteria

| # | Criterion | Evidence | Result |
|---|---|---|---|
| 1 | Automatic capture on by default; old settings migrated once; user choice kept | `capture is on by default, old settings migrate once` (extension.test); E2E checks the popup | Pass |
| 2 | Signed links (query), redirects, unknown size, no ETag/attachment are captured | extension tests; desktop `signed_links_with_cookies_follow_redirects_and_are_admitted`; E2E Drive-like site on Chrome 160, Edge 159, Brave 159 | Pass |
| 3 | Cookies, referrer (without query) and User-Agent reach DKM and the server | Desktop test records the headers; E2E server sees the cookie on DKM requests and no referrer with a query | Pass |
| 4 | Browser download cancelled only after DKM validated a file with the same cookies; otherwise the browser keeps it | Desktop test: without the cookie the site answers HTML and prepare is refused; offline smoke on 3 browsers keeps downloads intact | Pass |
| 5 | Cookies never logged or stored outside Credential Manager | `Auth` Debug hides values (protocol test); request binding stores a SHA-256; E2E scans every profile file; mailbox WAL truncated (P19-R1) | Pass |
| 6 | Alt+click leaves the download to the browser | E2E on 3 browsers | Pass |
| 7 | Protocol validation of the new fields | `browser_identity_is_accepted_only_for_downloads_and_validated` | Pass |
| 8 | No regression | 222 Rust tests, 64 Node tests, clippy, fmt, deny, smoke and native E2E on 3 browsers ([checks](phase-19-checks.txt)) | Pass |
| 9 | Real Google Drive with a signed-in account | Needs the maintainer's account and an installed 0.3.0 build | Open |

## Changes

- `crates/native-host`: `cookie`, `referer`, `userAgent` on `prepare` and
  `addDownload`; queries allowed; size-only `prepare`; WAL scrubbing.
- `apps/desktop/src-tauri/src/browser.rs`: validation with the browser
  identity and bounded redirects, identity held in memory until commit,
  applied to the task (cookie to Credential Manager).
- Extension: relaxed `candidate`/`evidence`, final URL handover, cookies
  from `chrome.cookies`, Alt+click watcher (`keys.ts`), default-on capture
  with migration, texts in English and Vietnamese.
- Tests: protocol, desktop, extension unit tests, smoke and native E2E.
