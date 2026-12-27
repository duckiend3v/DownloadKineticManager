# Installing the browser extension

The DKM extension runs in Chrome, Edge and Brave (Chromium 120 or newer).
It is not in the Chrome Web Store or Edge Add-ons yet, so it is loaded as
an unpacked extension. Its ID is fixed (`fbimkpaaakkbcfhbibhhfoceenbjmekg`),
which is the only ID the DKM desktop app accepts.

## Steps

1. Install and start the DKM desktop app once. On start it registers its
   native messaging host for Chrome, Edge and Brave for the current
   Windows user.
2. Download `DKM_<version>_browser-extension.zip` from the same GitHub
   release as the app and check it against `SHA256SUMS`.
3. Extract it to a folder you will keep (for example
   `%LOCALAPPDATA%\DKM Extension`). The browser loads it from there; do not
   delete the folder.
4. Open `chrome://extensions`, `edge://extensions` or
   `brave://extensions`, turn on **Developer mode** and choose
   **Load unpacked**. Select the folder that contains `manifest.json`.
5. Pin **DKM - Download Kinetic Manager** to the toolbar and open its
   popup. The desktop indicator shows **online** when DKM is running.

## Updating

Extract the new zip over the same folder and press **Reload** on the
extension card. Use the extension from the same release as the app.

## Permissions

The extension asks for downloads, context menus, storage, native
messaging, active tab, scripting, web requests, alarms and cookies. It
uses cookies only for page media files a site serves to the signed-in
browser; ordinary link downloads never carry cookies. It does not run in
incognito windows and pages cannot talk to it. See
[Browser extension](BROWSER-EXTENSION.md) for the full behavior.

## Removing

Remove the extension from the extensions page. Uninstalling the DKM app
removes the native messaging registration.
