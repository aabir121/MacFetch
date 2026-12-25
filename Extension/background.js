const HOST = "com.macfetch.native";
const DEFAULT_SETTINGS = {
  enabled: true,
  interceptTorrents: true,
  altClickBypass: true,
  bypassDomains: [],
};
const MAX_RECENT = 8;
const BYPASS_WINDOW_MS = 5000;

const pendingDownloads = new Map();
let recentBypassClicks = [];
let cachedSettings = { ...DEFAULT_SETTINGS };

function isWindows() {
  const ua = navigator.userAgent || "";
  return /Windows/i.test(ua);
}

function appName() {
  return isWindows() ? "WinFetch" : "MacFetch";
}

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
    // Fall through to suffix check.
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

function extractHostname(url) {
  if (!url) return "";
  try {
    return new URL(url).hostname.toLowerCase();
  } catch (_) {
    return "";
  }
}

function isDomainBypassed(download, bypassDomains) {
  if (!Array.isArray(bypassDomains) || bypassDomains.length === 0) return false;
  const candidates = [extractHostname(download?.url), extractHostname(download?.referrer)].filter(Boolean);
  return candidates.some(host =>
    bypassDomains.some(domain => {
      const normalized = String(domain || "").trim().toLowerCase().replace(/^\.+/, "");
      return normalized && (host === normalized || host.endsWith(`.${normalized}`));
    })
  );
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
    // Fallback below.
  }
  return "download.torrent";
}

function displayFilename(url, filename) {
  if (filename) {
    const parts = filename.split(/[\\/]/);
    return parts[parts.length - 1] || filename;
  }
  if (isMagnetUrl(url)) {
    const match = url.match(/[?&]dn=([^&]+)/i);
    if (match) {
      try {
        return decodeURIComponent(match[1].replace(/\+/g, " "));
      } catch (_) {
        return match[1];
      }
    }
    return "Magnet link";
  }
  try {
    const segment = decodeURIComponent(
      new URL(url).pathname.split("/").filter(Boolean).pop() || ""
    );
    return segment || extractHostname(url) || "Download";
  } catch (_) {
    return "Download";
  }
}

function loadSettings() {
  return new Promise(resolve => {
    chrome.storage.sync.get(DEFAULT_SETTINGS, items => {
      if (chrome.runtime.lastError) {
        chrome.storage.local.get(DEFAULT_SETTINGS, localItems => {
          cachedSettings = { ...DEFAULT_SETTINGS, ...localItems };
          updateBadge(cachedSettings.enabled);
          resolve(cachedSettings);
        });
        return;
      }
      cachedSettings = { ...DEFAULT_SETTINGS, ...items };
      updateBadge(cachedSettings.enabled);
      resolve(cachedSettings);
    });
  });
}

function saveSettings(partial) {
  const next = { ...cachedSettings, ...partial };
  cachedSettings = next;
  updateBadge(next.enabled);
  return new Promise(resolve => {
    chrome.storage.sync.set(next, () => {
      if (chrome.runtime.lastError) {
        chrome.storage.local.set(next, () => resolve(next));
        return;
      }
      resolve(next);
    });
  });
}

function updateBadge(enabled) {
  if (!chrome.action) return;
  if (enabled) {
    chrome.action.setBadgeText({ text: "" });
    chrome.action.setTitle({ title: `${appName()} — Intercepting downloads` });
  } else {
    chrome.action.setBadgeText({ text: "OFF" });
    chrome.action.setBadgeBackgroundColor({ color: "#6b7280" });
    chrome.action.setTitle({ title: `${appName()} — Native browser downloads` });
  }
}

function recordActivity(entry) {
  return new Promise(resolve => {
    chrome.storage.local.get({ recentDownloads: [] }, ({ recentDownloads }) => {
      const list = Array.isArray(recentDownloads) ? recentDownloads : [];
      const next = [{ ...entry, timestamp: Date.now() }, ...list].slice(0, MAX_RECENT);
      chrome.storage.local.set({ recentDownloads: next }, () => resolve(next));
    });
  });
}

function getRecentActivity() {
  return new Promise(resolve => {
    chrome.storage.local.get({ recentDownloads: [] }, ({ recentDownloads }) => {
      resolve(Array.isArray(recentDownloads) ? recentDownloads : []);
    });
  });
}

function consumeBypassClick(url) {
  const now = Date.now();
  recentBypassClicks = recentBypassClicks.filter(item => now - item.timestamp <= BYPASS_WINDOW_MS);
  if (!cachedSettings.altClickBypass) return false;
  const idx = recentBypassClicks.findIndex(item => item.bypass && (!item.url || item.url === url));
  if (idx === -1) return false;
  recentBypassClicks.splice(idx, 1);
  return true;
}

function sendToBridge(payload, callback) {
  chrome.runtime.sendNativeMessage(HOST, payload, response => {
    const err = chrome.runtime.lastError?.message || response?.error;
    const ok = !chrome.runtime.lastError && response?.ok !== false;
    if (!ok) {
      console.warn(`${appName()} bridge:`, err || "unknown error");
    }
    if (callback) callback({ ok, error: err || null });
  });
}

