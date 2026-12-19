(async () => {
  if (window.top !== window) return;
  const badge = document.createElement("div");
  badge.id = "hello-ren-badge";
  badge.textContent = "Hello Ren: content script running…";
  document.documentElement.appendChild(badge);
  try {
    const reply = await chrome.runtime.sendMessage({ type: "hello", url: location.href });
    const { pages } = await chrome.storage.local.get("pages");
    badge.textContent = `Hello Ren ✓ background replied (tab ${reply.tabId}); pages seen: ${pages}`;
  } catch (error) {
    badge.textContent = "Hello Ren ✗ " + error.message;
    badge.classList.add("error");
  }
  setTimeout(() => badge.remove(), 8000);
})();
