window.addEventListener("click", event => {
  if (!event.isTrusted || event.button !== 0) return;

  const link = event.composedPath().find(node => node instanceof HTMLAnchorElement && node.hasAttribute("href"));
  chrome.runtime.sendMessage({
    type: "download-click",
    bypass: event.altKey,
    url: link?.href
  }).catch(() => {});
}, { capture: true });
