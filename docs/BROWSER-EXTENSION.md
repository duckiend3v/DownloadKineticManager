# DKM Browser Integration development guide

Download Kinetic Manager (formerly VelocityDM) ships a Chromium Manifest V3
client. Follow [Windows integration](NATIVE-MESSAGING.md) to build and register
the host. Desktop offline means no valid host round trip. Links with query
parameters require browser fallback.

## Build and install

From the workspace root in PowerShell 7, using supported Node LTS and pnpm:

```powershell
pnpm.cmd install --frozen-lockfile
pnpm.cmd extension:build
```

Open chrome://extensions, edge://extensions or brave://extensions, enable
developer mode, choose **Load unpacked** and select
`apps/browser-extension/dist` (the directory containing manifest.json).
If using the distribution archive, extract it first. Pin DKM. Rebuild and
reload the extension after source changes. Chromium 120+ is the declared floor,
not a claim of test coverage on every version.

## Use

1. Open the toolbar popup. Check the desktop indicator or refresh it.
   Integration and automatic capture default on (ADR-027); settings saved
   by older versions are switched to capture on once. Hold Alt while
   clicking a link to let the browser download it instead. Switching
   integration off removes menus and stops offers. Revoke individual site
   grants separately under **Capture & filters**.
2. Paste an HTTP(S) direct link, right-click a link and choose **Download
   with DKM**, or select text spanning links and use **Selected links**.
   **All eligible links** scans anchors and image maps in the current
   document on demand. The popup targets the main frame. A context menu
   targets the clicked frame when permitted. Restricted pages and
   inaccessible frames can return no links.
3. Review the list and uncheck unwanted files. Select **Use browser** to
   request fresh GET downloads in Chromium or **Send to DKM** when online.
   Only use these commands for known direct links. Queries may contain
   credentials. The full URL goes to the chosen recipient. Browser GETs
   use Chromium's own credential policy. Link downloads never carry cookies;
   only page-video files do (ADR-022).
   Keep the popup or review window open until the batch finishes.
4. Save file extensions such as `zip, pdf, tar.gz`, bare excluded domains
   such as `example.org` (also excludes subdomains), and the minimum size
   in KiB. Empty extensions allow all. A direct link's size is unknown.
   No speculative HEAD or GET is made by the extension. The browser's
   reported name takes precedence over the URL when it has an extension.
5. For existing browser downloads, visit the desired site and press
   **Allow** under **Capture & filters**. This requests access only for
   that scheme and hostname, across ports. Grant it before starting a
   download. Use the toolbar promptly when the review badge appears.
   With automatic capture enabled, eligible attachments are offered directly.
   This requires both site permission and an independently verified host.
6. Never replay a form submission as a link. POST, blob, data, redirects,
   unknown size, query-bearing automatic candidates, dangerous or paused
   downloads, foreign referrers, missing evidence and unverified resources
   stay in Chromium. A failed automatic offer leaves the original alone.
   When confirmation is unresolved, use **Retry handoff** for that transaction
   only. Do not initiate an independent download until ownership is known.

## Permissions and privacy

| Capability                           | Reason                                                                                                                                 |
| ------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------- |
| downloads                            | Observe starts and changes, check one ID or an exact active URL, cancel only on a durable reservation, start explicit browser fallback |
| activeTab, scripting                 | Read links in the isolated world of a user-invoked tab                                                                                 |
| contextMenus                         | Register direct, selected and page actions                                                                                             |
| storage                              | Settings, pending IDs and short-lived session state across worker suspension                                                           |
| nativeMessaging                      | One local port per ping, prepare or commit, closed on reply or timeout                                                                 |
| webRequest, HTTP(S) host access at install (ADR-021) | Read attachment evidence and media response types on sites the user has not restricted, without blocking traffic or reading request headers |
| alarms                               | Expire unused reviews and session metadata across worker restarts                                                                      |
| cookies (ADR-022)                    | Read the browser's cookies for a page-video file, only when the user opens that item, and pass them to DKM in memory                 |

No history permission, remote code, static content
scripts or incognito support. The media button script is registered at
runtime and stops when the user turns media detection off. API listeners register at module
evaluation. Only the bundled popup may send commands. A context review uses
one random, single-use ID. The URL list is session-only and cannot be redeemed
after 60 seconds. A minute alarm removes expired data when Chromium wakes it.
Only the latest context review can be opened. Unsubmitted links stay in the UI.
The extension stores neither download history nor URL lists in local storage.
Pending transactions retain the UUID, SHA-256 URL fingerprint, stage, time
and optional browser download ID. Treat fingerprints as sensitive metadata.

