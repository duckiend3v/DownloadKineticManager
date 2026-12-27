# Troubleshooting

| Problem | What to do |
|---|---|
| SmartScreen: "Windows protected your PC" | DKM builds are not Authenticode signed yet. Check the file's SHA-256 against `SHA256SUMS` from the release, then choose **More info → Run anyway**. |
| The extension says the desktop is offline | Start DKM (it registers the host on every start). Use the extension from the same release; an extension with another ID is refused. Check that `HKCU\Software\Google\Chrome\NativeMessagingHosts\app.dkm.desktop` (or `Microsoft\Edge`, `BraveSoftware\Brave-Browser`) exists and points to `%LOCALAPPDATA%\DKM\Native\host.json`, then reload the extension. |
| A browser download was not taken over | Check that **Automatic capture** is on in the extension popup and that DKM shows **Desktop connected**. Alt+click, incognito windows, POST forms and blob/data URLs stay in the browser by design. If DKM cannot fetch the file with your sign-in (an HTML page, a different size), the browser keeps the download. |
| "FFmpeg was not found" | Install FFmpeg and FFprobe in one folder and set **FFmpeg folder** in Settings, or put it on `PATH` and restart DKM. |
| Media is refused as protected or live | DRM-protected and live streams are not supported. |
| A download stays slow | Some servers limit each connection; DKM adds connections while it helps. Servers that return `429` or `503` are slowed down on purpose. Check a speed limit in Settings or on the download. |
| "Link expired" or `403` after a pause | Use **Renew download URL** with a fresh link from the site; verified bytes are kept. |
| Proxy problems | **Settings → Network → Test connection** and **Network diagnostics** show which stage (DNS, TCP, proxy, HTTP) fails. PAC/WPAD scripts are not supported; enter the proxy manually. |
| Opening DKM shows the old window | DKM runs as a single instance; the second start brings the first window forward. Look in the tray. |
| Update fails | DKM resumes the downloads it paused and keeps the update offered; retry from **Settings → Updates**. A signature error means the file was changed and is never installed. The portable build does not self-update. |
| Mark-of-the-Web warning in the log | The target drive (FAT32, exFAT, some network shares) has no alternate data streams; the file is still complete. |
| Remove everything | Uninstall from **Settings → Apps** and tick **Delete the application data**. Downloaded files are kept. |

Release builds have no console and write no log file. For a bug report,
send the DKM version, Windows and browser versions, the steps and the error
shown in the details panel, with tokens and signed URLs removed.