function sendToApp(download, filename, source = "intercept") {
  if (!isInterceptableDownload(download)) return;
  const torrent = isTorrentDownload(download);
  const resolvedName = torrent
    ? torrentFilename(download, filename)
    : filename || download.filename || "";

  sendToBridge(
    {
      type: "download",
      url: download.url,
      filename: resolvedName,
    },
    result => {
      recordActivity({
        url: download.url,
        name: displayFilename(download.url, resolvedName),
        status: result.ok ? "sent" : "error",
        reason: result.ok ? (torrent ? "torrent" : source) : result.error || "bridge error",
      });
    }
  );
}

function interceptDownload(download, filename) {
  // Cancel Chrome's own download before handing off so only one copy is saved.
  chrome.downloads.cancel(download.id, () => {
    if (chrome.runtime.lastError) {
      console.warn(`${appName()} could not cancel browser download:`, chrome.runtime.lastError.message);
    }
    chrome.downloads.erase({ id: download.id }, () => {
      if (chrome.runtime.lastError) {
        console.warn(`${appName()} could not remove browser download:`, chrome.runtime.lastError.message);
      }
    });
    sendToApp(download, filename, "intercept");
  });
}

function shouldIntercept(download) {
  if (!cachedSettings.enabled) return { intercept: false, reason: "paused" };
  if (isTorrentDownload(download) && !cachedSettings.interceptTorrents) {
    return { intercept: false, reason: "torrent-disabled" };
  }
  if (isDomainBypassed(download, cachedSettings.bypassDomains)) {
    return { intercept: false, reason: "site-bypass" };
  }
  if (consumeBypassClick(download.url)) {
    return { intercept: false, reason: "alt-click" };
  }
  return { intercept: true, reason: "intercept" };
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
  const merged = { ...pending, ...download, mime: download.mime || pending?.mime };
  const decision = shouldIntercept(merged);

  if (!decision.intercept) {
    recordActivity({
      url: merged.url,
      name: displayFilename(merged.url, download.filename || pending?.filename),
      status: "bypassed",
      reason: decision.reason,
    });
    suggest();
    return;
  }

  interceptDownload(merged, download.filename || pending?.filename);
  suggest();
});

function createContextMenus() {
  chrome.contextMenus.removeAll(() => {
    chrome.contextMenus.create({
      id: "fetch-magnet",
      title: `Open magnet link with ${appName()}`,
      contexts: ["link"],
    });
    chrome.contextMenus.create({
      id: "fetch-link",
      title: `Download link with ${appName()}`,
      contexts: ["link"],
    });
  });
}

chrome.runtime.onInstalled.addListener(() => {
  loadSettings();
  createContextMenus();
});

chrome.runtime.onStartup.addListener(() => {
  loadSettings();
  createContextMenus();
});

chrome.storage.onChanged.addListener((changes, area) => {
  if (area !== "sync" && area !== "local") return;
  let changed = false;
  for (const key of Object.keys(DEFAULT_SETTINGS)) {
    if (changes[key]) {
      cachedSettings[key] = changes[key].newValue ?? DEFAULT_SETTINGS[key];
      changed = true;
    }
  }
  if (changed) updateBadge(cachedSettings.enabled);
});

chrome.contextMenus.onClicked.addListener(info => {
  const url = info.linkUrl;
  if (!url) return;
  if (info.menuItemId === "fetch-magnet" && isMagnetUrl(url)) {
    sendToApp({ url, filename: "" }, "", "context-menu");
  } else if (info.menuItemId === "fetch-link" && (isHttpUrl(url) || isMagnetUrl(url))) {
    sendToApp({ url, filename: "" }, "", "context-menu");
  }
});

chrome.runtime.onMessage.addListener((message, _sender, sendResponse) => {
  if (!message?.type) return;

  if (message.type === "download-click") {
    if (message.bypass) {
      recentBypassClicks.push({
        bypass: true,
        url: message.url || "",
        timestamp: Date.now(),
      });
    }
    return;
  }

  if (message.type === "get-state") {
    Promise.all([loadSettings(), getRecentActivity()]).then(([settings, recent]) => {
      sendResponse({ ok: true, appName: appName(), isWindows: isWindows(), settings, recent });
    });
    return true;
  }

  if (message.type === "update-settings") {
    saveSettings(message.settings || {}).then(settings => {
      sendResponse({ ok: true, settings });
    });
    return true;
  }

  if (message.type === "clear-recent") {
    chrome.storage.local.set({ recentDownloads: [] }, () => {
      sendResponse({ ok: true, recent: [] });
    });
    return true;
  }

  if (message.type === "send-url" || message.type === "test") {
    const url = message.url;
    if (!isHttpUrl(url) && !isMagnetUrl(url)) {
      sendResponse({ ok: false, error: "Enter a valid http(s) or magnet URL." });
      return;
    }
    sendToBridge({ type: "download", url, filename: "" }, result => {
      recordActivity({
        url,
        name: displayFilename(url, ""),
        status: result.ok ? "sent" : "error",
        reason: result.ok ? (message.type === "test" ? "test" : "manual") : result.error || "bridge error",
      }).then(recent => {
        sendResponse({ ...result, recent });
      });
    });
    return true;
  }
});

// Initialize cached settings immediately when the service worker wakes.
loadSettings();