At most 32 operations are queued and processed serially. A scan checks up
to 20,000 document links and 1,000 unique HTTP(S) candidates. Up to 100
eligible URLs of at most 4,096 characters can be reviewed per batch. Narrow
larger selections. A successful URL is suppressed for 60 seconds in the
current session (last 256). Unresolved IDs survive browser restarts and
block resubmission. A new extension installation cannot recover these IDs.

## Native protocol v1

The Chromium host name is `app.dkm.desktop`. Use a new UUID per transaction.
Each call exchanges one JSON object over a new Native Messaging port.
Every reply echoes the transaction ID. Ping and commit replies have exactly
three fields; prepare replies have exactly four fields including an opaque
reservation token (16–128 URL-safe characters). No application
commands, local paths, cookies, POST bodies, page text, authorization headers
or referrer are sent. Examples show the wire shape only.

```json
{"v":1,"id":"<uuid>","op":"ping"}
{"v":1,"id":"<uuid>","status":"online"}
{"v":1,"id":"<uuid>","op":"prepare","url":"https://example.org/file.zip","expectedBytes":2048,"etag":"\"v1\""}
{"v":1,"id":"<uuid>","status":"ready","reservation":"<opaque-token>"}
{"v":1,"id":"<uuid>","op":"commit","reservation":"<opaque-token>"}
{"v":1,"id":"<uuid>","status":"accepted"}
```

- Ping has a 5.5 s deadline. Prepare and commit each have 8 s.
  Explicit new links omit expectedBytes and etag. The host must
  allowlist extension IDs, enforce request size and schemas, check URLs and
  redirects, and independently confirm that the unauthenticated GET is
  replayable. For an existing download it must match the strong ETag and
  byte count. Reject authentication flows and unexpected representations.
- **ready** must mean a recoverable durable reservation visible to the user,
  with no payload job started. A probe or app process alone is insufficient.
  The host must reconcile uncommitted reservations without silently starting
  or losing them. The reservation is bound to the transaction ID and must be
  idempotent: replaying prepare for that ID returns the same token and state.
  No desktop transfer may start without commit.
- The client rechecks the item and grant, records intent before cancellation
  and confirms interrupted/USER_CANCELED before issuing commit. A completed
  browser download wins. Missing evidence after cancellation stays unresolved.
  The client cannot distinguish every concurrent user cancellation.
- **accepted** must mean exactly one durable job for the transaction.
  Commit must validate the reservation and be idempotent across host restart;
  retrying it returns the same acceptance without starting another transfer.
  [Phase 12](NATIVE-MESSAGING.md) covers replay and lost-ticket limitations.

See [Chromium downloads](https://developer.chrome.com/docs/extensions/reference/api/downloads),
[webRequest](https://developer.chrome.com/docs/extensions/reference/api/webRequest),
[worker lifecycle](https://developer.chrome.com/docs/extensions/develop/concepts/service-workers/lifecycle)
and [Native Messaging](https://developer.chrome.com/docs/extensions/develop/concepts/native-messaging).
Firefox will require a separate WebExtensions adapter and registration path.

## Verify

```powershell
pnpm.cmd format:check
pnpm.cmd lint
pnpm.cmd typecheck
pnpm.cmd test
pnpm.cmd extension:build
$env:DKM_BROWSER = (Get-Command chrome.exe -ErrorAction Stop).Source
pnpm.cmd extension:smoke
```

Set DKM_BROWSER to the absolute path of the chosen executable if absent
from PATH. With no override Playwright expects its matching Chromium
installation. Use a machine without a registered DKM host for offline tests.
The runner uses temporary profiles, loopback fixtures and a local DevTools
pipe for the standard Google Chrome install path. It loads the unchanged
build first. A second disposable copy grants loopback access only for
the fixture, avoiding a UI permission prompt. The shipping manifest is
unchanged. The separate native smoke test temporarily registers a host.

Manually verify the three native context menu entries and the install-time
permission warning. Restrict a test site's access in the browser and confirm
capture and media detection stop there. Test browser-managed authentication
and file-save dialogs before release. See [native tests](phase-12-checks.txt).
