# Known limitations

The user-facing limitations of the current release. Every item is tracked
with its evidence in [Known issues](KNOWN_ISSUES.md).

## Platform and distribution

- Windows 10/11 x64 only. Chromium browsers only (Chrome, Edge, Brave);
  no Firefox.
- Installers are not Authenticode signed; SmartScreen warns (P17-L1).
- Tested on the development machine only, not on a clean Windows install
  (P17-L2).
- The browser extension is installed unpacked; it is not in a store.
- The portable build does not update itself and keeps its data in
  `%LOCALAPPDATA%\DKM` (P17-L5).
- Release builds write no log file.

## Downloads

- HTTP and HTTPS only; no FTP, BitTorrent or other protocols.
- Multi-connection writes to one file are slower than one stream on the
  measured SSD; a single fast connection can beat eight (P16-L2).
- Adaptive connections ramp up gradually, so a fixed connection count can
  be faster on servers that limit each connection (P16-L4).
- POST forms, blob and data URLs and incognito windows are left to the
  browser. Cookies longer than 8 KiB cannot be handed over; those
  downloads stay in the browser.
- If DKM restarts between accepting a browser download and starting it,
  the site cookies are lost and a signed-in download may need a new link.
- Real Google Drive, OneDrive and other signed-in sites were tested by
  the maintainer only where noted in the changelog; the automated tests
  use a local site that behaves like Drive.
- Mark-of-the-Web cannot be written on FAT32, exFAT and some network
  shares (S15-13).

## Media

- FFmpeg and FFprobe must be installed separately.
- DRM-protected and live streams are refused.
- Media jobs do not use the proxy, speed limit or schedule (P14-L2).

## Network

- PAC and WPAD proxy scripts are not evaluated; set the proxy manually
  (P14-L1).
- Custom headers other than `Authorization` and `Cookie` follow
  cross-origin redirects and are stored unencrypted (S15-12).

## Measurements

- All performance and IDM comparisons are loopback runs on one machine;
  no internet, TLS or HDD measurements (P16-L1).
- The roadmap's reliability evaluation (P08: long runs, resource limits
  and injected failures on real networks) has not been done.
- There is no MSI installer since 0.3.2 (ADR-029). A copy installed from
  an earlier MSI does not update itself; uninstall it and install the
  NSIS build.
