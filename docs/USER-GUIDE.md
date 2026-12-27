# DKM user guide

## Main window

- **Overview**: total live speed, queued, completed and failed counts, a
  throughput chart and recent downloads.
- **All downloads**, **Queue**, **Completed**, **Failed**: lists with
  progress, speed and segment bars. Select a row to open its details:
  size, speed, ETA, segments, errors and actions.
- **Search or run command** (`Ctrl+K`): the command palette. **New
  download** is `Ctrl+N`; **Settings** lists every shortcut.

## Adding downloads

- **New download**: paste HTTP or HTTPS links, choose the folder and,
  under **Advanced**, a checksum (`sha256:…` etc.), a proxy, a speed limit
  or headers for this download only. `Authorization` and `Cookie` can only
  be set here and are kept in Windows Credential Manager.
- **Browser**: with the [extension](EXTENSION-INSTALL.md), downloads you
  start in Chrome, Edge or Brave go to DKM automatically, including signed
  links and sites where you are signed in (Google Drive and similar): DKM
  receives the site's cookies for that file. Hold **Alt** while clicking to
  let the browser download instead, or turn off **Automatic capture** in
  the extension popup. Before a browser download starts, DKM asks for the file name and
  folder (**Download file** dialog); turn this off in Settings with
  *Ask for the name and folder of browser downloads*. You can also right-click a link and choose
  **Download with DKM**, or send selected or all links from the popup.
- **Clipboard**: when turned on, DKM offers links you copy. Nothing starts
  until you accept.
- **Import**: **Settings → Import and export → Import download list**
  reads TXT or CSV files; you choose **Start now** or **Add paused**.

## Controlling downloads

Pause, resume, retry, cancel and remove from the list, its right-click
menu or the details panel. Paused downloads keep every verified byte and
survive restarts and crashes. When a link expires, DKM asks for a new one
(**Renew download URL**) and continues from where it stopped. The queue
runs as many downloads at once as the concurrency setting allows.

A download is reported complete only after its size and, for
multi-connection downloads, its SHA-256 have been checked. Completed files
get Mark-of-the-Web, so Windows treats them as coming from the internet.
DKM never opens a downloaded program by itself; opening one asks first.

## Media

Install FFmpeg and FFprobe (from a source you trust) and put them on `PATH`
or set **FFmpeg folder** in **Settings**. The extension shows a button on
pages with HLS, DASH or separate video and audio tracks; pick a quality and
DKM downloads the segments and merges them without re-encoding. DRM
protected and live streams are refused.

## Settings

- **Language**, **theme**, **Close to system tray**, **Minimize to the
  tray**, **Start DKM when Windows starts** and failure notifications.
- **Concurrent downloads** (1–8) and **Default workers** (1–64)
  connections per download, with adaptive connections and work stealing
  on by default.
- **Network**: proxy (system, none, or manual `http://`, `https://`,
  `socks5://`, `socks5h://` with a user name and a password saved in
  Credential Manager), User-Agent, extra headers, retry delays, a global
  speed limit, **Test connection** and **Network diagnostics**.
- **Download behavior**: automatic retries, what to do when a file already
  exists, category folders, a daily **Download schedule** and clipboard
  offers.
- **Shut down when downloads finish**: asks for confirmation and gives a
  countdown you can cancel.
- **Import and export**: settings (never passwords) and history (links
  with query values hidden).
- **Updates**: check for and install signed updates. Running downloads are
  paused before the update and resume afterwards.

## Data locations

- Settings, history and partial-download state: `%LOCALAPPDATA%\DKM`.
- Installed app (per-user installer):
  `%LOCALAPPDATA%\DKM - Download Kinetic Manager`.
- Passwords: Windows Credential Manager, entries ending in
  `DKM - Download Kinetic Manager`.
