# Windows browser integration

Build from the workspace root with PowerShell 7 and the project toolchain.

```powershell
. ./scripts/environment.ps1
$env:Path = Get-DevPath
pnpm.cmd build
cargo build --locked -p dkm-native -p velocitydm --features custom-protocol
```

Load the unpacked apps/browser-extension/dist directory in each browser.
Copy its ID from the extensions page. Register only trusted IDs. The list
replaces the previous allowlist for all three browsers. Keep both binaries
together. Use -BinDir to select another build directory.

```powershell
$ids = (Read-Host 'Trusted extension IDs separated by spaces') -split '\s+'
./scripts/native-host.ps1 -ExtensionId $ids
```

Open the DKM popup and refresh. A ping starts the sibling dkm.exe if necessary.
The app stays available when closed to tray. The desktop lock is scoped to
its data directory. The active IPC consumer is unique per Windows profile.
Use the following command to remove the registrations and manifest.

```powershell
./scripts/native-host.ps1 -Unregister
```

The script uses HKCU under Software, with Google/Chrome, Microsoft/Edge and
BraveSoftware/Brave-Browser followed by NativeMessagingHosts/app.dkm.desktop.
See the [Chrome protocol](https://developer.chrome.com/docs/extensions/develop/concepts/native-messaging)
and [Edge registration guide](https://learn.microsoft.com/en-us/microsoft-edge/extensions/developer-guide/native-messaging).
Brave is tested with the Chrome registration present. Its independent key
lookup order is unverified.

## Wire format

Windows frames contain an unsigned little-endian 32-bit length followed by
1 to 65536 bytes of UTF-8 JSON. Each request has v equal to 1, a lowercase
hyphenated non-nil UUID id and an op. Unknown fields fail validation.
Replies carry v, id and status. Errors use status error and a fixed code.
Uncorrelatable errors have an empty id. Invalid framing closes the channel.
The extension opens a fresh port per call. The host can read consecutive
frames. Only framed responses go to stdout.

| Operation | Additional input | Response |
| --- | --- | --- |
| handshake | none | accepted with capabilities |
| ping | none | online from desktop |
| prepare | url; optionally expectedBytes, strong etag (with expectedBytes), cookie, referer, userAgent | ready with reservation |
| commit | reservation and original id | accepted |
| addDownload | url; optionally cookie, referer, userAgent | accepted with task |
| addBatchDownloads | urls array of 1 to 24 unique URLs | accepted with ordered task or error per item |
| captureMedia | direct audio or video url | accepted with task |
| getDownloadStatus | original single request id | accepted with download state and task |
| inspectMedia | HLS or DASH manifest url | accepted with media catalog (protocol, duration, up to 48 choices) |
| addMedia | manifest url, selection {video?, audio?, audioOnly}, optional title of up to 200 characters | accepted with task |

Media operations (`captureMedia`, `inspectMedia`, `addMedia`) accept a URL
query; see ADR-018. Choice IDs are 1 to 8 lowercase letters or digits.
Errors include `protected`, `live`, `unsupported`, `ffmpegMissing`,
`selection` and `timeout`.

The popup uses prepare and commit per reviewed link to keep retry ownership
independent. Single-step operations serve explicit requests only. The same
origin and UUID must always describe the same operation and payload.
Retry a timed-out batch unchanged. A batch can partly succeed.

## Storage and failure model

The host and desktop check the exact extension origin independently.
A SQLite mailbox in LocalAppData/DKM/Native uses an inheritable current-SID
ACL with inherited permissions disabled. The mailbox is limited to 32 rows.
Expired requests are skipped and cleared on subsequent posts. A single
blocking consumer polls every 60 ms while registered. No TCP listener is
created. Same-user software is within the trust boundary. Unregistering
leaves database files in place.

The desktop probes a GET with the browser's cookie, referrer and
User-Agent and a three-second timeout. It refuses HTML pages, encoded or
partial bodies, and a size or strong ETag that differs from what the
browser saw. It tests destination writability and persists a reservation before
ready. Chromium must confirm cancellation before commit. The durable store
associates the token and task in the same transaction and rechecks pinned
metadata before writing. Removing a task retains its receipt to prevent
replay. Acknowledgement means admission. Completion requires checking task
state. Pending jobs after abrupt shutdown may require manual resume.

Browser ping and request deadlines are 5.5 and 8 seconds. The host waits
4.5 and 6.5 seconds respectively. Failure before ready preserves the browser
transfer. After cancellation retry the existing ticket. Losing the profile
can strand a reservation. The store caps uncommitted reservations at 1024.
There is no automated orphan pruning or desktop recovery UI for lost tickets.

Canonical HTTP(S) URLs without credentials or fragment are accepted; a
query (signed link) is allowed since ADR-027. `prepare` and `addDownload`
may carry the browser's cookie for the URL (at most 8192 bytes, no control
characters), a referrer without query or fragment and the User-Agent.
The desktop validates with them, following at most 10 redirects and never
from HTTPS to HTTP, keeps them in memory until commit and stores the
cookie only in Windows Credential Manager with the task. The request
binding stores a SHA-256 of the cookie, and the mailbox truncates its WAL
after each answer so request bodies do not stay on disk. POST, blob, data,
encrypted or segmented media and browser-managed resources stay in the
browser. No other caller headers, filenames or destination paths are
accepted. The desktop chooses a safe name and configured directory.
Direct media is downloaded as bytes. No stream extraction or conversion runs.

## Reproduce

On a test account with no host registered, set DKM_BROWSER to the absolute
browser executable path and run `node tests/native.smoke.mjs` once per browser.
It temporarily registers a copied build, grants only loopback access in the
test manifest, runs an isolated desktop and removes its registration.
Run `pnpm.cmd extension:smoke` separately without registration for offline tests.
