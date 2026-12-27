// Alt+click on a page tells DKM to leave the download it starts to the
// browser, as in IDM. Only the fact that Alt was held is sent; nothing
// about the page or the link.
addEventListener(
  'click',
  (e) => {
    if (!e.altKey || !e.isTrusted) return;
    try {
      if (chrome.runtime?.id)
        chrome.runtime.sendMessage({ op: 'bypass' }, () => void chrome.runtime.lastError);
    } catch {
      // The extension was reloaded; this page's copy is orphaned.
    }
  },
  true,
);
