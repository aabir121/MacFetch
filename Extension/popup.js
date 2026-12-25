const els = {
  appName: document.getElementById("app-name"),
  platformLabel: document.getElementById("platform-label"),
  version: document.getElementById("version"),
  statusPill: document.getElementById("status-pill"),
  heroCard: document.getElementById("hero-card"),
  modeTitle: document.getElementById("mode-title"),
  modeDesc: document.getElementById("mode-desc"),
  toggleEnabled: document.getElementById("toggle-enabled"),
  toggleTorrents: document.getElementById("toggle-torrents"),
  toggleAltBypass: document.getElementById("toggle-alt-bypass"),
  altHint: document.getElementById("alt-hint"),
  siteRow: document.getElementById("site-row"),
  currentHost: document.getElementById("current-host"),
  toggleSiteBtn: document.getElementById("toggle-site-btn"),
  sendForm: document.getElementById("send-form"),
  urlInput: document.getElementById("url-input"),
  feedback: document.getElementById("feedback"),
  recentList: document.getElementById("recent-list"),
  clearRecent: document.getElementById("clear-recent"),
  testBtn: document.getElementById("test-btn"),
  bridgeStatus: document.getElementById("bridge-status"),
};

let state = {
  appName: "MacFetch",
  isWindows: false,
  settings: {
    enabled: true,
    interceptTorrents: true,
    altClickBypass: true,
    bypassDomains: [],
  },
  recent: [],
  currentHost: "",
};

function formatRelativeTime(ts) {
  if (!ts) return "";
  const diffSec = Math.max(0, Math.floor((Date.now() - ts) / 1000));
  if (diffSec < 60) return "just now";
  const diffMin = Math.floor(diffSec / 60);
  if (diffMin < 60) return `${diffMin}m ago`;
  const diffHr = Math.floor(diffMin / 60);
  if (diffHr < 24) return `${diffHr}h ago`;
  return new Date(ts).toLocaleDateString();
}

function reasonLabel(item) {
  const map = {
    intercept: `Sent to ${state.appName}`,
    torrent: "Torrent sent",
    "context-menu": "From context menu",
    manual: "Sent manually",
    test: "Test download",
    paused: "Native mode",
    "alt-click": "Alt-click bypass",
    "site-bypass": "Site bypassed",
    "torrent-disabled": "Browser torrent",
  };
  return map[item.reason] || item.reason || item.status;
}

function showFeedback(text, kind = "info") {
  els.feedback.textContent = text;
  els.feedback.className = `feedback ${kind}`;
  els.feedback.hidden = false;
  clearTimeout(showFeedback._timer);
  showFeedback._timer = setTimeout(() => {
    els.feedback.hidden = true;
  }, 4000);
}

function renderMode() {
  const enabled = Boolean(state.settings.enabled);
  els.appName.textContent = state.appName;
  els.platformLabel.textContent = state.isWindows ? "Windows bridge" : "macOS bridge";
  els.altHint.textContent = state.isWindows
    ? "Hold Alt + click to download with browser"
    : "Hold Option (Alt) + click to download with browser";

  els.toggleEnabled.checked = enabled;
  els.toggleTorrents.checked = Boolean(state.settings.interceptTorrents);
  els.toggleAltBypass.checked = Boolean(state.settings.altClickBypass);

  els.statusPill.textContent = enabled ? "Active" : "Native";
  els.statusPill.classList.toggle("paused", !enabled);
  els.heroCard.classList.toggle("active", enabled);

  els.modeTitle.textContent = enabled
    ? `Send downloads to ${state.appName}`
    : "Download with browser (native)";
  els.modeDesc.textContent = enabled
    ? `New downloads are intercepted and sent to ${state.appName}.`
    : "Interception is paused. Browser handles downloads natively.";

  if (state.currentHost) {
    els.siteRow.hidden = false;
    els.currentHost.textContent = state.currentHost;
    const isBypassed = (state.settings.bypassDomains || []).includes(state.currentHost);
    els.toggleSiteBtn.textContent = isBypassed ? "Resume site" : "Bypass site";
    els.toggleSiteBtn.classList.toggle("bypassed", isBypassed);
  } else {
    els.siteRow.hidden = true;
  }
}

