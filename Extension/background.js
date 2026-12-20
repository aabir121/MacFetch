const HOST = "com.macfetch.native";
const pendingDownloads = new Map();

function isHttpUrl(url) {
  return /^https?:/i.test(url || "");
}

function isMagnetUrl(url) {
  return /^magnet:/i.test(url || "");
}

function isTorrentUrl(url) {
  if (!url) return false;
  if (isMagnetUrl(url)) return true;
  try {
    const parsed = new URL(url);
    if (/\.torrent$/i.test(parsed.pathname)) return true;
  } catch (_) {
    // Fall through to the suffix check below for non-standard URLs.
  }
  return /\.torrent(?:[?#]|$)/i.test(url);
}

function isTorrentDownload(download) {
  if (!download) return false;
  if (isTorrentUrl(download.url)) return true;
  if (/bittorrent/i.test(download.mime || "")) return true;
  return /\.torrent$/i.test(download.filename || "");
}

function isInterceptableDownload(download) {
  return isHttpUrl(download?.url) || isMagnetUrl(download?.url);
}

function torrentFilename(download, filename) {
  const candidate = filename || download?.filename || "";
  if (/\.torrent$/i.test(candidate)) return candidate;
  try {
    const segment = decodeURIComponent(
      new URL(download.url).pathname.split("/").filter(Boolean).pop() || ""
    );
    if (segment) {
      return /\.torrent$/i.test(segment) ? segment : `${segment}.torrent`;
    }
  } catch (_) {
    // Use the generic fallback below.
  }
  return "download.torrent";
}

function sendToBridge(payload) {
  chrome.runtime.sendNativeMessage(HOST, payload, () => {
    if (chrome.runtime.lastError) {
      console.warn("MacFetch bridge:", chrome.runtime.lastError.message);
    }
  });
}

function sendToMacFetch(download, filename) {
  if (!isInterceptableDownload(download)) return;
  const torrent = isTorrentDownload(download);
  sendToBridge({
    type: "download",
    url: download.url,
    filename: torrent
      ? torrentFilename(download, filename)
      : filename || download.filename || "",
  });
}

function interceptDownload(download, filename) {
  // Chrome has already created its own download item at this point. Cancel it
  // before handing the URL to MacFetch so the browser does not save a second
  // copy alongside the MacFetch transfer.
  chrome.downloads.cancel(download.id, () => {
    if (chrome.runtime.lastError) {
      console.warn("MacFetch could not cancel Chrome download:", chrome.runtime.lastError.message);
    }
    chrome.downloads.erase({ id: download.id }, () => {
      if (chrome.runtime.lastError) {
        console.warn("MacFetch could not remove Chrome download:", chrome.runtime.lastError.message);
      }
    });
    sendToMacFetch(download, filename);
  });
}

chrome.downloads.onCreated.addListener(download => {
  if (isInterceptableDownload(download) || isTorrentDownload(download)) {
    pendingDownloads.set(download.id, download);
  }
});

chrome.downloads.onDeterminingFilename.addListener((download, suggest) => {
  const pending = pendingDownloads.get(download.id);
  if (!pending && !isTorrentDownload(download)) {
    suggest();
    return;
  }
  pendingDownloads.delete(download.id);
  interceptDownload(
    { ...pending, ...download, mime: download.mime || pending?.mime },
    download.filename || pending?.filename
  );
  suggest();
});

chrome.runtime.onInstalled.addListener(() => {
  chrome.contextMenus.create({
    id: "macfetch-magnet",
    title: "Open magnet link with MacFetch",
    contexts: ["link"],
  });
});

chrome.contextMenus.onClicked.addListener(info => {
  if (info.menuItemId !== "macfetch-magnet") return;
  if (!isMagnetUrl(info.linkUrl)) return;
  sendToBridge({ type: "download", url: info.linkUrl, filename: "" });
});

chrome.runtime.onMessage.addListener((message, _sender, sendResponse) => {
  if (message?.type !== "test") return;
  const url = message.url;
  if (!isHttpUrl(url) && !isMagnetUrl(url)) {
    sendResponse({ ok: false, error: "invalid download URL" });
    return;
  }
  chrome.runtime.sendNativeMessage(HOST, { type: "download", url }, response => {
    sendResponse({ ok: !chrome.runtime.lastError && response?.ok !== false, error: chrome.runtime.lastError?.message || response?.error });
  });
  return true;
});