function renderRecent() {
  const items = Array.isArray(state.recent) ? state.recent : [];
  if (items.length === 0) {
    els.recentList.innerHTML = `<div class="empty-state">No recent downloads yet.</div>`;
    return;
  }
  els.recentList.innerHTML = "";
  for (const item of items) {
    const row = document.createElement("div");
    row.className = "recent-item";

    const meta = document.createElement("div");
    meta.className = "recent-meta";

    const name = document.createElement("div");
    name.className = "recent-name";
    name.textContent = item.name || "Download";
    name.title = item.url || item.name || "";

    const sub = document.createElement("div");
    sub.className = "recent-sub";
    sub.textContent = `${reasonLabel(item)} · ${formatRelativeTime(item.timestamp)}`;

    meta.appendChild(name);
    meta.appendChild(sub);

    const badge = document.createElement("span");
    const status = item.status === "sent" || item.status === "bypassed" || item.status === "error"
      ? item.status
      : "sent";
    badge.className = `badge ${status}`;
    badge.textContent = status === "sent" ? "Sent" : status === "bypassed" ? "Native" : "Error";

    row.appendChild(meta);
    row.appendChild(badge);
    els.recentList.appendChild(row);
  }
}

function updateSettings(partial) {
  chrome.runtime.sendMessage({ type: "update-settings", settings: partial }, response => {
    if (response?.ok && response.settings) {
      state.settings = response.settings;
      renderMode();
    }
  });
}

function loadCurrentTabHost() {
  if (!chrome.tabs?.query) return;
  chrome.tabs.query({ active: true, currentWindow: true }, tabs => {
    const url = tabs?.[0]?.url || "";
    try {
      const parsed = new URL(url);
      if (parsed.protocol === "http:" || parsed.protocol === "https:") {
        state.currentHost = parsed.hostname.toLowerCase();
        renderMode();
      }
    } catch (_) {
      // Ignore non-http tabs (chrome://, new tab, etc.).
    }
  });
}

// Event bindings
els.toggleEnabled.addEventListener("change", () => {
  updateSettings({ enabled: els.toggleEnabled.checked });
});

els.toggleTorrents.addEventListener("change", () => {
  updateSettings({ interceptTorrents: els.toggleTorrents.checked });
});

els.toggleAltBypass.addEventListener("change", () => {
  updateSettings({ altClickBypass: els.toggleAltBypass.checked });
});

els.toggleSiteBtn.addEventListener("click", () => {
  const host = state.currentHost;
  if (!host) return;
  const list = Array.isArray(state.settings.bypassDomains) ? [...state.settings.bypassDomains] : [];
  const idx = list.indexOf(host);
  if (idx === -1) {
    list.push(host);
  } else {
    list.splice(idx, 1);
  }
  updateSettings({ bypassDomains: list });
});

els.sendForm.addEventListener("submit", event => {
  event.preventDefault();
  const url = els.urlInput.value.trim();
  if (!url) return;
  els.bridgeStatus.textContent = "Sending...";
  chrome.runtime.sendMessage({ type: "send-url", url }, response => {
    if (response?.recent) {
      state.recent = response.recent;
      renderRecent();
    }
    if (response?.ok) {
      els.urlInput.value = "";
      els.bridgeStatus.textContent = "Sent";
      showFeedback(`Sent to ${state.appName}.`, "ok");
    } else {
      els.bridgeStatus.textContent = "Bridge error";
      showFeedback(response?.error || "Could not reach desktop app.", "error");
    }
  });
});

els.clearRecent.addEventListener("click", () => {
  chrome.runtime.sendMessage({ type: "clear-recent" }, response => {
    if (response?.ok) {
      state.recent = [];
      renderRecent();
    }
  });
});

els.testBtn.addEventListener("click", () => {
  els.bridgeStatus.textContent = "Testing...";
  chrome.runtime.sendMessage(
    { type: "test", url: "https://example.com/macfetch-extension-test.txt" },
    response => {
      if (response?.recent) {
        state.recent = response.recent;
        renderRecent();
      }
      if (response?.ok) {
        els.bridgeStatus.textContent = "Bridge connected";
        showFeedback(`${state.appName} received the test.`, "ok");
      } else {
        els.bridgeStatus.textContent = "Bridge error";
        showFeedback(`Bridge error: ${response?.error || "unknown"}`, "error");
      }
    }
  );
});

// Initialize
const manifest = chrome.runtime.getManifest?.();
if (manifest?.version) {
  els.version.textContent = `v${manifest.version}`;
}

chrome.runtime.sendMessage({ type: "get-state" }, response => {
  if (response?.ok) {
    state.appName = response.appName || state.appName;
    state.isWindows = Boolean(response.isWindows);
    state.settings = { ...state.settings, ...(response.settings || {}) };
    state.recent = response.recent || [];
    renderMode();
    renderRecent();
  }
});

loadCurrentTabHost();
